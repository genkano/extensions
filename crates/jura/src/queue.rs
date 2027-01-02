//! La file de cafés. Elle ne lance rien toute seule après une interruption : une tasse
//! manque peut-être sous la machine.

use std::collections::VecDeque;

use crate::coffee::{Coffee, Recipe};
use crate::machine::{Progress, Status};

pub(crate) const MAX_WAITING: usize = 16;

/// Une boisson qui ne commence pas dans ce délai est arrêtée.
const START_MS: u64 = 90_000;
/// Aucune boisson ne dure plus longtemps, même deux grandes tasses.
const LONGEST_MS: u64 = 8 * 60_000;
/// Une alerte réglée plus tard ne lance plus rien : la personne est peut-être partie.
const PATIENCE_MS: u64 = 5 * 60_000;
/// Le repos après « savoure » : la machine peut encore rincer le lait.
const REST_MS: u64 = 3_000;
/// « Savoure » peut rester affiché tant que la tasse est là.
const ENJOY_MS: u64 = 10_000;
/// Sans « savoure », un silence peut n'être qu'une pause entre le lait et le café.
const SILENCE_MS: u64 = 30_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Waiting {
    pub(crate) id: u32,
    pub(crate) coffee: Coffee,
    /// La recette dont il vient.
    pub(crate) recipe: Option<String>,
    /// Il coule dans la tasse du précédent.
    same_cup: bool,
}

/// Où en est la file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Phase {
    Idle,
    /// Attend que la personne change la tasse.
    Cup,
    /// Attend que la machine soit prête.
    Blocked {
        since_ms: u64,
        reason: &'static str,
    },
    /// La demande est partie, ou va partir.
    Starting {
        since_ms: u64,
        before: Option<u32>,
        /// Son compteur a augmenté : elle coule, ou elle a coulé.
        counted: bool,
    },
    Brewing {
        since_ms: u64,
        what: &'static str,
        /// Depuis quand la machine dit de savourer.
        done_ms: Option<u64>,
        /// Depuis quand elle ne fait plus rien.
        rest_ms: Option<u64>,
    },
    /// Attend que la personne décide de continuer.
    Stopped(&'static str),
}

/// Ce que la machine dit en ce moment.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Seen<'a> {
    pub(crate) status: Option<&'a Status>,
    pub(crate) progress: Option<Progress>,
}

#[derive(Debug)]
pub(crate) struct Queue {
    waiting: VecDeque<Waiting>,
    phase: Phase,
    next: u32,
}

impl Default for Queue {
    fn default() -> Self {
        Self { waiting: VecDeque::new(), phase: Phase::Idle, next: 1 }
    }
}

impl Queue {
    pub(crate) fn phase(&self) -> &Phase {
        &self.phase
    }

    /// Dans l'ordre, celui qui coule compris.
    pub(crate) fn waiting(&self) -> impl ExactSizeIterator<Item = &Waiting> {
        self.waiting.iter()
    }

    pub(crate) fn current(&self) -> Option<&Waiting> {
        self.waiting.front()
    }

    /// La boisson a été demandée à la machine et n'est pas finie.
    pub(crate) fn is_pouring(&self) -> bool {
        matches!(self.phase, Phase::Starting { .. } | Phase::Brewing { .. })
    }

