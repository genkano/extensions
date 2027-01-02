//! Un appareil commandé par télécommande, ses touches, et l'état qu'on lui suppose.

use std::collections::BTreeMap;

use genkano_model::DeviceId;
use serde::{Deserialize, Serialize};

use crate::learning::Band;
use crate::signal::Signal;

/// Au-delà, les réglages ne tiennent plus dans ce que l'hôte accepte.
pub(crate) const MAX_KEYS: usize = 45;
pub(crate) const MAX_NAME: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    AirConditioner,
    Fireplace,
    Fan,
    Light,
    Other,
}

/// Ce que commande une touche. Un ventilateur et sa lumière sont deux appareils de la maison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Part {
    Main,
    Light,
}

/// Ce que fait une touche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Role {
    On,
    Off,
    /// Allume ou éteint, selon l'état de l'appareil.
    Toggle,
    /// Une vitesse, ou un réglage complet de climatiseur. Elle allume l'appareil.
    Level,
    /// Un geste qui ne change pas l'état connu.
    Press,
}

/// Une touche habituelle de ce genre d'appareil.
pub(crate) struct Slot {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    part: Part,
    role: Role,
}

const fn slot(id: &'static str, name: &'static str, part: Part, role: Role) -> Slot {
    Slot { id, name, part, role }
}

const POWER: [Slot; 3] = [
    slot("toggle", "Marche ou arrêt (même touche)", Part::Main, Role::Toggle),
    slot("on", "Allumer", Part::Main, Role::On),
    slot("off", "Éteindre", Part::Main, Role::Off),
];
/// Le même bouton d'un climatiseur envoie presque toujours un signal pour allumer et un
/// autre pour éteindre : ces deux touches passent avant celle qui fait les deux.
const AIR_CONDITIONER: [Slot; 3] = {
    let [toggle, on, off] = POWER;
    [on, off, toggle]
};
const FIREPLACE: [Slot; 9] = {
    let [toggle, on, off] = POWER;
    [
        toggle,
        on,
        off,
        slot("flames", "Flammes", Part::Main, Role::Press),
        slot("heat", "Chaleur", Part::Main, Role::Press),
        slot("warmer", "Plus chaud", Part::Main, Role::Press),
        slot("cooler", "Moins chaud", Part::Main, Role::Press),
        slot("color", "Couleur", Part::Main, Role::Press),
        slot("timer", "Minuterie", Part::Main, Role::Press),
    ]
};
const FAN: [Slot; 16] = [
    slot("off", "Arrêter le ventilateur", Part::Main, Role::Off),
    slot("toggle", "Marche ou arrêt du ventilateur (même touche)", Part::Main, Role::Toggle),
    slot("speed-1", "Vitesse 1", Part::Main, Role::Level),
    slot("speed-2", "Vitesse 2", Part::Main, Role::Level),
    slot("speed-3", "Vitesse 3", Part::Main, Role::Level),
    slot("speed-4", "Vitesse 4", Part::Main, Role::Level),
    slot("speed-5", "Vitesse 5", Part::Main, Role::Level),
    slot("speed-6", "Vitesse 6", Part::Main, Role::Level),
    slot("reverse", "Inverser le sens", Part::Main, Role::Press),
    slot("timer", "Minuterie", Part::Main, Role::Press),
    slot("light", "Lumière (même touche)", Part::Light, Role::Toggle),
    slot("light-on", "Allumer la lumière", Part::Light, Role::On),
    slot("light-off", "Éteindre la lumière", Part::Light, Role::Off),
    slot("brighter", "Plus de lumière", Part::Light, Role::Press),
    slot("dimmer", "Moins de lumière", Part::Light, Role::Press),
    slot("tint", "Teinte de la lumière", Part::Light, Role::Press),
];
const LIGHT: [Slot; 6] = {
    let [toggle, on, off] = POWER;
    [
        toggle,
        on,
        off,
        slot("brighter", "Plus de lumière", Part::Main, Role::Press),
        slot("dimmer", "Moins de lumière", Part::Main, Role::Press),
        slot("tint", "Teinte de la lumière", Part::Main, Role::Press),
    ]
};

