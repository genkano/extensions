//! Une machine : ses cafés, ses recettes, sa file et son entretien.

use std::collections::{BTreeMap, BTreeSet};

use genkano_link::Reading;
use serde::{Deserialize, Serialize};

use crate::care::Trend;
use crate::coffee::{Coffee, MAX_STEPS, Recipe};
use crate::machine::{Counter, Progress, Status, cups, upkeeps, wear};
use crate::menu::{MENU, Setting};
use crate::queue::{Queue, Seen};
use crate::radio::News;

pub(crate) const MAX_RECIPES: usize = 24;

/// Ce qui survit à un redémarrage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub(crate) struct Memory {
    /// La boisson montrée, et chaque boisson réglée autrement que d'origine.
    chosen: u8,
    coffees: BTreeMap<u8, Coffee>,
    recipes: Vec<Recipe>,
    /// Le nettoyage, le filtre et le détartrage.
    pub(crate) care: [Option<Trend>; 3],
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Written {
    chosen: Option<u8>,
    coffees: Vec<Coffee>,
    recipes: Vec<Recipe>,
    care: [Option<Trend>; 3],
}

impl TryFrom<Written> for Memory {
    type Error = &'static str;

    fn try_from(Written { chosen, coffees, recipes, care }: Written) -> Result<Self, &'static str> {
        let ids: BTreeSet<_> = recipes.iter().map(|recipe| recipe.id).collect();
        if recipes.len() > MAX_RECIPES || ids.len() != recipes.len() {
            return Err("les recettes sont illisibles");
        }
        let chosen = chosen.filter(|code| crate::menu::find(*code).is_some()).unwrap_or(MENU[0].code);
        let coffees = coffees.into_iter().map(|coffee| (coffee.drink().code, coffee)).collect();
        Ok(Self { chosen, coffees, recipes, care })
    }
}

impl From<Memory> for Written {
    fn from(Memory { chosen, coffees, recipes, care }: Memory) -> Self {
        Self { chosen: Some(chosen), coffees: coffees.into_values().collect(), recipes, care }
    }
}

impl Default for Memory {
    fn default() -> Self {
        Self { chosen: MENU[0].code, coffees: BTreeMap::new(), recipes: Vec::new(), care: [const { None }; 3] }
    }
}

/// La recette en train d'être écrite.
#[derive(Debug, Clone, Default)]
pub(crate) struct Draft {
    /// Celle qu'elle remplacera.
    pub(crate) id: Option<u32>,
    pub(crate) name: String,
    pub(crate) steps: Vec<Coffee>,
    pub(crate) same_cup: bool,
}

/// Ce que la machine a dit depuis qu'elle est jointe. Les compteurs restent après.
#[derive(Debug, Default)]
pub(crate) struct Known {
    pub(crate) status: Option<Status>,
    pub(crate) progress: Option<Progress>,
    pub(crate) total: Option<(u32, Vec<u32>)>,
    pub(crate) today: Option<u32>,
    pub(crate) upkeeps: Option<[u16; 6]>,
}

#[derive(Debug, Default)]
pub(crate) struct Barista {
    pub(crate) memory: Memory,
    pub(crate) draft: Draft,
    pub(crate) queue: Queue,
    pub(crate) known: Known,
    pub(crate) save: bool,
}

impl Barista {
    pub(crate) fn new(memory: Memory) -> Self {
        Self { memory, ..Self::default() }
    }

    /// La boisson montrée, avec les réglages de la maison.
    pub(crate) fn coffee(&self) -> Coffee {
        self.coffee_of(self.memory.chosen)
    }

    fn coffee_of(&self, code: u8) -> Coffee {
        let tuned = self.memory.coffees.get(&code).cloned();
        // Le code vient toujours de la carte.
        tuned.or_else(|| Coffee::usual(code).ok()).unwrap_or_else(Coffee::first)
    }

    pub(crate) fn recipes(&self) -> &[Recipe] {
        &self.memory.recipes
    }

