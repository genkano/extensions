//! Un signal : une fréquence, et les durées où l'émetteur s'allume et s'éteint.

use serde::{Deserialize, Serialize};

/// Au-delà, c'est une radio et non de l'infrarouge.
const RADIO_HZ: u32 = 1_000_000;
/// Les récepteurs infrarouges courants n'entendent que celle-ci.
pub(crate) const INFRARED_HZ: u32 = 38_000;
/// Une durée de chaque genre s'écrit d'un seul caractère.
const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
const MAX_EDGES: usize = 2_000;
const MAX_US: u32 = 500_000;
const MAX_REPEAT: u32 = 30;
/// Le temps le plus long pendant lequel un signal occupe l'émetteur.
const MAX_AIR_US: u64 = 5_000_000;
/// Le plus court signal infrarouge utile : douze bits.
const SHORTEST_INFRARED: usize = 20;
/// Ce qui sépare deux fois la même trame radio. L'en-tête d'un code Keeloq dure 4 ms.
const GAP_US: u32 = 4_500;
/// Ce qui suit une trame dont le silence n'a pas été mesuré. C'est celui des codes les
/// plus courants (EV1527 et PT2262).
const SILENCE_US: u32 = 11_000;
const SHORTEST_FRAME: usize = 24;
const LONGEST_FRAME: usize = 400;
/// Une touche radio se rejoue autant de fois que sur la plupart des télécommandes.
const RADIO_REPEAT: u32 = 10;

/// De quoi rejouer une touche.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct Signal {
    hz: u32,
    repeat: u32,
    /// Allumé, éteint, allumé… en microsecondes. Il y en a un nombre pair.
    edges: Vec<u32>,
}

impl Signal {
    /// Les durées doivent être assez peu nombreuses et assez régulières pour être un code.
    fn new(hz: u32, repeat: u32, edges: Vec<u32>) -> Option<Self> {
        let air: u64 = edges.iter().map(|us| u64::from(*us)).sum::<u64>() * u64::from(repeat);
        let right = hz > 0
            && (1..=MAX_REPEAT).contains(&repeat)
            && !edges.is_empty()
            && edges.len().is_multiple_of(2)
            && edges.len() <= MAX_EDGES
            && edges.iter().all(|us| (1..=MAX_US).contains(us))
            && air <= MAX_AIR_US;
        right.then_some(Self { hz, repeat, edges })
    }

    /// Lit ce qu'un récepteur infrarouge a entendu d'un seul tenant.
    pub(crate) fn infrared(heard: &[i32]) -> Option<Self> {
        let mut edges = marks_first(heard)?;
        if edges.len() < SHORTEST_INFRARED {
            return None;
        }
        if !edges.len().is_multiple_of(2) {
            edges.push(SILENCE_US);
        }
        Self::new(INFRARED_HZ, 1, steadied(&edges)?)
    }

    /// Une trame radio entendue plusieurs fois.
    pub(crate) fn radio(hz: u32, frame: &[u32]) -> Option<Self> {
        Self::new(hz, RADIO_REPEAT, steadied(frame)?)
    }

    pub(crate) fn hz(&self) -> u32 {
        self.hz
    }

    pub(crate) fn is_radio(&self) -> bool {
        self.hz > RADIO_HZ
    }

    pub(crate) fn repeat(&self) -> u32 {
        self.repeat
    }

    pub(crate) fn edges(&self) -> &[u32] {
        &self.edges
    }

    /// Le temps d'émission, répétitions comprises.
    pub(crate) fn air_ms(&self) -> u64 {
        self.edges.iter().map(|us| u64::from(*us)).sum::<u64>() * u64::from(self.repeat) / 1000
    }

    /// C'est la même touche, aux erreurs de mesure près.
    pub(crate) fn is(&self, other: &Self) -> bool {
        self.is_radio() == other.is_radio() && alike(&self.edges, &other.edges)
    }
}

/// Les durées, à partir de la première où l'émetteur est allumé. `None` si elles
/// n'alternent pas.
fn marks_first(heard: &[i32]) -> Option<Vec<u32>> {
    let heard = if heard.first().is_some_and(|us| *us < 0) { &heard[1..] } else { heard };
    let turns = heard.iter().enumerate().all(|(at, us)| *us != 0 && (*us > 0) == at.is_multiple_of(2));
    turns.then(|| heard.iter().map(|us| us.unsigned_abs()).collect())
}