impl Kind {
    pub(crate) const ALL: [Self; 5] = [Self::AirConditioner, Self::Fireplace, Self::Fan, Self::Light, Self::Other];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::AirConditioner => "air-conditioner",
            Self::Fireplace => "fireplace",
            Self::Fan => "fan",
            Self::Light => "light",
            Self::Other => "other",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::AirConditioner => "Climatiseur",
            Self::Fireplace => "Foyer électrique",
            Self::Fan => "Ventilateur de plafond",
            Self::Light => "Lumière",
            Self::Other => "Autre appareil",
        }
    }

    pub(crate) fn slots(self) -> &'static [Slot] {
        match self {
            Self::AirConditioner => &AIR_CONDITIONER,
            Self::Other => &POWER,
            Self::Fireplace => &FIREPLACE,
            Self::Fan => &FAN,
            Self::Light => &LIGHT,
        }
    }

    /// Ce que fait une touche ajoutée par la personne. Chaque touche d'un climatiseur
    /// envoie tous ses réglages à la fois.
    fn added(self) -> Role {
        if self == Self::AirConditioner { Role::Level } else { Role::Press }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Key {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) part: Part,
    pub(crate) role: Role,
    /// Aucun tant qu'elle n'est pas apprise. Deux s'ils partent tour à tour.
    #[serde(default)]
    pub(crate) signals: Vec<Signal>,
    /// Le deuxième signal est le prochain.
    #[serde(default)]
    second: bool,
}

/// L'état supposé : ces appareils ne répondent pas.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Guess {
    pub(crate) on: bool,
    /// La dernière vitesse, ou le dernier réglage.
    pub(crate) level: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Appliance {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    /// L'adresse de l'émetteur.
    pub(crate) board: String,
    pub(crate) keys: Vec<Key>,
    #[serde(default)]
    pub(crate) guesses: BTreeMap<Part, Guess>,
}

/// Un nom écrit par une personne, sans ce qui ne se voit pas.
pub(crate) fn named(text: &str) -> Option<String> {
    let name = text.trim();
    let right = !name.is_empty() && name.chars().count() <= MAX_NAME && !name.contains(char::is_control);
    right.then(|| name.to_owned())
}

impl Appliance {
    pub(crate) fn new(name: String, kind: Kind, board: String) -> Self {
        let key = |slot: &Slot| Key {
            id: slot.id.to_owned(),
            name: slot.name.to_owned(),
            part: slot.part,
            role: slot.role,
            signals: Vec::new(),
            second: false,
        };
        Self { name, kind, board, keys: kind.slots().iter().map(key).collect(), guesses: BTreeMap::new() }
    }

    pub(crate) fn key(&self, id: &str) -> Option<&Key> {
        self.keys.iter().find(|key| key.id == id)
    }

    pub(crate) fn key_mut(&mut self, id: &str) -> Option<&mut Key> {
        self.keys.iter_mut().find(|key| key.id == id)
    }

    /// Les touches apprises.
    pub(crate) fn learned(&self) -> impl Iterator<Item = &Key> {
        self.keys.iter().filter(|key| !key.signals.is_empty())
    }

    fn find(&self, part: Part, role: Role) -> Option<&Key> {
        self.learned().find(|key| key.part == part && key.role == role)
    }

    pub(crate) fn guess(&self, part: Part) -> Guess {
        self.guesses.get(&part).cloned().unwrap_or_default()
    }

