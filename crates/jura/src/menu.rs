//! Les boissons de la Z8 et leurs réglages permis, d'après la fiche de la machine.

use serde::{Deserialize, Serialize};

/// Un réglage d'une boisson.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Setting {
    /// La quantité de café moulu, de 1 à 10.
    Strength,
    /// En millilitres.
    Water,
    /// En secondes.
    Milk,
    /// En secondes.
    Foam,
    /// 0 basse, 1 normale, 2 élevée.
    Temperature,
    /// Le nombre de passages, pour une cafetière.
    Strokes,
    /// L'eau ajoutée à côté du café, en millilitres.
    Bypass,
    /// Entre le lait et le café, en secondes.
    Pause,
    /// De 1 à 10.
    FoamHeat,
    /// De 1 à 10.
    MilkHeat,
}

/// Comment un réglage s'écrit dans une demande.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// Cet octet, tel quel.
    Byte(usize),
    /// Cet octet, par pas de 5 ml.
    Ticks(usize),
    /// La moitié haute de cet octet.
    High(usize),
    /// La moitié basse de cet octet.
    Low(usize),
}

impl Setting {
    pub(crate) fn place(self) -> Place {
        match self {
            Self::Strength => Place::Byte(3),
            Self::Water => Place::Ticks(4),
            Self::Milk => Place::Byte(5),
            Self::Foam => Place::Byte(6),
            Self::Temperature => Place::Byte(7),
            Self::Strokes => Place::Byte(8),
            Self::Bypass => Place::Ticks(10),
            Self::Pause => Place::Byte(11),
            Self::FoamHeat => Place::High(14),
            Self::MilkHeat => Place::Low(14),
        }
    }

    const ALL: [(&'static str, Self); 10] = [
        ("strength", Self::Strength),
        ("water", Self::Water),
        ("milk", Self::Milk),
        ("foam", Self::Foam),
        ("temperature", Self::Temperature),
        ("strokes", Self::Strokes),
        ("bypass", Self::Bypass),
        ("pause", Self::Pause),
        ("foam-heat", Self::FoamHeat),
        ("milk-heat", Self::MilkHeat),
    ];

    /// Son identifiant parmi les réglages de l'appareil.
    pub(crate) fn id(self) -> &'static str {
        Self::ALL.iter().find(|(_, setting)| *setting == self).map_or("", |(id, _)| id)
    }

    pub(crate) fn from_id(written: &str) -> Option<Self> {
        Self::ALL.iter().find(|(id, _)| *id == written).map(|(_, setting)| *setting)
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Strength => "Force",
            Self::Water => "Eau",
            Self::Milk => "Lait",
            Self::Foam => "Mousse de lait",
            Self::Temperature => "Température",
            Self::Strokes => "Passages",
            Self::Bypass => "Eau ajoutée",
            Self::Pause => "Pause avant le café",
            Self::FoamHeat => "Chaleur de la mousse",
            Self::MilkHeat => "Chaleur du lait",
        }
    }

    pub(crate) fn unit(self) -> Option<&'static str> {
        match self {
            Self::Water | Self::Bypass => Some("ml"),
            Self::Milk | Self::Foam | Self::Pause => Some("s"),
            _ => None,
        }
    }
}

/// Les valeurs permises d'un réglage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(crate) usual: u16,
    pub(crate) min: u16,
    pub(crate) max: u16,
    pub(crate) step: u16,
}

impl Limits {
    pub(crate) fn allow(self, value: u16) -> bool {
        (self.min..=self.max).contains(&value) && (value - self.min).is_multiple_of(self.step)
    }
}

/// Ce qu'une boisson demande à la machine : une alerte n'empêche pas tout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Coffee,
    CoffeeMilk,
    Milk,
    Water,
}

impl Kind {
    pub(crate) fn has_coffee(self) -> bool {
        matches!(self, Self::Coffee | Self::CoffeeMilk)
    }

    pub(crate) fn has_milk(self) -> bool {
        matches!(self, Self::Milk | Self::CoffeeMilk)
    }
}

#[derive(Debug)]
pub(crate) struct Drink {
    pub(crate) code: u8,
    pub(crate) name: &'static str,
    pub(crate) kind: Kind,
    pub(crate) settings: &'static [(Setting, Limits)],
}

impl Drink {
    pub(crate) fn limits(&self, setting: Setting) -> Option<Limits> {
        self.settings.iter().find(|(known, _)| *known == setting).map(|(_, limits)| *limits)
    }
}

const fn strength(usual: u16) -> (Setting, Limits) {
    (Setting::Strength, Limits { usual, min: 1, max: 10, step: 1 })
}

const fn water(usual: u16, min: u16, max: u16) -> (Setting, Limits) {
    (Setting::Water, Limits { usual, min, max, step: 5 })
}

const fn bypass(usual: u16) -> (Setting, Limits) {
    (Setting::Bypass, Limits { usual, min: 0, max: 240, step: 5 })
}

const fn heat(usual: u16) -> (Setting, Limits) {
    (Setting::Temperature, Limits { usual, min: 0, max: 2, step: 1 })
}

const fn foam(usual: u16) -> (Setting, Limits) {
    (Setting::Foam, Limits { usual, min: 0, max: 120, step: 1 })
}

