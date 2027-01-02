//! Ce que la personne voit : les réglages d'un émetteur, et ceux d'un appareil.

use genkano_link::{Choice, Reading, Shape};

use crate::appliance::{Appliance, Key, Kind, MAX_NAME, Part, Role};
use crate::board::Ports;
use crate::learning::Band;

const LEARN: &str = "Apprendre";
const KEYS: &str = "Touches apprises";
const DEVICE: &str = "Appareil";

/// Les fréquences à choisir, avec leur nom.
const BANDS: [(&str, &str, Band); 9] = [
    ("any", "Trouver tout seul", Band::Any),
    ("infrared", "Infrarouge", Band::Infrared),
    ("433920000", "Radio, 433,92 MHz", Band::Radio(433_920_000)),
    ("315000000", "Radio, 315 MHz", Band::Radio(315_000_000)),
    ("303875000", "Radio, 303,875 MHz", Band::Radio(303_875_000)),
    ("304250000", "Radio, 304,25 MHz", Band::Radio(304_250_000)),
    ("350000000", "Radio, 350 MHz", Band::Radio(350_000_000)),
    ("390000000", "Radio, 390 MHz", Band::Radio(390_000_000)),
    ("418000000", "Radio, 418 MHz", Band::Radio(418_000_000)),
];

/// Un réglage à montrer, et sa valeur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dial {
    /// Son identifiant dans l'appareil.
    pub id: String,
    /// Son nom.
    pub name: String,
    /// Son onglet.
    pub group: Option<&'static str>,
    /// Ce qu'on peut en faire.
    pub shape: Shape,
    /// Ce qui va se passer, à accepter avant.
    pub confirm: Option<&'static str>,
    /// Sa valeur, si elle est connue.
    pub value: Option<Reading>,
}

fn dial(group: Option<&'static str>, id: &str, name: &str, shape: Shape) -> Dial {
    Dial { id: id.to_owned(), name: name.to_owned(), group, shape, confirm: None, value: None }
}

fn valued(group: Option<&'static str>, id: &str, name: &str, shape: Shape, value: &str) -> Dial {
    Dial { value: Some(Reading::Text(value.to_owned())), ..dial(group, id, name, shape) }
}

fn choice(value: &str, label: &str) -> Choice {
    Choice { value: value.to_owned(), label: label.to_owned(), confirm: None }
}

fn entry() -> Shape {
    Shape::Entry { longest: MAX_NAME as u16 }
}

pub(crate) fn band(id: &str) -> Option<Band> {
    BANDS.iter().find(|(known, ..)| *known == id).map(|(.., band)| *band)
}

pub(crate) fn kind(id: &str) -> Option<Kind> {
    Kind::ALL.into_iter().find(|kind| kind.id() == id)
}

/// L'appareil que la personne décrit, avant de l'ajouter.
#[derive(Debug, Clone)]
pub(crate) struct Draft {
    pub(crate) kind: Kind,
    pub(crate) name: String,
}

impl Default for Draft {
    fn default() -> Self {
        Self { kind: Kind::AirConditioner, name: String::new() }
    }
}

/// Les réglages d'un émetteur.
pub(crate) fn transmitter(ports: Option<&Ports>, draft: &Draft) -> Vec<Dial> {
    let can = match ports {
        None => "Hors de portée",
        Some(Ports { infrared_out: Some(_), radio_out: Some(_), .. }) => "Émet en infrarouge et en radio",
        Some(Ports { infrared_out: Some(_), .. }) => "Émet en infrarouge",
        Some(_) => "Émet en radio",
    };
    let kinds = Shape::Choice { options: Kind::ALL.iter().map(|kind| choice(kind.id(), kind.name())).collect() };
    vec![
        valued(None, "state", "État", Shape::Text, can),
        valued(None, "kind", "Appareil à ajouter", kinds, draft.kind.id()),
        valued(None, "name", "Son nom", entry(), &draft.name),
        dial(None, "add", "Ajouter cet appareil", Shape::Button),
    ]
}

/// Où en est la personne dans l'apprentissage d'un appareil.
#[derive(Debug, Clone)]
pub(crate) struct Desk {
    pub(crate) key: String,
    pub(crate) band: Band,
    pub(crate) notice: String,
}