    /// Ajoute une touche à soi, et rend son identifiant.
    pub(crate) fn add_key(&mut self, name: String) -> Result<String, &'static str> {
        if self.keys.iter().any(|key| key.name == name) {
            return Err("une autre touche porte déjà ce nom");
        }
        if self.keys.len() >= MAX_KEYS {
            return Err("il y a déjà trop de touches : effaces-en une");
        }
        let free = (1..).map(|number| format!("own-{number}")).find(|id| self.key(id).is_none());
        let id = free.unwrap_or_default();
        let (part, role) = (Part::Main, self.kind.added());
        self.keys.push(Key { id: id.clone(), name, part, role, signals: Vec::new(), second: false });
        Ok(id)
    }

    /// Oublie ce qu'une touche a appris, et la touche elle-même si la personne l'a ajoutée.
    pub(crate) fn forget(&mut self, id: &str) {
        let usual = self.kind.slots().iter().any(|slot| slot.id == id);
        if usual {
            self.key_mut(id).into_iter().for_each(|key| key.signals.clear());
        } else {
            self.keys.retain(|key| key.id != id);
        }
        for guess in self.guesses.values_mut() {
            guess.level.take_if(|level| level == id);
        }
    }

    /// Les appareils de la maison que celui-ci donne.
    pub(crate) fn parts(&self) -> impl Iterator<Item = Part> {
        let light = self.learned().any(|key| key.part == Part::Light);
        [Some(Part::Main), light.then_some(Part::Light)].into_iter().flatten()
    }

    /// Il s'allume et s'éteint avec ce qui est appris.
    pub(crate) fn has_power(&self, part: Part) -> bool {
        let has = |role| self.find(part, role).is_some();
        has(Role::Toggle) || (has(Role::Off) && (has(Role::On) || has(Role::Level)))
    }

    /// La touche qui mène à cet état. `Ok(None)` s'il y est déjà, et qu'une touche
    /// l'en sortirait.
    pub(crate) fn power(&self, part: Part, on: bool) -> Result<Option<&Key>, &'static str> {
        if let Some(key) = self.find(part, if on { Role::On } else { Role::Off }) {
            return Ok(Some(key));
        }
        let guess = self.guess(part);
        if let Some(key) = self.find(part, Role::Toggle) {
            return Ok((guess.on != on).then_some(key));
        }
        let last = guess.level.and_then(|level| self.key(&level)).filter(|key| !key.signals.is_empty());
        let level = last.or_else(|| self.find(part, Role::Level)).filter(|_| on);
        level.map(Some).ok_or("aucune touche apprise ne fait cela")
    }

    /// Le signal à envoyer pour cette touche. L'état supposé suit.
    pub(crate) fn press(&mut self, id: &str) -> Option<Signal> {
        let key = self.key_mut(id)?;
        let signal = key.signals.get(usize::from(key.second)).or(key.signals.first())?.clone();
        key.second = key.signals.len() > 1 && !key.second;
        self.suppose(id);
        Some(signal)
    }

    /// Cette touche a été envoyée, par Genkano ou par la vraie télécommande.
    fn suppose(&mut self, id: &str) {
        let Some(key) = self.key(id) else { return };
        let (part, role) = (key.part, key.role);
        let guess = self.guesses.entry(part).or_default();
        match role {
            Role::On => guess.on = true,
            Role::Off => guess.on = false,
            Role::Toggle => guess.on = !guess.on,
            Role::Level => *guess = Guess { on: true, level: Some(id.to_owned()) },
            Role::Press => {}
        }
    }

    /// La vraie télécommande a envoyé une des touches apprises.
    pub(crate) fn overheard(&mut self, signal: &Signal) -> Option<String> {
        let id = self.learned().find(|key| key.signals.iter().any(|known| known.is(signal)))?.id.clone();
        self.suppose(&id);
        Some(id)
    }

    /// Les touches d'un même appareil viennent presque toujours de la même télécommande.
    pub(crate) fn band(&self) -> Band {
        let known = self.learned().flat_map(|key| &key.signals).next();
        known.map_or(Band::Any, |signal| if signal.is_radio() { Band::Radio(signal.hz()) } else { Band::Infrared })
    }
}

