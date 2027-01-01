//! La liaison avec la machine : un seul échange à la fois, le plus pressé d'abord.

use crate::coffee::Coffee;
use crate::machine::{BEAT, COUNT_ORDER, COUNTS, Counter, PROGRESS, Progress, START, STATUS, Status};
use crate::seal::{opened, scrambled, sealed};

/// La machine coupe la liaison après 20 secondes sans signe de vie.
const BEAT_MS: u64 = 9_000;
const WATCH_MS: u64 = 5_000;
/// Pendant une boisson.
const CLOSE_WATCH_MS: u64 = 1_000;
const COUNT_MS: u64 = 60_000;
const CLOSE_COUNT_MS: u64 = 10_000;
/// Le temps que met la machine à rassembler ses compteurs.
const GATHER_MS: u64 = 1_200;
const GATHER_AGAIN_MS: u64 = 800;
const GATHER_TRIES: u8 = 12;
const ANSWER_MS: u64 = 15_000;
/// Ce que la machine répond à une demande qu'elle ne comprend pas.
const REFUSED: u8 = 0x0e;

/// Un échange en attente de sa réponse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Beat,
    Start,
    Status,
    Progress,
    Count(Counter),
    Gathered(Counter),
    Counts(Counter),
}

/// Où en est la lecture des compteurs.
#[derive(Debug, Clone, Copy)]
enum Counting {
    Later(u64),
    Ask(Counter),
    Gather { counter: Counter, at_ms: u64, tries: u8 },
    Read(Counter),
}

/// Ce que l'hôte doit échanger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Exchange {
    Read(u16),
    Write(u16, Vec<u8>),
}

/// Ce que la machine vient d'apprendre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum News {
    Nothing,
    Started,
    Status(Status),
    Progress(Progress),
    Counts(Counter, Vec<u8>),
    /// La demande de boisson est refusée.
    Refused,
    /// La liaison ne sert plus à rien.
    Lost,
}

#[derive(Debug)]
pub(crate) struct Radio {
    key: u8,
    asked: Option<(Asked, u64)>,
    order: Option<Coffee>,
    beat_ms: u64,
    status_ms: u64,
    progress_ms: u64,
    counting: Counting,
    /// Une boisson coule.
    close: bool,
}

impl Radio {
    pub(crate) fn new(key: u8, now_ms: u64) -> Self {
        Self {
            key,
            asked: None,
            order: None,
            beat_ms: now_ms,
            status_ms: now_ms,
            progress_ms: now_ms,
            counting: Counting::Later(now_ms),
            close: false,
        }
    }

    pub(crate) fn order(&mut self, coffee: Coffee) {
        self.order = Some(coffee);
    }

    /// Regarde de plus près tant qu'une boisson coule.
    pub(crate) fn watch(&mut self, close: bool, now_ms: u64) {
        if close && !self.close {
            self.progress_ms = now_ms;
            if let Counting::Later(at_ms) = &mut self.counting {
                *at_ms = (*at_ms).min(now_ms + CLOSE_COUNT_MS);
            }
        }
        self.close = close;
    }

    /// L'échange suivant, s'il est temps.
    pub(crate) fn next(&mut self, now_ms: u64) -> Option<Exchange> {
        if self.asked.is_some() {
            return None;
        }
        let (asked, exchange) = self.wanted(now_ms)?;
        self.asked = Some((asked, now_ms + ANSWER_MS));
        Some(exchange)
    }

    fn wanted(&mut self, now_ms: u64) -> Option<(Asked, Exchange)> {
        if self.beat_ms <= now_ms {
            self.beat_ms = now_ms + BEAT_MS;
            return Some((Asked::Beat, Exchange::Write(BEAT, sealed(vec![0, 0x7f, 0x80], self.key))));
        }
        if let Some(coffee) = self.order.take() {
            return Some((Asked::Start, Exchange::Write(START, coffee.order(self.key))));
        }
        if self.status_ms <= now_ms {
            self.status_ms = now_ms + WATCH_MS;
            return Some((Asked::Status, Exchange::Read(STATUS)));
        }
        if self.progress_ms <= now_ms {
            self.progress_ms = now_ms + if self.close { CLOSE_WATCH_MS } else { WATCH_MS };
            return Some((Asked::Progress, Exchange::Read(PROGRESS)));
        }
        if let Counting::Later(at_ms) = self.counting
            && at_ms <= now_ms
        {
            self.counting = Counting::Ask(Counter::Total);
        }
        match self.counting {
            Counting::Ask(counter) => {
                let order = sealed(counter.order(), self.key);
                Some((Asked::Count(counter), Exchange::Write(COUNT_ORDER, order)))
            }
            Counting::Gather { counter, at_ms, .. } if at_ms <= now_ms => {
                Some((Asked::Gathered(counter), Exchange::Read(COUNT_ORDER)))
            }
            Counting::Read(counter) => Some((Asked::Counts(counter), Exchange::Read(COUNTS))),
            _ => None,
        }
    }

    /// Quand regarder de nouveau.
    pub(crate) fn wake_ms(&self) -> u64 {
        if let Some((_, deadline_ms)) = self.asked {
            return deadline_ms;
        }
        let counting = match self.counting {
            Counting::Later(at_ms) | Counting::Gather { at_ms, .. } => at_ms,
            Counting::Ask(_) | Counting::Read(_) => 0,
        };
        self.beat_ms.min(self.status_ms).min(self.progress_ms).min(counting)
    }

    /// La machine ne répond plus.
    pub(crate) fn is_silent(&self, now_ms: u64) -> bool {
        self.asked.is_some_and(|(_, deadline_ms)| deadline_ms <= now_ms)
    }