const fn milk(usual: u16) -> (Setting, Limits) {
    (Setting::Milk, Limits { usual, min: 1, max: 120, step: 1 })
}

const WARM: Limits = Limits { usual: 5, min: 1, max: 10, step: 1 };
const FOAM_HEAT: (Setting, Limits) = (Setting::FoamHeat, WARM);
const MILK_HEAT: (Setting, Limits) = (Setting::MilkHeat, WARM);
const PAUSE: (Setting, Limits) = (Setting::Pause, Limits { usual: 30, min: 0, max: 60, step: 1 });
const STROKES: (Setting, Limits) = (Setting::Strokes, Limits { usual: 3, min: 1, max: 5, step: 1 });

/// Dans l'ordre où les montrer.
pub(crate) const MENU: &[Drink] = &[
    drink(0x01, "Ristretto", Kind::Coffee, &[strength(8), water(25, 15, 80), heat(2)]),
    drink(0x02, "Espresso", Kind::Coffee, &[strength(8), water(45, 15, 80), heat(2)]),
    drink(0x03, "Café", Kind::Coffee, &[strength(5), water(100, 25, 240), heat(1)]),
    drink(0x28, "Café Barista", Kind::Coffee, &[strength(6), water(90, 25, 240), bypass(45), heat(1)]),
    drink(0x29, "Americano", Kind::Coffee, &[strength(7), water(120, 25, 240), bypass(100), heat(1)]),
    drink(
        0x2e,
        "Flat White",
        Kind::CoffeeMilk,
        &[strength(8), water(60, 25, 240), heat(1), milk(14), MILK_HEAT, foam(2), FOAM_HEAT],
    ),
    drink(0x04, "Cappuccino", Kind::CoffeeMilk, &[strength(5), water(60, 25, 240), heat(2), foam(14), FOAM_HEAT]),
    drink(
        0x07,
        "Latte macchiato",
        Kind::CoffeeMilk,
        &[strength(8), water(45, 25, 240), heat(2), milk(4), MILK_HEAT, foam(18), FOAM_HEAT, PAUSE],
    ),
    drink(
        0x05,
        "Café au lait",
        Kind::CoffeeMilk,
        &[strength(5), water(90, 25, 240), heat(1), milk(10), MILK_HEAT, foam(0), FOAM_HEAT],
    ),
    drink(0x06, "Espresso macchiato", Kind::CoffeeMilk, &[strength(8), water(45, 15, 80), heat(2), foam(5), FOAM_HEAT]),
    drink(0x0c, "Cafetière", Kind::Coffee, &[strength(5), water(105, 25, 240), bypass(75), STROKES, heat(2)]),
    drink(0x08, "Mousse de lait", Kind::Milk, &[foam(20), FOAM_HEAT, milk(1), MILK_HEAT]),
    drink(0x0a, "Lait chaud", Kind::Milk, &[milk(20), MILK_HEAT, foam(0), FOAM_HEAT]),
    drink(0x0d, "Eau chaude", Kind::Water, &[water(180, 25, 450), heat(2)]),
    drink(0x2d, "Eau pour thé vert", Kind::Water, &[water(180, 25, 450), heat(1)]),
    drink(0x3d, "Eau pour thé noir", Kind::Water, &[water(220, 25, 450), heat(2)]),
    drink(0x11, "2 ristrettos", Kind::Coffee, &[water(25, 15, 80), heat(2)]),
    drink(0x12, "2 espressos", Kind::Coffee, &[water(45, 15, 80), heat(2)]),
    drink(0x13, "2 cafés", Kind::Coffee, &[water(100, 25, 240), heat(1)]),
    drink(0x38, "2 cafés Barista", Kind::Coffee, &[water(90, 25, 240), bypass(40), heat(2)]),
    drink(0x39, "2 americanos", Kind::Coffee, &[water(120, 25, 240), bypass(90), heat(2)]),
];

const fn drink(code: u8, name: &'static str, kind: Kind, settings: &'static [(Setting, Limits)]) -> Drink {
    Drink { code, name, kind, settings }
}

pub(crate) fn find(code: u8) -> Option<&'static Drink> {
    MENU.iter().find(|drink| drink.code == code)
}

/// Les numéros d'article des Z8 vendues, tels que la machine les annonce.
const ARTICLES: [u16; 16] =
    [14002, 14013, 15062, 15063, 15147, 15192, 15205, 15207, 15213, 15299, 15300, 15302, 15304, 15305, 15308, 15309];

pub(crate) fn is_known(article: u16) -> bool {
    ARTICLES.contains(&article)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_drink_can_be_made_as_it_comes() {
        let codes: BTreeSet<_> = MENU.iter().map(|drink| drink.code).collect();
        assert_eq!(codes.len(), MENU.len());
        for drink in MENU {
            let settings: BTreeSet<_> = drink.settings.iter().map(|(setting, _)| setting).collect();
            assert_eq!(settings.len(), drink.settings.len(), "{}", drink.name);
            assert!(drink.settings.iter().all(|(_, limits)| limits.allow(limits.usual)), "{}", drink.name);
            assert_eq!(
                drink.kind.has_coffee() && drink.code & 0xf0 != 0x10 && drink.code & 0xf0 != 0x30,
                drink.limits(Setting::Strength).is_some(),
                "{}",
                drink.name
            );
        }
    }
}