/// Coupe ce qu'un récepteur radio a entendu en trames, chacune avec le silence qui la suit.
pub(crate) fn frames(heard: &[i32]) -> Vec<Vec<u32>> {
    let Some(mut edges) = marks_first(heard) else { return Vec::new() };
    // Le récepteur finit toujours par le silence qui lui a fait croire à la fin.
    edges.truncate(edges.len().next_multiple_of(2) - 1);
    edges.push(SILENCE_US);
    let mut frames = vec![Vec::new()];
    for pair in edges.as_chunks::<2>().0 {
        if let Some(frame) = frames.last_mut() {
            frame.extend(pair);
        }
        if pair[1] >= GAP_US {
            frames.push(Vec::new());
        }
    }
    frames.retain(|frame| (SHORTEST_FRAME..=LONGEST_FRAME).contains(&frame.len()));
    frames
}

/// Deux suites de durées disent la même chose. Le dernier silence ne compte pas : sa fin
/// n'est pas toujours mesurée.
pub(crate) fn alike(one: &[u32], other: &[u32]) -> bool {
    let close = |(one, other): (&u32, &u32)| one.abs_diff(*other) <= one.max(other) / 4 + 100;
    one.len() == other.len() && one.iter().zip(other).take(one.len().saturating_sub(1)).all(close)
}

/// Remplace chaque durée par la moyenne de ses semblables : un récepteur mesure mal, et
/// l'erreur s'ajouterait à celle de l'appareil qui écoute. `None` s'il y en a trop de
/// sortes, comme dans du bruit.
fn steadied(edges: &[u32]) -> Option<Vec<u32>> {
    let mut steady = edges.to_vec();
    let mut kinds = 0;
    // Un récepteur infrarouge allonge toujours les durées allumées, aux dépens des autres.
    for first in [0, 1] {
        let mut order: Vec<_> = (first..edges.len()).step_by(2).collect();
        order.sort_by_key(|at| edges[*at]);
        let mut rest = order.as_slice();
        while let Some(at) = rest.first() {
            let most = edges[*at] + edges[*at] / 4 + 60;
            let (group, after) = rest.split_at(rest.partition_point(|at| edges[*at] <= most));
            let sum: u64 = group.iter().map(|at| u64::from(edges[*at])).sum();
            let mean = u32::try_from(sum / group.len() as u64).ok()?;
            group.iter().for_each(|at| steady[*at] = mean);
            kinds += 1;
            rest = after;
        }
    }
    (kinds <= DIGITS.len()).then_some(steady)
}

/// Le texte n'est pas un signal.
#[derive(Debug)]
pub(crate) struct Unreadable;

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("signal illisible")
    }
}

/// « fréquence;répétitions;durées;suite », où la suite donne un caractère par durée : une
/// touche de climatiseur tient ainsi dans quelques centaines d'octets.
impl From<Signal> for String {
    fn from(Signal { hz, repeat, edges }: Signal) -> Self {
        let mut kinds = edges.clone();
        kinds.sort_unstable();
        kinds.dedup();
        let digit = |us: &u32| kinds.binary_search(us).ok().and_then(|at| DIGITS.get(at)).copied().unwrap_or(b'?');
        let order: String = edges.iter().map(|us| char::from(digit(us))).collect();
        let kinds: Vec<_> = kinds.iter().map(u32::to_string).collect();
        format!("{hz};{repeat};{};{order}", kinds.join(","))
    }
}

impl TryFrom<String> for Signal {
    type Error = Unreadable;