    fn recipe(&self, id: u32) -> Result<&Recipe, &'static str> {
        self.recipes().iter().find(|recipe| recipe.id == id).ok_or("cette recette n'existe plus")
    }

    /// Retient ce que dit la machine.
    pub(crate) fn learn(&mut self, news: News, now_ms: u64) {
        match news {
            News::Status(status) => self.known.status = Some(status),
            News::Progress(progress) => {
                self.known.progress = Some(progress);
                self.queue.progressed(progress, now_ms);
            }
            News::Counts(Counter::Total, message) => {
                let Some((total, codes)) = cups(&message) else { return };
                let count = |code: u8| codes.get(usize::from(code)).copied().unwrap_or(0);
                if let Some(current) = self.queue.current() {
                    self.queue.counted(count(current.coffee.drink().code));
                }
                self.known.total = Some((total, codes));
            }
            News::Counts(Counter::Today, message) => self.known.today = cups(&message).map(|(total, _)| total),
            News::Counts(Counter::Done, message) => self.known.upkeeps = upkeeps(&message),
            News::Counts(Counter::Wear, message) => {
                for (trend, percent) in self.memory.care.iter_mut().zip(wear(&message).into_iter().flatten()) {
                    self.save |= match (&mut *trend, percent) {
                        (Some(trend), Some(percent)) => trend.note(now_ms, percent),
                        (None, None) => false,
                        (_, percent) => {
                            *trend = percent.map(|percent| Trend::new(now_ms, percent));
                            true
                        }
                    };
                }
            }
            News::Refused => self.queue.lost(),
            News::Lost => self.forget(),
            News::Nothing | News::Started => {}
        }
    }

    /// La machine n'est plus jointe.
    pub(crate) fn forget(&mut self) {
        self.queue.lost();
        self.known.status = None;
        self.known.progress = None;
    }

    /// La boisson à demander maintenant.
    pub(crate) fn advance(&mut self, now_ms: u64) -> Option<Coffee> {
        let seen = Seen { status: self.known.status.as_ref(), progress: self.known.progress };
        let code = self.queue.current().map(|waiting| usize::from(waiting.coffee.drink().code));
        let counts = self.known.total.as_ref().map(|(_, codes)| codes);
        let before = code.zip(counts).map(|(code, codes)| codes.get(code).copied().unwrap_or(0));
        self.queue.advance(seen, before, now_ms)
    }

    /// Un geste d'une personne.
    pub(crate) fn adjust(&mut self, control: &str, value: Option<&Reading>) -> Result<(), &'static str> {
        const ILLEGIBLE: &str = "ce réglage n'existe pas";
        let text = if let Some(Reading::Text(text)) = value { text.as_str() } else { "" };
        let (name, number) = match control.rsplit_once('-').and_then(|(name, id)| Some((name, id.parse().ok()?))) {
            Some((name, number)) => (name, number),
            None => (control, 0_u32),
        };
        let at = usize::try_from(number).unwrap_or(usize::MAX);
        match (name, text) {
            ("drink", code) => {
                self.memory.chosen = drink(code).ok_or(ILLEGIBLE)?;
                self.save = true;
            }
            ("make", _) => self.queue.push(self.coffee())?,
            ("usual", _) => self.save |= self.memory.coffees.remove(&self.memory.chosen).is_some(),
            ("keep", _) => self.add(self.coffee())?,
            ("add", code) => self.add(self.coffee_of(drink(code).ok_or(ILLEGIBLE)?))?,
            ("pour" | "recipe", "" | "make") => {
                let recipe = self.recipe(number)?.clone();
                self.queue.push_recipe(&recipe)?;
            }
            ("recipe", "edit") => {
                let Recipe { id, name, steps, same_cup } = self.recipe(number)?.clone();
                self.draft = Draft { id: Some(id), name, steps, same_cup };
            }
            ("recipe", "delete") => {
                self.recipe(number)?;
                self.memory.recipes.retain(|recipe| recipe.id != number);
                self.draft.id = self.draft.id.filter(|id| *id != number);
                self.save = true;
            }
            ("name", name) => name.trim().clone_into(&mut self.draft.name),
            ("step", "up") if (2..=self.draft.steps.len()).contains(&at) => self.draft.steps.swap(at - 1, at - 2),
            ("step", "remove") if (1..=self.draft.steps.len()).contains(&at) => drop(self.draft.steps.remove(at - 1)),
            ("same-cup", _) => self.draft.same_cup = value == Some(&Reading::On(true)),
            ("save", _) => self.keep()?,
            ("drop", _) => self.draft = Draft::default(),
            ("resume", _) => self.queue.resume()?,
            ("waiting", "remove") => self.queue.remove(number)?,
            ("clear", _) => self.queue.clear(),
            _ => self.tune(control, value).ok_or(ILLEGIBLE)??,
        }
        Ok(())
    }

    /// Règle la boisson montrée.
    fn tune(&mut self, control: &str, value: Option<&Reading>) -> Option<Result<(), &'static str>> {
        let setting = Setting::from_id(control)?;
        let value = match value? {
            Reading::Number(number) => u16::try_from(*number).ok()?,
            Reading::Text(text) => text.parse().ok()?,
            Reading::On(_) => return None,
        };
        let mut coffee = self.coffee();
        if coffee.set(setting, value).is_err() {
            return Some(Err("cette boisson n'accepte pas ce réglage"));
        }
        self.memory.coffees.insert(coffee.drink().code, coffee);
        self.save = true;
        Some(Ok(()))
    }

    fn add(&mut self, coffee: Coffee) -> Result<(), &'static str> {
        if self.draft.steps.len() >= MAX_STEPS {
            return Err("une recette compte 8 cafés au plus");
        }
        self.draft.steps.push(coffee);
        Ok(())
    }

    /// Garde la recette écrite.
    fn keep(&mut self) -> Result<(), &'static str> {
        let Draft { id, name, steps, same_cup } = &self.draft;
        let recipes = &mut self.memory.recipes;
        let free = recipes.iter().map(|recipe| recipe.id).max().unwrap_or(0).saturating_add(1);
        let recipe = Recipe::new(id.unwrap_or(free), name, steps.clone(), *same_cup)?;
        let same_name = |other: &Recipe| other.name.to_lowercase() == recipe.name.to_lowercase();
        if recipes.iter().any(|other| other.id != recipe.id && same_name(other)) {
            return Err("une autre recette porte déjà ce nom");
        }
        match recipes.iter().position(|other| other.id == recipe.id) {
            Some(at) => recipes[at] = recipe,
            None if recipes.len() >= MAX_RECIPES => return Err("il y a déjà 24 recettes : effaces-en une"),
            None => recipes.push(recipe),
        }
        self.draft = Draft::default();
        self.save = true;
        Ok(())
    }
}

