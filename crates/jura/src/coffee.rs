//! Un café précis, et les recettes de plusieurs cafés.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::menu::{Drink, MENU, Place, Setting, find};
use crate::seal::sealed;

/// La longueur d'une demande.
const LENGTH: usize = 16;

/// Une boisson et tous ses réglages, toujours permis par la machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub(crate) struct Coffee {
    drink: &'static Drink,
    settings: BTreeMap<Setting, u16>,
}

impl PartialEq for Drink {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code
    }
}

impl Eq for Drink {}

/// La boisson ou un de ses réglages n'existe pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Impossible;

impl std::fmt::Display for Impossible {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ce café n'est pas possible avec cette machine")
    }
}

#[derive(Serialize, Deserialize)]
struct Written {
    drink: u8,
    #[serde(default)]
    settings: BTreeMap<Setting, u16>,
}

impl TryFrom<Written> for Coffee {
    type Error = Impossible;

    fn try_from(Written { drink, settings }: Written) -> Result<Self, Impossible> {
        let mut coffee = Self::usual(drink)?;
        for (setting, value) in settings {
            coffee.set(setting, value)?;
        }
        Ok(coffee)
    }
}

impl From<Coffee> for Written {
    fn from(Coffee { drink, settings }: Coffee) -> Self {
        Self { drink: drink.code, settings }
    }
}

impl Coffee {
    /// La boisson comme la machine la propose.
    pub(crate) fn usual(code: u8) -> Result<Self, Impossible> {
        let drink = find(code).ok_or(Impossible)?;
        let settings = drink.settings.iter().map(|(setting, limits)| (*setting, limits.usual)).collect();
        Ok(Self { drink, settings })
    }

    /// La première boisson de la carte.
    pub(crate) fn first() -> Self {
        let drink = &MENU[0];
        let settings = drink.settings.iter().map(|(setting, limits)| (*setting, limits.usual)).collect();
        Self { drink, settings }
    }

    pub(crate) fn drink(&self) -> &'static Drink {
        self.drink
    }

    pub(crate) fn get(&self, setting: Setting) -> Option<u16> {
        self.settings.get(&setting).copied()
    }

    pub(crate) fn set(&mut self, setting: Setting, value: u16) -> Result<(), Impossible> {
        let limits = self.drink.limits(setting).ok_or(Impossible)?;
        if !limits.allow(value) {
            return Err(Impossible);
        }
        self.settings.insert(setting, value);
        Ok(())
    }

    /// Ses principaux réglages, pour la reconnaître dans une liste.
    pub(crate) fn details(&self) -> String {
        let get = |setting| self.get(setting).unwrap_or_default();
        let (water, milk, foam) = (get(Setting::Water), get(Setting::Milk), get(Setting::Foam));
        match self.get(Setting::Strength) {
            Some(strength) => format!("force {strength}, {water} ml"),
            None if self.drink.kind.has_milk() => format!("lait {milk} s, mousse {foam} s"),
            None => format!("{water} ml"),
        }
    }

    /// La demande à écrire à la machine qui annonce cette clé.
    pub(crate) fn order(&self, key: u8) -> Vec<u8> {
        let mut order = vec![0; LENGTH];
        order[1] = self.drink.code;
        // Toujours présent dans les demandes qu'une machine accepte.
        order[9] = 1;
        for (setting, value) in &self.settings {
            // Les bornes de la carte tiennent toutes dans un octet, une fois comptées en pas.
            let byte = |value: u16| u8::try_from(value).unwrap_or(u8::MAX);
            match setting.place() {
                Place::Byte(at) => order[at] = byte(*value),
                Place::Ticks(at) => order[at] = byte(value / 5),
                Place::High(at) => order[at] |= byte(*value) << 4,
                Place::Low(at) => order[at] |= byte(*value) & 15,
            }
        }
        order[LENGTH - 1] = key;
        sealed(order, key)
    }
}

/// Un café à soi, en une ou plusieurs étapes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "WrittenRecipe")]
pub(crate) struct Recipe {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) steps: Vec<Coffee>,
    /// Tout coule dans la même tasse, sans attendre qu'on la change.
    pub(crate) same_cup: bool,
}

/// Les étapes d'une recette.
pub(crate) const MAX_STEPS: usize = 8;
pub(crate) const MAX_NAME: u16 = 40;

