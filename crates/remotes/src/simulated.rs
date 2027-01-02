//! Des télécommandes simulées : ce qu'un récepteur entend d'elles, erreurs comprises.

use genkano_link::wire::{Writer, fields, put_varint};

use crate::board::{HEARD, INFRARED_LISTED, LISTEN_NAME, RADIO_LISTED, RUN, SEND, SERVICE, packed, unpacked};

/// Un message de l'API native : son numéro et son contenu.
pub type Message = (u32, Vec<u8>);

/// Les clés des entités de l'émetteur simulé.
pub const INFRARED_OUT: u32 = 0x11;
/// Le récepteur infrarouge.
pub const INFRARED_IN: u32 = 0x12;
/// L'émetteur radio.
pub const RADIO_OUT: u32 = 0x21;
/// Le récepteur radio.
pub const RADIO_IN: u32 = 0x22;

/// Une erreur de mesure, toujours la même pour une même graine.
fn blurred(edges: impl IntoIterator<Item = i32>, mut seed: u32) -> Vec<i32> {
    let blur = |us: i32| {
        if seed == 0 {
            return us;
        }
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        us + us.signum() * ((seed >> 16) % 100) as i32 - us.signum() * 50
    };
    edges.into_iter().map(blur).collect()
}

/// Une touche infrarouge au format NEC.
pub fn nec(code: u32, seed: u32) -> Vec<i32> {
    let bits = (0..32).rev().flat_map(|at| [560, if code >> at & 1 == 1 { -1_690 } else { -560 }]);
    blurred([9_000, -4_500].into_iter().chain(bits).chain([560]), seed)
}

/// Une touche d'un climatiseur Mitsubishi Electric : 144 bits, l'heure comprise, envoyés
/// deux fois. Les durées sont celles du composant `mitsubishi` d'ESPHome.
pub fn mitsubishi(state: &[u8; 17], seed: u32) -> Vec<i32> {
    let sum = state.iter().fold(0_u8, |sum, byte| sum.wrapping_add(*byte));
    let bit = |byte: u8, at: u8| [430, if byte >> at & 1 == 1 { -1_250 } else { -390 }];
    let bits = state.iter().copied().chain([sum]).flat_map(|byte| (0..8).flat_map(move |at| bit(byte, at)));
    let frame: Vec<_> = [3_500, -1_700].into_iter().chain(bits).chain([430]).collect();
    blurred(frame.iter().copied().chain([-17_500]).chain(frame.iter().copied()), seed)
}

/// Une touche radio de douze bits, répétée tant qu'elle est tenue.
pub fn held(code: u32, times: usize, seed: u32) -> Vec<i32> {
    let bits = (0..12).rev().flat_map(|at| if code >> at & 1 == 1 { [1_050, -350] } else { [350, -1_050] });
    let frame: Vec<_> = bits.chain([350, -10_850]).collect();
    blurred(frame.repeat(times), seed)
}

/// La liste des entités d'un émetteur complet, sans la fin de la liste.
pub fn listed() -> Vec<Message> {
    let port = |kind, key: u32, name: &str, can: u32| {
        (kind, Writer::default().fixed(2, key).text(3, name).number(8, can).done())
    };
    vec![
        port(INFRARED_LISTED, INFRARED_OUT, "IR", 1),
        port(INFRARED_LISTED, INFRARED_IN, "IR", 2),
        port(RADIO_LISTED, RADIO_OUT, "RF", 1),
        port(RADIO_LISTED, RADIO_IN, "RF", 2),
        (SERVICE, Writer::default().text(1, LISTEN_NAME).fixed(2, 0x31).done()),
    ]
}

/// Ce qu'un récepteur vient d'entendre.
pub fn heard(key: u32, edges: &[i32]) -> Message {
    (HEARD, Writer::default().fixed(2, key).bytes(3, &packed(edges)).done())
}

/// Ce que Genkano demande à un émetteur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// Écouter cette fréquence radio, en hertz, pendant ce nombre de secondes.
    Listen(u32, u32),
    /// Émettre.
    Send {
        /// La clé de l'émetteur.
        key: u32,
        /// La fréquence, en hertz.
        hz: u32,
        /// Le nombre de fois.
        repeat: u32,
        /// Les durées.
        edges: Vec<i32>,
    },
}

/// Lit une demande.
pub fn asked(kind: u32, payload: &[u8]) -> Option<Asked> {
    let all = fields(payload)?;
    let one = |wanted| all.iter().find(|(field, _)| *field == wanted).map(|(_, value)| *value);
    let number = |wanted| one(wanted).map_or(0, |value| value.number() as u32);
    match kind {
        RUN => {
            let values: Vec<_> =
                all.iter().filter(|(field, _)| *field == 2).map(|(_, value)| fields(value.bytes())).collect();
            let [Some(hz), Some(seconds)] = values.as_slice() else { return None };
            // Un nombre à virgule d'ESPHome n'est juste qu'à quelques hertz près.
            let hz = (hz.first()?.1.float() / 1000.0).round() as u32 * 1000;
            Some(Asked::Listen(hz, seconds.first().map_or(0, |(_, value)| value.number() as u32 / 2)))
        }
        SEND => {
            let edges = unpacked(one(5)?.bytes())?;
            Some(Asked::Send { key: one(2)?.fixed(), hz: number(3), repeat: number(4), edges })
        }
        _ => None,
    }
}

/// Le message tel qu'il passe sur le réseau, sans chiffrement.
pub fn framed((kind, payload): &Message) -> Vec<u8> {
    let mut frame = vec![0];
    put_varint(&mut frame, payload.len() as u64);
    put_varint(&mut frame, (*kind).into());
    frame.extend(payload);
    frame
}