    pub(crate) fn push(&mut self, coffee: Coffee) -> Result<(), &'static str> {
        self.extend(vec![coffee], None, false)
    }

    pub(crate) fn push_recipe(&mut self, recipe: &Recipe) -> Result<(), &'static str> {
        self.extend(recipe.steps.clone(), Some(&recipe.name), recipe.same_cup)
    }

    fn extend(&mut self, steps: Vec<Coffee>, recipe: Option<&str>, same_cup: bool) -> Result<(), &'static str> {
        if self.waiting.len() + steps.len() > MAX_WAITING {
            return Err("la file est pleine");
        }
        for (at, coffee) in steps.into_iter().enumerate() {
            let recipe = recipe.map(str::to_owned);
            self.waiting.push_back(Waiting { id: self.next, coffee, recipe, same_cup: same_cup && at > 0 });
            self.next = self.next.wrapping_add(1);
        }
        Ok(())
    }

    /// Retire une boisson qui n'a pas été demandée à la machine.
    pub(crate) fn remove(&mut self, id: u32) -> Result<(), &'static str> {
        let at = self.waiting.iter().position(|one| one.id == id).ok_or("ce café n'est plus dans la file")?;
        if at == 0 && self.is_pouring() {
            return Err("ce café est en cours : arrête-le sur la machine");
        }
        self.waiting.remove(at);
        // La suite ne coule plus dans la tasse prévue : il faut la vérifier.
        if let Some(next) = self.waiting.get_mut(at) {
            next.same_cup = false;
        }
        self.settle();
        Ok(())
    }

    /// Ne garde que ce qui coule.
    pub(crate) fn clear(&mut self) {
        let kept = usize::from(self.is_pouring());
        self.waiting.truncate(kept);
        self.settle();
    }

    fn settle(&mut self) {
        if self.waiting.is_empty() {
            self.phase = Phase::Idle;
        }
    }

    /// La tasse est en place, ou la personne veut continuer.
    pub(crate) fn resume(&mut self) -> Result<(), &'static str> {
        if !matches!(self.phase, Phase::Cup | Phase::Stopped(_)) {
            return Err("la file n'attend rien");
        }
        self.phase = Phase::Idle;
        Ok(())
    }

    /// Fait avancer la file. Rend la boisson à demander maintenant.
    pub(crate) fn advance(&mut self, seen: Seen<'_>, before: Option<u32>, now_ms: u64) -> Option<Coffee> {
        let late = |since_ms: u64, most_ms: u64| now_ms.saturating_sub(since_ms) > most_ms;
        match self.phase {
            // Une machine qui ne dit pas où elle en est compte quand même ses cafés. Le
            // compteur augmente dès le début : il ne prouve la fin qu'après ce délai.
            Phase::Starting { since_ms, counted: true, .. } if late(since_ms, START_MS) => self.finished(),
            Phase::Starting { since_ms, .. } if late(since_ms, START_MS) => {
                self.phase = Phase::Stopped("la machine n'a pas commencé ce café");
            }
            Phase::Brewing { since_ms, .. } if late(since_ms, LONGEST_MS) => {
                self.waiting.pop_front();
                self.phase = Phase::Stopped("la machine n'a pas dit que le café était fini");
                self.settle();
            }
            Phase::Idle | Phase::Blocked { .. } => {
                let coffee = &self.waiting.front()?.coffee;
                let busy = matches!(seen.progress, Some(Progress::Brewing(_) | Progress::Busy));
                let reason = match seen.status {
                    None => Some("la machine ne répond pas"),
                    Some(_) if busy => Some("la machine prépare déjà une boisson"),
                    Some(status) => status.blocking(coffee.drink().kind),
                };
                let Some(reason) = reason else {
                    let coffee = coffee.clone();
                    self.phase = Phase::Starting { since_ms: now_ms, before, counted: false };
                    return Some(coffee);
                };
                let since_ms = if let Phase::Blocked { since_ms, .. } = self.phase { since_ms } else { now_ms };
                self.phase = if late(since_ms, PATIENCE_MS) {
                    Phase::Stopped("la machine n'était pas prête")
                } else {
                    Phase::Blocked { since_ms, reason }
                };
            }
            _ => {}
        }
        None
    }

    /// La machine dit où en est la boisson. Finie trop tôt, elle laisserait partir la
    /// suivante vers une machine occupée, qui l'ignore.
    pub(crate) fn progressed(&mut self, progress: Progress, now_ms: u64) {
        let lasts = |since_ms: u64, least_ms: u64| now_ms.saturating_sub(since_ms) >= least_ms;
        match (&mut self.phase, progress) {
            (Phase::Starting { .. }, Progress::Brewing(what)) => {
                self.phase = Phase::Brewing { since_ms: now_ms, what, done_ms: None, rest_ms: None };
            }
            (Phase::Brewing { what, done_ms, rest_ms, .. }, Progress::Brewing(now)) => {
                (*what, *done_ms, *rest_ms) = (now, None, None);
            }
            (Phase::Brewing { what, done_ms, rest_ms, .. }, Progress::Done) => {
                (*what, *rest_ms) = ("termine la boisson", None);
                if lasts(*done_ms.get_or_insert(now_ms), ENJOY_MS) {
                    self.finished();
                }
            }
            (Phase::Brewing { done_ms, rest_ms, .. }, Progress::Busy) => {
                *done_ms = done_ms.map(|_| now_ms);
                *rest_ms = None;
            }
            (Phase::Brewing { done_ms: None, rest_ms, .. }, Progress::Other) => *rest_ms = None,
            (Phase::Brewing { done_ms, rest_ms, .. }, Progress::Idle | Progress::Other) => {
                let least_ms = if done_ms.is_some() { REST_MS } else { SILENCE_MS };
                if lasts(*rest_ms.get_or_insert(now_ms), least_ms) {
                    self.finished();
                }
            }
            // « Savoure » juste après une demande parle encore du café d'avant.
            _ => {}
        }
    }

    /// Le compteur de cette boisson.
    pub(crate) fn counted(&mut self, now: u32) {
        if let Phase::Starting { before: Some(before), counted, .. } = &mut self.phase {
            *counted |= now > *before;
        }
    }

    /// La machine a refusé la demande, ou la liaison s'est coupée avant de le savoir.
    pub(crate) fn lost(&mut self) {
        match &mut self.phase {
            Phase::Starting { .. } => {
                self.phase = Phase::Stopped("la liaison s'est coupée : regarde si ce café a coulé");
            }
            // Le temps passé sans nouvelles n'est pas du repos.
            Phase::Brewing { done_ms, rest_ms, .. } => (*done_ms, *rest_ms) = (None, None),
            _ => {}
        }
    }

    fn finished(&mut self) {
        self.waiting.pop_front();
        self.phase = match self.waiting.front() {
            Some(next) if !next.same_cup => Phase::Cup,
            _ => Phase::Idle,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ESPRESSO: u8 = 2;
    const FLAT_WHITE: u8 = 0x2e;

    fn coffee(code: u8) -> Coffee {
        Coffee::usual(code).unwrap()
    }

    fn kim(same_cup: bool) -> Recipe {
        Recipe::new(1, "Kim", vec![coffee(FLAT_WHITE), coffee(1)], same_cup).unwrap()
    }

    fn step(queue: &mut Queue, status: &Status, now_ms: u64) -> Option<u8> {
        let seen = Seen { status: Some(status), progress: Some(Progress::Idle) };
        queue.advance(seen, Some(10), now_ms).map(|coffee| coffee.drink().code)
    }

    fn brew(queue: &mut Queue) {
        queue.progressed(Progress::Brewing("moud le café"), 0);
        queue.progressed(Progress::Done, 0);
        assert!(queue.is_pouring());
        queue.progressed(Progress::Idle, 1_000);
        queue.progressed(Progress::Idle, 1_000 + REST_MS);
    }

    #[test]
    fn a_recipe_waits_for_another_cup() {
        let (mut queue, ready) = (Queue::default(), Status::default());
        queue.push_recipe(&kim(false)).unwrap();
        assert_eq!(step(&mut queue, &ready, 0), Some(FLAT_WHITE));
        assert_eq!(step(&mut queue, &ready, 0), None);
        // La fin du café d'avant ne compte pas.
        queue.progressed(Progress::Done, 0);
        assert!(queue.is_pouring());
        brew(&mut queue);
        assert_eq!(queue.phase(), &Phase::Cup);
        assert_eq!(step(&mut queue, &ready, 0), None);
        queue.resume().unwrap();
        assert_eq!(step(&mut queue, &ready, 0), Some(1));
        brew(&mut queue);
        assert_eq!((queue.phase(), queue.waiting().len()), (&Phase::Idle, 0));
        assert!(queue.resume().is_err());
    }

    #[test]
    fn a_recipe_in_one_cup_goes_on_by_itself() {
        let (mut queue, ready) = (Queue::default(), Status::default());
        queue.push_recipe(&kim(true)).unwrap();
        queue.push(coffee(ESPRESSO)).unwrap();
        assert_eq!(step(&mut queue, &ready, 0), Some(FLAT_WHITE));
        brew(&mut queue);
        assert_eq!(step(&mut queue, &ready, 0), Some(1));
        brew(&mut queue);
        assert_eq!(queue.phase(), &Phase::Cup);
    }

    #[test]
    fn nothing_starts_long_after_the_person_left() {
        let (mut queue, no_water) = (Queue::default(), Status::read(&[0b0100_0000]));
        queue.push(coffee(ESPRESSO)).unwrap();
        assert_eq!(step(&mut queue, &no_water, 0), None);
        assert_eq!(queue.phase(), &Phase::Blocked { since_ms: 0, reason: "Remplis le réservoir d'eau" });
        assert_eq!(step(&mut queue, &no_water, PATIENCE_MS + 1), None);
        assert_eq!(step(&mut queue, &Status::default(), PATIENCE_MS + 2), None);
        queue.resume().unwrap();
        assert_eq!(step(&mut queue, &Status::default(), PATIENCE_MS + 3), Some(ESPRESSO));
    }

    #[test]
    fn a_coffee_is_never_asked_twice_by_itself() {
        let (mut queue, ready) = (Queue::default(), Status::default());
        queue.push(coffee(ESPRESSO)).unwrap();
        step(&mut queue, &ready, 0);
        queue.lost();
        assert_eq!(step(&mut queue, &ready, 1), None);
        queue.resume().unwrap();
        assert_eq!(step(&mut queue, &ready, 2), Some(ESPRESSO));
        assert_eq!(step(&mut queue, &ready, START_MS + 3), None);
        assert!(matches!(queue.phase(), Phase::Stopped(_)));
        queue.clear();
        assert_eq!(queue.phase(), &Phase::Idle);
    }

    #[test]
    fn a_silent_machine_is_followed_by_its_counters() {
        let (mut queue, ready) = (Queue::default(), Status::default());
        queue.push_recipe(&kim(false)).unwrap();
        step(&mut queue, &ready, 0);
        queue.counted(10);
        // Le compteur augmente quand le café commence.
        queue.counted(11);
        assert_eq!(step(&mut queue, &ready, START_MS), None);
        assert!(queue.is_pouring());
        step(&mut queue, &ready, START_MS + 1);
        assert_eq!(queue.phase(), &Phase::Cup);
    }

    #[test]
    fn a_pause_between_milk_and_coffee_is_not_the_end() {
        let (mut queue, ready) = (Queue::default(), Status::default());
        queue.push_recipe(&kim(true)).unwrap();
        step(&mut queue, &ready, 0);
        queue.counted(11);
        let pauses = [Progress::Busy, Progress::Other, Progress::Idle];
        for (at, pause) in (0..).zip(pauses) {
            let now_ms = at * 60_000;
            queue.progressed(Progress::Brewing("verse le lait"), now_ms);
            for second in 1..30 {
                queue.progressed(pause, now_ms + second * 1_000);
                assert_eq!((step(&mut queue, &ready, now_ms), queue.waiting().len()), (None, 2));
            }
        }
        queue.progressed(Progress::Brewing("verse le café"), 200_000);
        // Elle rince encore le lait.
        queue.progressed(Progress::Done, 201_000);
        queue.progressed(Progress::Busy, 230_000);
        queue.progressed(Progress::Idle, 231_000);
        assert!(queue.is_pouring());
        queue.progressed(Progress::Idle, 231_000 + REST_MS);
        assert_eq!((queue.phase(), queue.waiting().len()), (&Phase::Idle, 1));
    }

    #[test]
    fn a_coffee_ends_even_without_a_clear_rest() {
        let ready = Status::default();
        for (last, least_ms) in [(Progress::Done, ENJOY_MS), (Progress::Idle, SILENCE_MS)] {
            let mut queue = Queue::default();
            queue.push(coffee(ESPRESSO)).unwrap();
            step(&mut queue, &ready, 0);
            queue.progressed(Progress::Brewing("verse le café"), 0);
            queue.progressed(last, 0);
            queue.progressed(last, least_ms - 1);
            assert!(queue.is_pouring());
            queue.progressed(last, least_ms);
            assert_eq!(queue.phase(), &Phase::Idle);
        }
    }

    #[test]
    fn what_pours_stays_when_the_rest_is_removed() {
        let (mut queue, ready) = (Queue::default(), Status::default());
        queue.push_recipe(&kim(true)).unwrap();
        step(&mut queue, &ready, 0);
        let ids: Vec<_> = queue.waiting().map(|one| one.id).collect();
        assert!(queue.remove(ids[0]).is_err());
        queue.remove(ids[1]).unwrap();
        assert!(queue.remove(ids[1]).is_err());
        queue.push(coffee(ESPRESSO)).unwrap();
        queue.clear();
        assert_eq!((queue.waiting().len(), queue.is_pouring()), (1, true));
        for _ in 1..MAX_WAITING {
            queue.push(coffee(ESPRESSO)).unwrap();
        }
        assert!(queue.push(coffee(ESPRESSO)).is_err());
    }

    #[test]
    fn a_drink_made_by_hand_goes_first() {
        let (mut queue, ready) = (Queue::default(), Status::default());
        queue.push(coffee(ESPRESSO)).unwrap();
        for progress in [Progress::Brewing("moud le café"), Progress::Busy] {
            let seen = Seen { status: Some(&ready), progress: Some(progress) };
            assert_eq!(queue.advance(seen, None, 0), None);
            assert!(matches!(queue.phase(), Phase::Blocked { .. }));
        }
        assert_eq!(step(&mut queue, &ready, 1), Some(ESPRESSO));
    }
}