    /// La réponse à l'échange en cours, ou son échec. Une écriture répond par rien.
    pub(crate) fn answered(&mut self, answer: Option<&[u8]>, now_ms: u64) -> News {
        let Some((asked, _)) = self.asked.take() else { return News::Nothing };
        let clear = answer.and_then(|answer| opened(answer, self.key));
        match (asked, answer) {
            (Asked::Beat | Asked::Status, None) => News::Lost,
            (Asked::Start, None) => News::Refused,
            (Asked::Start, Some(_)) => News::Started,
            (Asked::Status, Some(_)) => clear.map_or(News::Lost, |bits| News::Status(Status::read(&bits))),
            (Asked::Progress, Some(_)) => {
                clear.map_or(News::Nothing, |message| News::Progress(Progress::read(&message)))
            }
            (Asked::Count(counter), Some(_)) => {
                self.counting = Counting::Gather { counter, at_ms: now_ms + GATHER_MS, tries: 0 };
                News::Nothing
            }
            (Asked::Gathered(counter), Some(answer)) => {
                self.gathered(counter, &scrambled(answer, self.key), now_ms);
                News::Nothing
            }
            (Asked::Counts(counter), Some(answer)) => {
                self.count_after(counter, now_ms);
                News::Counts(counter, scrambled(answer, self.key))
            }
            (Asked::Count(counter) | Asked::Gathered(counter) | Asked::Counts(counter), None) => {
                self.count_after(counter, now_ms);
                News::Nothing
            }
            (Asked::Beat, Some(_)) | (Asked::Progress, None) => News::Nothing,
        }
    }

    fn gathered(&mut self, counter: Counter, clear: &[u8], now_ms: u64) {
        let tries = if let Counting::Gather { tries, .. } = self.counting { tries } else { 0 };
        let waits = clear.first() == Some(&self.key) && clear.get(1) == Some(&0);
        if clear.first() == Some(&REFUSED) || (waits && tries >= GATHER_TRIES) {
            self.count_after(counter, now_ms);
        } else if waits {
            self.counting = Counting::Gather { counter, at_ms: now_ms + GATHER_AGAIN_MS, tries: tries + 1 };
        } else {
            self.counting = Counting::Read(counter);
        }
    }

    /// Le compteur suivant. Pendant une boisson, seul le total sert.
    fn count_after(&mut self, counter: Counter, now_ms: u64) {
        let next = Counter::ALL.iter().skip_while(|one| **one != counter).nth(1);
        self.counting = match next {
            _ if self.close => Counting::Later(now_ms + CLOSE_COUNT_MS),
            Some(next) => Counting::Ask(*next),
            None => Counting::Later(now_ms + COUNT_MS),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: u8 = 0x2a;

    #[test]
    fn a_sign_of_life_goes_first_and_one_exchange_at_a_time() {
        let mut radio = Radio::new(KEY, 0);
        radio.order(Coffee::usual(1).unwrap());
        assert_eq!(radio.next(0), Some(Exchange::Write(BEAT, vec![0x77, 0x65, 0x6d])));
        assert_eq!((radio.next(0), radio.wake_ms(), radio.is_silent(ANSWER_MS)), (None, ANSWER_MS, true));
        assert_eq!(radio.answered(Some(&[]), 0), News::Nothing);
        assert!(matches!(radio.next(0), Some(Exchange::Write(START, _))));
        assert_eq!(radio.answered(Some(&[]), 0), News::Started);
        assert_eq!(radio.next(0), Some(Exchange::Read(STATUS)));
        // Une réponse d'une autre clé ne veut rien dire.
        assert_eq!(radio.answered(Some(&[1, 2, 3]), 0), News::Lost);
    }

    #[test]
    fn counters_are_read_once_the_machine_has_them() {
        let mut radio = Radio::new(KEY, 0);
        for _ in 0..3 {
            radio.next(0).unwrap();
            radio.answered(Some(&sealed(vec![0, 0], KEY)), 0);
        }
        assert!(matches!(radio.next(0), Some(Exchange::Write(COUNT_ORDER, _))));
        radio.answered(Some(&[]), 0);
        assert_eq!((radio.next(0), radio.wake_ms()), (None, GATHER_MS));
        assert_eq!(radio.next(GATHER_MS), Some(Exchange::Read(COUNT_ORDER)));
        radio.answered(Some(&sealed(vec![0, 0], KEY)), GATHER_MS);
        assert_eq!(radio.next(GATHER_MS), None);
        assert_eq!(radio.next(GATHER_MS + GATHER_AGAIN_MS), Some(Exchange::Read(COUNT_ORDER)));
        radio.answered(Some(&sealed(vec![0, 1], KEY)), 2_000);
        assert_eq!(radio.next(2_000), Some(Exchange::Read(COUNTS)));
        let news = radio.answered(Some(&scrambled(&[0, 0, 7], KEY)), 2_000);
        assert_eq!(news, News::Counts(Counter::Total, vec![0, 0, 7]));
        // Le suivant est demandé, et un refus passe à celui d'après.
        radio.next(2_000);
        radio.answered(Some(&[]), 2_000);
        assert_eq!(radio.next(3_200), Some(Exchange::Read(COUNT_ORDER)));
        radio.answered(Some(&scrambled(&[REFUSED, 0], KEY)), 3_200);
        let wear = sealed(Counter::Wear.order(), KEY);
        assert_eq!(radio.next(3_200), Some(Exchange::Write(COUNT_ORDER, wear)));
    }
}