/// Le code d'une boisson choisie dans une liste.
fn drink(written: &str) -> Option<u8> {
    written.parse().ok().filter(|code| crate::menu::find(*code).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Option<Reading> {
        Some(Reading::Text(text.into()))
    }

    fn adjust(barista: &mut Barista, control: &str, value: Option<Reading>) -> Result<(), &'static str> {
        barista.adjust(control, value.as_ref())
    }

    #[test]
    fn a_recipe_is_written_then_poured_in_one_tap() {
        let mut barista = Barista::default();
        assert!(adjust(&mut barista, "save", None).is_err());
        adjust(&mut barista, "drink", text("46")).unwrap();
        adjust(&mut barista, "strength", Some(Reading::Number(10))).unwrap();
        adjust(&mut barista, "keep", None).unwrap();
        adjust(&mut barista, "add", text("1")).unwrap();
        assert!(adjust(&mut barista, "save", None).is_err());
        adjust(&mut barista, "name", text(" Kim ")).unwrap();
        adjust(&mut barista, "save", None).unwrap();
        let kim = &barista.recipes()[0];
        assert_eq!((kim.id, kim.name.as_str(), kim.details().as_str()), (1, "Kim", "Flat White, puis Ristretto"));
        assert_eq!(kim.steps[0].get(Setting::Strength), Some(10));
        assert!(barista.save && barista.draft.steps.is_empty());

        adjust(&mut barista, "pour-1", None).unwrap();
        adjust(&mut barista, "recipe-1", text("make")).unwrap();
        assert_eq!(barista.queue.waiting().len(), 4);

        // Elle survit à un redémarrage, avec les réglages de la maison.
        let written = serde_json::to_vec(&barista.memory).unwrap();
        let again = Barista::new(serde_json::from_slice(&written).unwrap());
        assert_eq!(again.memory, barista.memory);
        assert_eq!(again.coffee().get(Setting::Strength), Some(10));
    }

    #[test]
    fn a_recipe_is_changed_and_deleted() {
        let mut barista = Barista::default();
        for name in ["Kim", "Sam"] {
            adjust(&mut barista, "add", text("1")).unwrap();
            adjust(&mut barista, "add", text("2")).unwrap();
            adjust(&mut barista, "name", text(name)).unwrap();
            adjust(&mut barista, "save", None).unwrap();
        }
        adjust(&mut barista, "recipe-1", text("edit")).unwrap();
        adjust(&mut barista, "step-2", text("up")).unwrap();
        adjust(&mut barista, "same-cup", Some(Reading::On(true))).unwrap();
        adjust(&mut barista, "name", text("sam")).unwrap();
        assert!(adjust(&mut barista, "save", None).is_err());
        adjust(&mut barista, "name", text("Kim")).unwrap();
        adjust(&mut barista, "save", None).unwrap();
        assert_eq!(
            (barista.recipes()[0].details().as_str(), barista.recipes()[0].same_cup),
            ("Espresso, puis Ristretto", true)
        );
        adjust(&mut barista, "recipe-1", text("delete")).unwrap();
        assert!(adjust(&mut barista, "pour-1", None).is_err());
        assert_eq!(barista.recipes().len(), 1);
        for wrong in ["step-0", "step-1", "step-9", "nothing", "waiting-7"] {
            assert!(adjust(&mut barista, wrong, text("remove")).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_coffee_tuned_at_home_can_be_reset() {
        let mut barista = Barista::default();
        adjust(&mut barista, "water", Some(Reading::Number(40))).unwrap();
        assert!(adjust(&mut barista, "water", Some(Reading::Number(41))).is_err());
        assert!(adjust(&mut barista, "milk", Some(Reading::Number(4))).is_err());
        adjust(&mut barista, "temperature", text("0")).unwrap();
        assert_eq!(barista.coffee().get(Setting::Water), Some(40));
        adjust(&mut barista, "usual", None).unwrap();
        assert_eq!(barista.coffee(), Coffee::usual(1).unwrap());
    }

    #[test]
    fn what_was_saved_is_checked() {
        for wrong in [
            r#"{"recipes":[{"id":1,"name":"a","steps":[{"drink":1}]},{"id":1,"name":"b","steps":[{"drink":1}]}]}"#,
            r#"{"coffees":[{"drink":1,"settings":{"water":999}}]}"#,
            r#"{"care":[{"first":[2,1],"last":[1,1]},null,null]}"#,
        ] {
            assert!(serde_json::from_str::<Memory>(wrong).is_err(), "{wrong}");
        }
        assert_eq!(serde_json::from_str::<Memory>("{}").unwrap(), Memory::default());
    }

    #[test]
    fn the_wear_is_followed() {
        let mut barista = Barista::default();
        barista.learn(News::Counts(Counter::Wear, vec![40, 0xff, 90]), 1);
        assert_eq!(
            barista.memory.care.each_ref().map(|care| care.as_ref().map(Trend::percent)),
            [Some(40), None, Some(90)]
        );
        barista.save = false;
        barista.learn(News::Counts(Counter::Wear, vec![40, 0xff, 90]), 2);
        assert!(!barista.save);
        barista.learn(News::Counts(Counter::Wear, vec![39, 10, 90]), 3);
        assert!(barista.save && barista.memory.care[1].is_some());
    }
}
