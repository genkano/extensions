//! Écoute une touche de la vraie télécommande, jusqu'à pouvoir la rejouer.

use crate::board::Heard;
use crate::signal::{Signal, alike, frames};

/// Les fréquences essayées tour à tour, des plus courantes aux plus rares. 303,875 et
/// 350 MHz sont celles de bien des ventilateurs de plafond d'Amérique du Nord.
pub(crate) const SCANNED: [u32; 5] = [433_920_000, 303_875_000, 315_000_000, 350_000_000, 390_000_000];
/// Le temps passé sur chaque fréquence.
const STEP_MS: u64 = 1_000;
/// Une fréquence choisie s'écoute plus longtemps, et l'écoute se renouvelle avant sa fin.
const HOLD_MS: u64 = 10_000;
/// L'écoute s'arrête d'elle-même un peu après le moment où elle se renouvelle.
const MARGIN_S: u32 = 3;
/// Après un changement de fréquence, ce qui arrive encore vient de la précédente.
const SETTLE_MS: u64 = 100;
const PATIENCE_MS: u64 = 60_000;
/// Une touche radio est relâchée quand elle se tait depuis ce temps.
const RELEASE_MS: u64 = 600;
/// Du bruit ne se répète jamais autant.
const SAME: usize = 3;
const MAX_FRAMES: usize = 40;

/// Où chercher la touche.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Band {
    /// En infrarouge, et sur chaque fréquence radio tour à tour.
    #[default]
    Any,
    Infrared,
    Radio(u32),
}

/// Ce que l'écoute a donné.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Rien de nouveau.
    Waiting,
    /// La touche est à presser encore.
    Again,
    /// Le signal, ou les deux qu'elle envoie tour à tour.
    Learned(Vec<Signal>),
    /// Elle n'envoie jamais le même : le rejouer ne servirait à rien.
    Changing,
}

#[derive(Debug)]
pub(crate) struct Learning {
    /// La touche à apprendre.
    pub(crate) key: String,
    band: Band,
    /// Les signaux différents entendus à chaque appui.
    heard: Vec<Signal>,
    frames: Vec<Vec<u32>>,
    tuned: Option<(u32, u64)>,
    turn: usize,
    /// Le moment de changer ou de renouveler la fréquence.
    next_ms: u64,
    until_ms: u64,
    /// La dernière fois que la touche tenue a été entendue.
    last_ms: u64,
}

impl Learning {
    pub(crate) fn new(key: String, band: Band, now_ms: u64) -> Self {
        Self {
            key,
            band,
            heard: Vec::new(),
            frames: Vec::new(),
            tuned: None,
            turn: 0,
            next_ms: now_ms,
            until_ms: now_ms + PATIENCE_MS,
            last_ms: 0,
        }
    }

    pub(crate) fn is_over(&self, now_ms: u64) -> bool {
        self.until_ms <= now_ms
    }

    /// La touche a déjà été entendue une fois.
    pub(crate) fn has_heard(&self) -> bool {
        !self.heard.is_empty()
    }

    /// Une radio est écoutée, et devra être arrêtée.
    pub(crate) fn is_tuned(&self) -> bool {
        self.tuned.is_some()
    }

    pub(crate) fn wake_ms(&self) -> u64 {
        if self.band == Band::Infrared { self.until_ms } else { self.next_ms.min(self.until_ms) }
    }

    /// La fréquence à écouter à partir de maintenant, et le nombre de secondes. `only` est
    /// celle d'un récepteur qui n'en change pas.
    pub(crate) fn tune(&mut self, only: Option<u32>, now_ms: u64) -> Option<(u32, u32)> {
        if now_ms < self.next_ms {
            return None;
        }
        let (hz, step_ms) = match (self.band, only) {
            (Band::Infrared, _) => return None,
            (_, Some(hz)) | (Band::Radio(hz), None) => (hz, HOLD_MS),
            (Band::Any, None) => (SCANNED[self.turn % SCANNED.len()], STEP_MS),
        };
        self.turn += 1;
        self.next_ms = now_ms + step_ms;
        if self.tuned.is_none_or(|(before, _)| before != hz) {
            self.frames.clear();
            self.tuned = Some((hz, now_ms));
        }
        Some((hz, u32::try_from(step_ms / 1000).unwrap_or(1) + MARGIN_S))
    }

    pub(crate) fn hear(&mut self, heard: Heard, now_ms: u64) -> Step {
        match heard {
            // Un signal infrarouge arrive entier et sans bruit : un appui suffit. Une touche
            // de climatiseur n'envoie d'ailleurs jamais deux fois le même réglage.
            Heard::Infrared(edges) if !matches!(self.band, Band::Radio(_)) => {
                Signal::infrared(&edges).map_or(Step::Waiting, |signal| Step::Learned(vec![signal]))
            }
            Heard::Radio(edges) if self.band != Band::Infrared => self.hear_radio(&edges, now_ms),
            _ => Step::Waiting,
        }
    }