    fn try_from(written: String) -> Result<Self, Unreadable> {
        let read = || {
            let [hz, repeat, kinds, order] = written.split(';').collect::<Vec<_>>().try_into().ok()?;
            let kinds: Vec<u32> = kinds.split(',').map(str::parse).collect::<Result<_, _>>().ok()?;
            let kind = |digit| kinds.get(DIGITS.iter().position(|known| *known == digit)?).copied();
            Self::new(hz.parse().ok()?, repeat.parse().ok()?, order.bytes().map(kind).collect::<Option<_>>()?)
        };
        read().ok_or(Unreadable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulated::{held, mitsubishi, nec};

    #[test]
    fn a_key_survives_a_poor_receiver() {
        let clean = Signal::infrared(&nec(0x20df_10ef, 0)).unwrap();
        for seed in 1..50 {
            let heard = Signal::infrared(&nec(0x20df_10ef, seed)).unwrap();
            assert!(clean.is(&heard) && heard.is(&clean), "{seed}");
            assert!(!clean.is(&Signal::infrared(&nec(0x20df_906f, seed)).unwrap()), "{seed}");
            let kinds: std::collections::BTreeSet<_> = heard.edges.iter().collect();
            assert!(kinds.len() <= 7, "{kinds:?}");
        }
        assert_eq!((clean.edges().len(), clean.repeat(), clean.air_ms()), (68, 1, 78));
    }

    /// Les octets d'une trame, comme les lit le climatiseur.
    fn bytes(frame: &[u32]) -> Vec<u8> {
        assert!(frame[0].abs_diff(3_500) < 100 && frame[1].abs_diff(1_700) < 100);
        let bits: Vec<_> = frame[2..290].chunks(2).map(|pair| pair[1] > 800).collect();
        bits.chunks(8).map(|byte| byte.iter().rev().fold(0, |all, bit| all << 1 | u8::from(*bit))).collect()
    }

    #[test]
    fn a_long_air_conditioner_key_is_exact() {
        // Froid à 22 degrés, à 11 h 30.
        let cool = [0x23, 0xcb, 0x26, 0x01, 0x00, 0x20, 0x18, 0x06, 0x36, 0x40, 0x45, 0, 0, 0, 0, 0, 0];
        let mut off = cool;
        off[5] = 0;
        for seed in 0..50 {
            let signal = Signal::infrared(&mitsubishi(&cool, seed)).unwrap();
            assert_eq!((signal.edges().len(), signal.repeat()), (584, 1));
            let written = String::from(signal.clone());
            assert!(written.len() < 700, "{written}");
            let read = Signal::try_from(written).unwrap();
            assert_eq!(read, signal);
            let (first, second) = read.edges().split_at(292);
            assert_eq!((&bytes(first)[..17], bytes(first)), (&cool[..], bytes(second)), "{seed}");
            assert!(first[291].abs_diff(17_500) < 100);
            // Allumer et éteindre sont deux signaux, même avec un seul bouton.
            assert!(!signal.is(&Signal::infrared(&mitsubishi(&off, seed)).unwrap()), "{seed}");
        }
    }

    #[test]
    fn a_signal_is_kept_as_a_short_text() {
        let signal = Signal::infrared(&nec(0x20df_10ef, 3)).unwrap();
        let written = serde_json::to_string(&signal).unwrap();
        assert!(written.len() < 130, "{written}");
        assert_eq!(serde_json::from_str::<Signal>(&written).unwrap(), signal);
        for wrong in [
            "",
            "38000;1;560",
            "38000;1;560;0",
            "38000;1;560;01",
            "38000;0;560;00",
            "0;1;560;00",
            "38000;1;0;00",
            "38000;30;400000;00",
            "38000;1;560;0000;",
            "38000;1;-5;00",
        ] {
            assert!(Signal::try_from(wrong.to_owned()).is_err(), "{wrong}");
        }
        assert!(Signal::try_from("38000;1;560;00".to_owned()).is_ok());
    }

    #[test]
    fn noise_is_not_a_key() {
        assert!(Signal::infrared(&[500, -500, 500]).is_none());
        assert!(Signal::infrared(&[500, 500, -500, 500]).is_none());
        // Chaque durée est d'une autre sorte.
        let noise: Vec<_> =
            (0..80).map(|at| if at % 2 == 0 { 30 * (at + 2) * (at + 2) } else { -35 * at * at }).collect();
        assert!(Signal::infrared(&noise).is_none());
    }

    #[test]
    fn radio_is_cut_in_frames() {
        let heard = held(0b1011_0011_0101, 4, 1);
        let all = frames(&heard);
        assert_eq!(all.len(), 4);
        assert!(all.iter().all(|frame| alike(frame, &all[0]) && frame.len() == 26));
        // La fin coupée par le récepteur garde un silence.
        let cut = frames(&heard[..25]);
        assert_eq!(cut[0][25], SILENCE_US);
        assert!(frames(&[1, 2, 3]).is_empty());
    }
}
