//! Un émetteur : ce qu'il sait faire, et les messages de l'API native d'ESPHome.

use genkano_link::wire::{Value, Writer, fields, put_varint, varint};

pub(crate) const ABOUT: u32 = 9;
pub(crate) const ABOUT_ANSWER: u32 = 10;
pub(crate) const LIST: u32 = 11;
pub(crate) const LIST_DONE: u32 = 19;
pub(crate) const SERVICE: u32 = 41;
pub(crate) const RUN: u32 = 42;
pub(crate) const INFRARED_LISTED: u32 = 135;
pub(crate) const SEND: u32 = 136;
pub(crate) const HEARD: u32 = 137;
pub(crate) const RADIO_LISTED: u32 = 148;

/// L'action qui fait écouter la radio : sans elle, le récepteur remplirait le réseau de
/// bruit jour et nuit. Elle prend la fréquence, en hertz, et une durée, en secondes.
pub(crate) const LISTEN_NAME: &str = "listen_radio";
const CAN_SEND: u64 = 1;
const CAN_HEAR: u64 = 2;
const MAX_HEARD: usize = 4_000;

/// Un message : son numéro et son contenu.
pub(crate) type Message = (u32, Vec<u8>);

/// Une entité de l'émetteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Port {
    key: u32,
    /// L'appareil secondaire qui la porte, ou zéro.
    part: u32,
}

/// Ce que l'émetteur sait faire.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Ports {
    pub(crate) infrared_out: Option<Port>,
    pub(crate) infrared_in: Option<Port>,
    pub(crate) radio_out: Option<Port>,
    pub(crate) radio_in: Option<Port>,
    /// L'action d'écoute.
    pub(crate) listen: Option<u32>,
    /// La seule fréquence que le récepteur radio entend, sans cette action. Zéro s'il ne la
    /// dit pas.
    pub(crate) radio_hz: u32,
}

/// Ce qu'un récepteur a entendu.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    Infrared(Vec<i32>),
    Radio(Vec<i32>),
}

fn find<'a>(all: &[(u32, Value<'a>)], wanted: u32) -> Option<Value<'a>> {
    all.iter().find(|(field, _)| *field == wanted).map(|(_, value)| *value)
}

impl Ports {
    /// Un appareil ESPHome ordinaire n'a rien de tout cela.
    pub(crate) fn is_empty(&self) -> bool {
        self.infrared_out.is_none() && self.radio_out.is_none()
    }

    /// Retient une entité. La première de chaque genre compte.
    pub(crate) fn add(&mut self, kind: u32, payload: &[u8]) {
        let Some(all) = fields(payload) else { return };
        let Some(key) = find(&all, 2).map(Value::fixed) else { return };
        if kind == SERVICE {
            if find(&all, 1).is_some_and(|name| name.text() == LISTEN_NAME) {
                self.listen = Some(key);
            }
            return;
        }
        let part = find(&all, 7).and_then(|part| u32::try_from(part.number()).ok()).unwrap_or(0);
        let can = find(&all, 8).map_or(0, Value::number);
        if kind == RADIO_LISTED && can & CAN_HEAR != 0 {
            self.radio_hz = find(&all, 9).and_then(|hz| u32::try_from(hz.number()).ok()).unwrap_or(0);
        }
        let (out, heard) = match kind {
            INFRARED_LISTED => (&mut self.infrared_out, &mut self.infrared_in),
            RADIO_LISTED => (&mut self.radio_out, &mut self.radio_in),
            _ => return,
        };
        let port = Port { key, part };
        if can & CAN_SEND != 0 {
            out.get_or_insert(port);
        }
        if can & CAN_HEAR != 0 {
            heard.get_or_insert(port);
        }
    }

    /// Lit ce qu'un des récepteurs a entendu.
    pub(crate) fn heard(&self, payload: &[u8]) -> Option<Heard> {
        let all = fields(payload)?;
        let key = find(&all, 2)?.fixed();
        let of = |port: Option<Port>| port.is_some_and(|port| port.key == key);
        let edges = || unpacked(find(&all, 3)?.bytes());
        if of(self.infrared_in) {
            edges().map(Heard::Infrared)
        } else if of(self.radio_in) {
            edges().map(Heard::Radio)
        } else {
            None
        }
    }