    fn hear_radio(&mut self, edges: &[i32], now_ms: u64) -> Step {
        let Some((hz, _)) = self.tuned.filter(|(_, since_ms)| now_ms >= since_ms + SETTLE_MS) else {
            return Step::Waiting;
        };
        for frame in frames(edges) {
            let same = self.frames.iter().filter(|known| alike(known, &frame)).count();
            if same + 1 < SAME {
                if self.frames.len() == MAX_FRAMES {
                    self.frames.remove(0);
                }
                self.frames.push(frame);
                continue;
            }
            let Some(signal) = Signal::radio(hz, &frame) else { continue };
            let released = now_ms.saturating_sub(self.last_ms) >= RELEASE_MS;
            self.last_ms = now_ms;
            if self.has_heard() && !released {
                continue;
            }
            self.frames.clear();
            return self.pressed(hz, signal, now_ms);
        }
        Step::Waiting
    }

    /// Certains ventilateurs ignorent deux fois le même signal : leur télécommande en
    /// envoie deux, tour à tour. Un code tournant, lui, ne revient jamais.
    fn pressed(&mut self, hz: u32, signal: Signal, now_ms: u64) -> Step {
        self.band = Band::Radio(hz);
        self.until_ms = now_ms + PATIENCE_MS;
        match self.heard.as_slice() {
            [] => {}
            [first] if first.is(&signal) => return Step::Learned(vec![signal]),
            [_] => {}
            [first, ..] if first.is(&signal) => return Step::Learned(std::mem::take(&mut self.heard)),
            _ => return Step::Changing,
        }
        self.heard.push(signal);
        Step::Again
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulated::{held, nec};

    fn radio() -> Learning {
        let mut learning = Learning::new("light".into(), Band::Radio(303_875_000), 0);
        assert_eq!(learning.tune(None, 0), Some((303_875_000, 13)));
        learning
    }

    fn press(learning: &mut Learning, code: u32, now_ms: u64) -> Step {
        learning.hear(Heard::Radio(held(code, 6, now_ms as u32)), now_ms)
    }

    #[test]
    fn a_radio_key_is_pressed_twice() {
        let mut learning = radio();
        // Trop tôt : la fréquence vient de changer.
        assert_eq!(press(&mut learning, 0xa5c, 50), Step::Waiting);
        assert_eq!(press(&mut learning, 0xa5c, 1_000), Step::Again);
        // Encore tenue.
        assert_eq!(press(&mut learning, 0xa5c, 1_400), Step::Waiting);
        assert_eq!(press(&mut learning, 0xa5c, 1_800), Step::Waiting);
        let Step::Learned(signals) = press(&mut learning, 0xa5c, 3_000) else { panic!() };
        assert_eq!((signals.len(), signals[0].hz()), (1, 303_875_000));
    }

    #[test]
    fn a_key_with_two_codes_keeps_both() {
        let mut learning = radio();
        assert_eq!(press(&mut learning, 0xa5c, 1_000), Step::Again);
        assert_eq!(press(&mut learning, 0xa5d, 3_000), Step::Again);
        let Step::Learned(signals) = press(&mut learning, 0xa5c, 5_000) else { panic!() };
        assert!(signals.len() == 2 && !signals[0].is(&signals[1]));
    }

    #[test]
    fn a_rolling_code_is_refused() {
        let mut learning = radio();
        for (at_ms, code, expected) in
            [(1_000, 0xa5c, Step::Again), (3_000, 0x3b1, Step::Again), (5_000, 0x777, Step::Changing)]
        {
            assert_eq!(press(&mut learning, code, at_ms), expected);
        }
    }

    #[test]
    fn every_frequency_has_its_turn() {
        let mut learning = Learning::new("light".into(), Band::Any, 0);
        let tuned: Vec<_> = (0..6).filter_map(|second| learning.tune(None, second * 1_000)).map(|(hz, _)| hz).collect();
        assert_eq!((&tuned[..5], tuned[5]), (&SCANNED[..], SCANNED[0]));
        assert_eq!(press(&mut learning, 0xa5c, 5_500), Step::Again);
        // Elle reste sur la fréquence trouvée.
        assert_eq!(learning.tune(None, 6_000), Some((SCANNED[0], 13)));
        assert!(!learning.is_over(65_000) && learning.is_over(66_000));
    }

    #[test]
    fn infrared_needs_one_press() {
        let mut learning = Learning::new("off".into(), Band::Any, 0);
        assert_eq!(learning.hear(Heard::Infrared(vec![300, -300]), 1), Step::Waiting);
        assert!(matches!(learning.hear(Heard::Infrared(nec(7, 1)), 2), Step::Learned(_)));
        assert_eq!(radio().hear(Heard::Infrared(nec(7, 1)), 2), Step::Waiting);
    }
}