#[derive(Deserialize)]
struct WrittenRecipe {
    id: u32,
    name: String,
    steps: Vec<Coffee>,
    #[serde(default)]
    same_cup: bool,
}

impl TryFrom<WrittenRecipe> for Recipe {
    type Error = &'static str;

    fn try_from(WrittenRecipe { id, name, steps, same_cup }: WrittenRecipe) -> Result<Self, &'static str> {
        Self::new(id, &name, steps, same_cup)
    }
}

impl Recipe {
    pub(crate) fn new(id: u32, name: &str, steps: Vec<Coffee>, same_cup: bool) -> Result<Self, &'static str> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > usize::from(MAX_NAME) || name.contains(char::is_control) {
            return Err("donne d'abord un nom à ta recette");
        }
        if steps.is_empty() {
            return Err("ajoute d'abord un café à ta recette");
        }
        if steps.len() > MAX_STEPS {
            return Err("une recette compte 8 cafés au plus");
        }
        Ok(Self { id, name: name.to_owned(), steps, same_cup })
    }

    /// Ses cafés, dans l'ordre.
    pub(crate) fn details(&self) -> String {
        self.steps.iter().map(|step| step.drink().name).collect::<Vec<_>>().join(", puis ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seal::scrambled;

    fn coffee(written: &str) -> Result<Coffee, serde_json::Error> {
        serde_json::from_str(written)
    }

    /// L'exemple publié : un café de force 4, 100 ml, à température normale.
    #[test]
    fn the_published_coffee_is_ordered_the_same_way() {
        let coffee = coffee(r#"{"drink":3,"settings":{"strength":4,"water":100,"temperature":1}}"#).unwrap();
        let wanted = [0x2a, 3, 0, 4, 20, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0x2a];
        assert_eq!(scrambled(&coffee.order(0x2a), 0x2a), wanted);
    }

    #[test]
    fn milk_and_its_heat_have_their_own_place() {
        let mut flat = Coffee::usual(0x2e).unwrap();
        flat.set(Setting::FoamHeat, 10).unwrap();
        flat.set(Setting::MilkHeat, 3).unwrap();
        assert_eq!(scrambled(&flat.order(7), 7), [7, 0x2e, 0, 8, 12, 14, 2, 1, 0, 1, 0, 0, 0, 0, 0xa3, 7]);
        assert_eq!(flat.details(), "force 8, 60 ml");
    }

    #[test]
    fn an_impossible_coffee_is_never_ordered() {
        for wrong in [
            r#"{"drink":9}"#,
            r#"{"drink":1,"settings":{"water":240}}"#,
            r#"{"drink":1,"settings":{"water":27}}"#,
            r#"{"drink":1,"settings":{"milk":5}}"#,
            r#"{"drink":17,"settings":{"strength":5}}"#,
        ] {
            assert!(coffee(wrong).is_err(), "{wrong}");
        }
        // Chaque quantité tient dans son octet.
        for drink in MENU {
            let mut most = Coffee::usual(drink.code).unwrap();
            for (setting, limits) in drink.settings {
                most.set(*setting, limits.max).unwrap();
                assert!(limits.max / if matches!(setting.place(), Place::Ticks(_)) { 5 } else { 1 } <= 255);
            }
            let written = serde_json::to_string(&most).unwrap();
            assert_eq!(coffee(&written).unwrap(), most);
        }
    }

    #[test]
    fn a_recipe_has_a_name_and_steps() {
        let steps = || vec![Coffee::usual(0x2e).unwrap(), Coffee::usual(1).unwrap()];
        let kim = Recipe::new(1, " Kim ", steps(), false).unwrap();
        assert_eq!((kim.name.as_str(), kim.details().as_str()), ("Kim", "Flat White, puis Ristretto"));
        let written = serde_json::to_string(&kim).unwrap();
        assert_eq!(serde_json::from_str::<Recipe>(&written).unwrap(), kim);
        assert!(Recipe::new(1, " ", steps(), false).is_err());
        assert!(Recipe::new(1, "Kim", Vec::new(), false).is_err());
        assert!(Recipe::new(1, "Kim", vec![Coffee::usual(1).unwrap(); 9], false).is_err());
        assert!(serde_json::from_str::<Recipe>(r#"{"id":1,"name":"","steps":[{"drink":1}]}"#).is_err());
    }
}