    /// Écoute une fréquence pendant quelques secondes, ou s'arrête avec zéro.
    pub(crate) fn listen(&self, hz: u32, seconds: u32) -> Option<Message> {
        let hz = Writer::default().float(3, hz.into()).done();
        let seconds = Writer::default().number(5, seconds * 2).done();
        Some((RUN, Writer::default().fixed(1, self.listen?).bytes(2, &hz).bytes(2, &seconds).done()))
    }
}

/// Émet un signal : ces durées, tant de fois.
pub(crate) fn send(port: Port, hz: u32, repeat: u32, edges: &[u32]) -> Message {
    let signed = |(at, us): (usize, &u32)| {
        let us = i32::try_from(*us).unwrap_or(i32::MAX);
        if at.is_multiple_of(2) { us } else { -us }
    };
    let edges: Vec<_> = edges.iter().enumerate().map(signed).collect();
    let message = Writer::default().number(1, port.part).fixed(2, port.key).number(3, hz).number(4, repeat);
    (SEND, message.bytes(5, &packed(&edges)).done())
}

/// Des entiers signés à la suite, en zigzag.
pub(crate) fn packed(edges: &[i32]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for us in edges {
        put_varint(&mut bytes, u64::from((us << 1 ^ us >> 31).cast_unsigned()));
    }
    bytes
}

pub(crate) fn unpacked(mut bytes: &[u8]) -> Option<Vec<i32>> {
    let mut edges = Vec::new();
    while !bytes.is_empty() {
        let (number, rest) = varint(bytes)?;
        let number = u32::try_from(number).ok()?;
        edges.push((number >> 1).cast_signed() ^ -(number & 1).cast_signed());
        if edges.len() > MAX_HEARD {
            return None;
        }
        bytes = rest;
    }
    Some(edges)
}

/// Le nom d'un appareil ESPHome, dans sa fiche.
pub(crate) fn name(about: &[u8]) -> Option<String> {
    let all = fields(about)?;
    let text = |wanted| {
        let name: String = find(&all, wanted)?.text().trim().chars().filter(|one| !one.is_control()).take(60).collect();
        (!name.is_empty()).then_some(name)
    };
    text(13).or_else(|| text(2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulated::{self, Asked, asked};

    fn ports() -> Ports {
        let mut ports = Ports::default();
        simulated::listed().iter().for_each(|(kind, payload)| ports.add(*kind, payload));
        ports
    }

    #[test]
    fn numbers_are_written_like_esphome() {
        // Le zigzag de protobuf : 0, -1, 1, -2, 2.
        assert_eq!(packed(&[0, -1, 1, -2, 2, 9_000]), [0, 1, 2, 3, 4, 0xd0, 0x8c, 0x01]);
        let edges = [9_000, -4_500, 560, i32::MAX, i32::MIN];
        assert_eq!(unpacked(&packed(&edges)).unwrap(), edges);
        assert_eq!(unpacked(&[0x80]), None);
    }

    #[test]
    fn a_request_says_what_it_must() {
        let ports = ports();
        assert!(!ports.is_empty());
        let (kind, payload) = send(ports.radio_out.unwrap(), 303_875_000, 10, &[350, 1_050]);
        let edges = vec![350, -1_050];
        let sent = Asked::Send { key: simulated::RADIO_OUT, hz: 303_875_000, repeat: 10, edges };
        assert_eq!(asked(kind, &payload), Some(sent));
        let (kind, payload) = ports.listen(315_000_000, 3).unwrap();
        assert_eq!(asked(kind, &payload), Some(Asked::Listen(315_000_000, 3)));
        let (kind, payload) = ports.listen(315_000_000, 0).unwrap();
        assert_eq!(asked(kind, &payload), Some(Asked::Listen(315_000_000, 0)));
    }

    #[test]
    fn only_its_own_ears_are_heard() {
        let heard = |key| ports().heard(&simulated::heard(key, &[5, -6]).1);
        assert_eq!(heard(simulated::INFRARED_IN), Some(Heard::Infrared(vec![5, -6])));
        assert_eq!(heard(simulated::RADIO_IN), Some(Heard::Radio(vec![5, -6])));
        assert_eq!(heard(0x99), None);
    }
}