impl Desk {
    pub(crate) fn new(appliance: &Appliance) -> Self {
        Self {
            key: appliance.keys.first().map(|key| key.id.clone()).unwrap_or_default(),
            band: Band::Any,
            notice: "Choisis une touche, puis commence".into(),
        }
    }
}

/// Les commandes d'une partie de l'appareil : ce qui est appris, hors marche et arrêt.
pub(crate) fn part(appliance: &Appliance, part: Part) -> Vec<Dial> {
    let keys = || appliance.learned().filter(|key| key.part == part);
    let mut all = Vec::new();
    let levels: Vec<_> = keys().filter(|key| key.role == Role::Level).map(|key| choice(&key.id, &key.name)).collect();
    if !levels.is_empty() {
        let name = if appliance.kind == Kind::Fan { "Vitesse" } else { "Réglage" };
        let value = appliance.guess(part).level.map(Reading::Text);
        all.push(Dial { value, ..dial(None, "level", name, Shape::Choice { options: levels }) });
    }
    // Une touche qui allume ne sert seule que si rien n'éteint, ou l'inverse.
    let alone = |role| matches!(role, Role::On | Role::Off | Role::Toggle) && !appliance.has_power(part);
    for key in keys().filter(|key| key.role == Role::Press || alone(key.role)) {
        all.push(dial(None, &format!("press-{}", key.id), &key.name, Shape::Button));
    }
    if appliance.has_power(part) {
        all.push(dial(None, "wrong", "L'état affiché est faux", Shape::Button));
    }
    all
}

/// Les onglets où l'on apprend les touches et règle l'appareil.
pub(crate) fn workshop(appliance: &Appliance, desk: &Desk, learning: bool, boards: &[(&str, &str)]) -> Vec<Dial> {
    let group = Some(LEARN);
    let mut all = Vec::new();
    if appliance.learned().next().is_none() {
        all.push(valued(None, "state", "État", Shape::Text, "Apprends-lui d'abord ses touches"));
    }
    all.push(valued(group, "learning", "En ce moment", Shape::Text, &desk.notice));
    if appliance.kind == Kind::AirConditioner {
        let how = "Ajoute une touche pour chaque réglage, comme « Froid 22 », et presse le bouton qui y mène";
        all.push(valued(group, "how", "Réglages du climatiseur", Shape::Text, how));
    }
    let keys = appliance.keys.iter().map(|key| choice(&key.id, &key.name)).collect();
    all.push(valued(group, "key", "Touche", Shape::Choice { options: keys }, &desk.key));
    let bands = Shape::Choice { options: BANDS.iter().map(|(id, name, _)| choice(id, name)).collect() };
    let chosen = BANDS.iter().find(|(.., band)| *band == desk.band).map_or("any", |(id, ..)| id);
    all.push(valued(group, "band", "Signal", bands, chosen));
    all.push(match learning {
        false => dial(group, "learn", "Apprendre cette touche", Shape::Button),
        true => dial(group, "stop", "Arrêter d'écouter", Shape::Button),
    });
    all.push(valued(group, "own", "Ajouter une touche à toi", entry(), ""));

    for key in appliance.learned() {
        let erase =
            Choice { confirm: Some("Cette touche sera à apprendre de nouveau.".into()), ..choice("erase", "Effacer") };
        let options = vec![choice("try", "Essayer"), erase];
        all.push(valued(
            Some(KEYS),
            &format!("key-{}", key.id),
            &key.name,
            Shape::Actions { options },
            &described(key),
        ));
    }

    let group = Some(DEVICE);
    all.push(valued(group, "name", "Nom", entry(), &appliance.name));
    if boards.iter().any(|(address, _)| *address != appliance.board) {
        let options = boards.iter().take(50).map(|(address, name)| choice(address, name)).collect();
        all.push(valued(group, "board", "Émetteur", Shape::Choice { options }, &appliance.board));
    }
    all.push(Dial {
        confirm: Some("L'appareil et ses touches seront oubliés."),
        ..dial(group, "remove", "Retirer cet appareil", Shape::Button)
    });
    all
}

/// Comment une touche est envoyée.
fn described(key: &Key) -> String {
    match key.signals.first() {
        Some(signal) if signal.is_radio() => {
            let khz = signal.hz() / 1000;
            let megahertz = format!("{},{:03}", khz / 1000, khz % 1000);
            format!("Radio, {} MHz", megahertz.trim_end_matches('0').trim_end_matches(','))
        }
        _ => "Infrarouge".into(),
    }
}