/// L'identifiant d'un appareil dans la maison.
pub(crate) fn device(number: u32, part: Part) -> Option<DeviceId> {
    let suffix = if part == Part::Light { "-light" } else { "" };
    DeviceId::new(format!("{number}{suffix}")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulated::nec;

    fn learned(kind: Kind, keys: &[&str]) -> Appliance {
        let mut one = Appliance::new("Salon".into(), kind, "a".into());
        for (at, key) in keys.iter().enumerate() {
            one.key_mut(key).unwrap().signals = vec![Signal::infrared(&nec(at as u32 + 1, 0)).unwrap()];
        }
        one
    }

    fn power(one: &mut Appliance, part: Part, on: bool) -> Option<String> {
        let id = one.power(part, on).unwrap().map(|key| key.id.clone());
        if let Some(id) = &id {
            one.press(id).unwrap();
        }
        id
    }

    #[test]
    fn one_key_for_both_is_only_sent_when_needed() {
        let mut one = learned(Kind::Fireplace, &["toggle"]);
        assert!(one.has_power(Part::Main));
        assert_eq!(power(&mut one, Part::Main, false), None);
        assert_eq!(power(&mut one, Part::Main, true).unwrap(), "toggle");
        assert_eq!(power(&mut one, Part::Main, true), None);
        assert_eq!(power(&mut one, Part::Main, false).unwrap(), "toggle");
    }

    #[test]
    fn a_fan_starts_at_its_last_speed() {
        let mut fan = learned(Kind::Fan, &["speed-1", "speed-3"]);
        assert!(!fan.has_power(Part::Main) && fan.power(Part::Main, false).is_err());
        fan = learned(Kind::Fan, &["speed-1", "speed-3", "off", "light"]);
        assert_eq!(power(&mut fan, Part::Main, true).unwrap(), "speed-1");
        fan.press("speed-3").unwrap();
        assert_eq!(power(&mut fan, Part::Main, false).unwrap(), "off");
        assert_eq!(power(&mut fan, Part::Main, true).unwrap(), "speed-3");
        // La lumière est à part.
        assert!(!fan.guess(Part::Light).on && fan.parts().count() == 2);
        fan.forget("speed-3");
        assert_eq!(power(&mut fan, Part::Main, true).unwrap(), "speed-1");
    }

    #[test]
    fn the_real_remote_is_followed() {
        let mut fan = learned(Kind::Fan, &["off", "light"]);
        assert_eq!(fan.overheard(&Signal::infrared(&nec(2, 9)).unwrap()).unwrap(), "light");
        assert!(fan.guess(Part::Light).on);
        assert_eq!(fan.overheard(&Signal::infrared(&nec(77, 9)).unwrap()), None);
    }

    #[test]
    fn two_codes_take_turns() {
        let mut fan = learned(Kind::Fan, &["light"]);
        let other = Signal::infrared(&nec(50, 0)).unwrap();
        fan.key_mut("light").unwrap().signals.push(other.clone());
        let sent: Vec<_> = (0..3).map(|_| fan.press("light").unwrap() == other).collect();
        assert_eq!(sent, [false, true, false]);
    }

    #[test]
    fn a_preset_is_added_to_an_air_conditioner() {
        let mut one = learned(Kind::AirConditioner, &["off"]);
        let id = one.add_key(named(" Froid 22 ").unwrap()).unwrap();
        assert!(one.add_key("Froid 22".into()).is_err());
        one.key_mut(&id).unwrap().signals = vec![Signal::infrared(&nec(9, 0)).unwrap()];
        assert!(one.has_power(Part::Main));
        assert_eq!(power(&mut one, Part::Main, true).unwrap(), id);
        one.forget(&id);
        assert!(one.key(&id).is_none() && one.guess(Part::Main).level.is_none());
        assert!(named("  ").is_none() && named(&"a".repeat(41)).is_none());
    }
}
