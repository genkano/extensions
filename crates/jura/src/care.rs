//! L'entretien : où en est chaque partie, et quand elle sera à faire.

use serde::{Deserialize, Serialize};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Avant, une estimation serait un hasard.
const KNOWN_FOR_MS: u64 = 2 * DAY_MS;
/// Au-delà, mieux vaut ne rien annoncer.
const FARTHEST_DAYS: u64 = 400;
/// Un tel retour en arrière veut dire que l'entretien vient d'être fait.
const DONE: u8 = 25;

/// Le pourcentage annoncé par la machine, suivi depuis le dernier entretien.
///
/// La fiche ne dit pas s'il monte ou s'il descend : son évolution le montre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Written")]
pub(crate) struct Trend {
    first: (u64, u8),
    last: (u64, u8),
}

#[derive(Deserialize)]
struct Written {
    first: (u64, u8),
    last: (u64, u8),
}

impl TryFrom<Written> for Trend {
    type Error = &'static str;

    fn try_from(Written { first, last }: Written) -> Result<Self, &'static str> {
        if first.0 > last.0 || first.1 > 100 || last.1 > 100 {
            return Err("un suivi d'entretien est illisible");
        }
        Ok(Self { first, last })
    }
}

impl Trend {
    pub(crate) fn new(at_ms: u64, percent: u8) -> Self {
        Self { first: (at_ms, percent), last: (at_ms, percent) }
    }

    pub(crate) fn percent(&self) -> u8 {
        self.last.1
    }

    /// Note une nouvelle mesure. Rend vrai si elle change quelque chose.
    pub(crate) fn note(&mut self, at_ms: u64, percent: u8) -> bool {
        if percent == self.last.1 || at_ms < self.last.0 {
            return false;
        }
        let rising = self.last.1 > self.first.1;
        let falling = self.last.1 < self.first.1;
        let back = (rising && percent < self.last.1) || (falling && percent > self.last.1);
        // Sans tendance encore, un grand saut est un entretien.
        let leap = !rising && !falling && percent.abs_diff(self.last.1) >= DONE;
        if back || leap {
            *self = Self::new(at_ms, percent);
        } else {
            self.last = (at_ms, percent);
        }
        true
    }

    /// Dans combien de jours l'entretien sera à faire, au rythme d'ici.
    pub(crate) fn days_left(&self, now_ms: u64) -> Option<u64> {
        let (spent_ms, moved) = (self.last.0 - self.first.0, u64::from(self.first.1.abs_diff(self.last.1)));
        if moved == 0 || spent_ms < KNOWN_FOR_MS {
            return None;
        }
        let rising = self.last.1 > self.first.1;
        let left = u64::from(if rising { 100 - self.last.1 } else { self.last.1 });
        let at_ms = self.last.0.saturating_add(left * spent_ms / moved);
        let days = at_ms.saturating_sub(now_ms).div_ceil(DAY_MS);
        (days <= FARTHEST_DAYS).then_some(days)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn followed(all: &[(u64, u8)]) -> Trend {
        let mut trend = Trend::new(all[0].0 * DAY_MS, all[0].1);
        for (day, percent) in &all[1..] {
            trend.note(day * DAY_MS, *percent);
        }
        trend
    }

    #[test]
    fn the_end_is_guessed_whichever_way_the_machine_counts() {
        assert_eq!(followed(&[(0, 80), (10, 70)]).days_left(10 * DAY_MS), Some(70));
        assert_eq!(followed(&[(0, 20), (10, 30)]).days_left(10 * DAY_MS), Some(70));
        // Le temps passe entre deux changements.
        assert_eq!(followed(&[(0, 80), (10, 70)]).days_left(40 * DAY_MS), Some(40));
        assert_eq!(followed(&[(0, 60), (10, 80), (20, 100)]).days_left(21 * DAY_MS), Some(0));
    }

    #[test]
    fn nothing_is_guessed_too_early_or_too_far() {
        assert_eq!(followed(&[(0, 80)]).days_left(0), None);
        assert_eq!(followed(&[(0, 80), (1, 79)]).days_left(DAY_MS), None);
        assert_eq!(followed(&[(0, 80), (10, 79)]).days_left(10 * DAY_MS), None);
    }

    #[test]
    fn a_new_filter_starts_over() {
        let trend = followed(&[(0, 20), (10, 10), (11, 100)]);
        assert_eq!((trend.percent(), trend.days_left(20 * DAY_MS)), (100, None));
        assert_eq!(followed(&[(0, 20), (10, 10), (11, 100), (21, 90)]).days_left(21 * DAY_MS), Some(90));
        assert!(!Trend::new(5, 20).note(4, 30));
        assert!(serde_json::from_str::<Trend>(r#"{"first":[5,20],"last":[4,20]}"#).is_err());
        assert!(serde_json::from_str::<Trend>(r#"{"first":[5,20],"last":[6,120]}"#).is_err());
    }
}
