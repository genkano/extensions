//! Ce que la personne voit : les onglets, leurs réglages et leurs valeurs.

use genkano_link::{Choice, Range, Reading, Shape};

use crate::barista::Barista;
use crate::care::Trend;
use crate::coffee::MAX_NAME;
use crate::menu::{MENU, Setting};
use crate::queue::Phase;

const COFFEES: &str = "Cafés";
const RECIPES: &str = "Mes recettes";
const LINE: &str = "File";
const CARE: &str = "Entretien";
const COUNTS: &str = "Statistiques";
/// Les recettes lancées sans ouvrir la fenêtre.
const PINNED: usize = 4;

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

fn text(group: Option<&'static str>, id: &str, name: &str, value: String) -> Dial {
    Dial { value: Some(Reading::Text(value)), ..dial(group, id, name, Shape::Text) }
}

fn choice(value: &str, label: &str) -> Choice {
    Choice { value: value.to_owned(), label: label.to_owned(), confirm: None }
}

/// Toutes les boissons, à choisir dans une liste.
fn menu() -> Shape {
    Shape::Choice { options: MENU.iter().map(|drink| choice(&drink.code.to_string(), drink.name)).collect() }
}

/// Tout ce qu'une machine montre. `trouble` dit pourquoi elle n'est pas jointe.
pub(crate) fn dials(barista: &Barista, trouble: Option<&str>, now_ms: u64) -> Vec<Dial> {
    let mut all = vec![text(None, "state", "État", state(barista, trouble))];
    all.extend(resume(barista, None));
    let pinned = barista.recipes().iter().take(PINNED);
    all.extend(pinned.map(|recipe| dial(None, &format!("pour-{}", recipe.id), &recipe.name, Shape::Button)));
    coffees(barista, &mut all);
    recipes(barista, &mut all);
    line(barista, &mut all);
    care(barista, now_ms, &mut all);
    counts(barista, &mut all);
    all
}

fn state(barista: &Barista, trouble: Option<&str>) -> String {
    if let Some(trouble) = trouble {
        return trouble.to_owned();
    }
    let phase = barista.queue.phase();
    if *phase != Phase::Idle {
        return progress(barista);
    }
    match &barista.known.status {
        None => "Connexion en cours".into(),
        Some(status) => status.trouble().unwrap_or("Prête").into(),
    }
}

/// Ce que fait la file en ce moment.
fn progress(barista: &Barista) -> String {
    let name = barista.queue.current().map_or("", |waiting| waiting.coffee.drink().name);
    match barista.queue.phase() {
        Phase::Idle if name.is_empty() => "Aucun café en attente".into(),
        Phase::Idle => format!("{name} va commencer"),
        Phase::Cup => format!("Place une tasse pour : {name}"),
        Phase::Blocked { reason, .. } => format!("{name} attend : {reason}"),
        Phase::Starting { .. } => format!("{name} commence"),
        Phase::Brewing { what, .. } => format!("{name} : la machine {what}"),
        Phase::Stopped(reason) => format!("{name} est arrêté : {reason}"),
    }
}

/// Le bouton qui fait continuer la file, quand elle attend la personne.
fn resume(barista: &Barista, group: Option<&'static str>) -> Option<Dial> {
    let id = if group.is_some() { "resume-0" } else { "resume" };
    let name = match barista.queue.phase() {
        Phase::Cup => "La tasse est en place",
        Phase::Stopped(_) => "Relancer ce café",
        _ => return None,
    };
    Some(dial(group, id, name, Shape::Button))
}

fn coffees(barista: &Barista, all: &mut Vec<Dial>) {
    let (coffee, group) = (barista.coffee(), Some(COFFEES));
    let drink = coffee.drink();
    let chosen = Some(Reading::Text(drink.code.to_string()));
    all.push(Dial { value: chosen, ..dial(group, "drink", "Boisson", menu()) });
    for (setting, limits) in drink.settings {
        let value = coffee.get(*setting).unwrap_or(limits.usual);
        all.push(if *setting == Setting::Temperature {
            let options = vec![choice("0", "Basse"), choice("1", "Normale"), choice("2", "Élevée")];
            let value = Some(Reading::Text(value.to_string()));
            Dial { value, ..dial(group, setting.id(), setting.name(), Shape::Choice { options }) }
        } else {
            let range = Range {
                min: limits.min.into(),
                max: limits.max.into(),
                step: limits.step.into(),
                decimals: 0,
                unit: setting.unit().map(str::to_owned),
            };
            let value = Some(Reading::Number(value.into()));
            Dial { value, ..dial(group, setting.id(), setting.name(), Shape::Number(range)) }
        });
    }
    all.push(dial(group, "make", "Préparer ce café", Shape::Button));
    all.push(dial(group, "keep", "Ajouter à la recette en cours", Shape::Button));
    all.push(dial(group, "usual", "Revenir aux réglages d'origine", Shape::Button));
}

fn recipes(barista: &Barista, all: &mut Vec<Dial>) {
    let group = Some(RECIPES);
    for recipe in barista.recipes() {
        let erase = Some("Cette recette sera effacée.".to_owned());
        let options = vec![
            choice("make", "Préparer"),
            choice("edit", "Modifier"),
            Choice { confirm: erase, ..choice("delete", "Effacer") },
        ];
        let id = format!("recipe-{}", recipe.id);
        let value = Some(Reading::Text(recipe.details()));
        all.push(Dial { value, ..dial(group, &id, &recipe.name, Shape::Actions { options }) });
    }
    let draft = &barista.draft;
    let before = draft.id.and_then(|id| barista.recipes().iter().find(|recipe| recipe.id == id));
    let (title, value) = match before {
        Some(recipe) => ("Recette à modifier", recipe.name.clone()),
        None if draft.steps.is_empty() => {
            ("Nouvelle recette", "Écris son nom, puis ajoute ses cafés dans l'ordre".into())
        }
        None => ("Nouvelle recette", "Ses cafés couleront dans cet ordre".into()),
    };
    all.push(text(group, "draft", title, value));
    let name = Some(Reading::Text(draft.name.clone()));
    all.push(Dial { value: name, ..dial(group, "name", "Nom de la recette", Shape::Entry { longest: MAX_NAME }) });
    for (at, step) in (1..).zip(&draft.steps) {
        let mut options = vec![choice("remove", "Retirer")];
        if at > 1 {
            options.insert(0, choice("up", "Monter"));
        }
        let value = Some(Reading::Text(step.details()));
        let name = format!("{at}. {}", step.drink().name);
        all.push(Dial { value, ..dial(group, &format!("step-{at}"), &name, Shape::Actions { options }) });
    }
    all.push(dial(group, "add", "Ajouter un café", menu()));
    let same_cup = Some(Reading::On(draft.same_cup));
    all.push(Dial { value: same_cup, ..dial(group, "same-cup", "Tout dans la même tasse", Shape::Switch) });
    if !draft.steps.is_empty() {
        all.push(dial(group, "save", "Enregistrer la recette", Shape::Button));
        all.push(Dial {
            confirm: Some("Ce qui n'est pas enregistré sera perdu."),
            ..dial(group, "drop", "Abandonner", Shape::Button)
        });
    }
}

fn line(barista: &Barista, all: &mut Vec<Dial>) {
    let group = Some(LINE);
    all.push(text(group, "line", "En ce moment", progress(barista)));
    all.extend(resume(barista, group));
    let pouring = barista.queue.is_pouring();
    for (at, waiting) in barista.queue.waiting().enumerate() {
        let mut name = format!("{}. {}", at + 1, waiting.coffee.drink().name);
        if let Some(recipe) = &waiting.recipe {
            // Un nom de 40 caractères entre à côté de la boisson la plus longue, sauf coupé.
            name.extend([" (", recipe, ")"]);
            name = name.chars().take(60).collect();
        }
        let id = format!("waiting-{}", waiting.id);
        let details = waiting.coffee.details();
        all.push(if at == 0 && pouring {
            text(group, &id, &name, details)
        } else {
            let options = vec![choice("remove", "Retirer")];
            Dial { value: Some(Reading::Text(details)), ..dial(group, &id, &name, Shape::Actions { options }) }
        });
    }
    if barista.queue.waiting().len() > usize::from(pouring) {
        all.push(dial(group, "clear", "Vider la file", Shape::Button));
    }
}

fn care(barista: &Barista, now_ms: u64, all: &mut Vec<Dial>) {
    let group = Some(CARE);
    if let Some(status) = &barista.known.status {
        let before = all.len();
        all.extend(status.upkeep().map(|(bit, name, can_wait)| {
            let when = if can_wait { "Peut encore attendre" } else { "À faire maintenant" };
            text(group, &format!("upkeep-{bit}"), name, when.into())
        }));
        if all.len() == before {
            all.push(text(group, "upkeep", "À faire", "Rien pour l'instant".into()));
        }
    }
    let [cleaning, filter, descaling] = &barista.memory.care;
    for (id, name, trend) in [
        ("filter", "Filtre à eau", filter),
        ("cleaning", "Nettoyage de la machine", cleaning),
        ("descaling", "Détartrage", descaling),
    ] {
        all.extend(trend.as_ref().map(|trend| text(group, id, name, expected(trend, now_ms))));
    }
    if let Some([cleaned, filters, descaled, milk_rinsed, _, milk_cleaned]) = barista.known.upkeeps {
        for (id, name, count) in [
            ("milk-cleaned", "Nettoyages du système de lait", milk_cleaned),
            ("milk-rinsed", "Rinçages du système de lait", milk_rinsed),
            ("filters", "Filtres changés", filters),
            ("cleaned", "Nettoyages de la machine faits", cleaned),
            ("descaled", "Détartrages faits", descaled),
        ] {
            all.push(text(group, id, name, count.to_string()));
        }
    }
    all.push(text(group, "how", "Pour commencer un entretien", "Lance-le sur l'écran de la machine".into()));
}

/// Où en est un entretien, et quand il sera à faire.
fn expected(trend: &Trend, now_ms: u64) -> String {
    let percent = trend.percent();
    match trend.days_left(now_ms) {
        None => format!("Indicateur de la machine : {percent} %, date bientôt estimée"),
        Some(0) => format!("Indicateur de la machine : {percent} %, à faire maintenant"),
        Some(1) => format!("Indicateur de la machine : {percent} %, à faire demain"),
        Some(days) => format!("Indicateur de la machine : {percent} %, à faire dans {days} jours environ"),
    }
}

fn counts(barista: &Barista, all: &mut Vec<Dial>) {
    let group = Some(COUNTS);
    let Some((total, codes)) = &barista.known.total else {
        all.push(text(group, "total", "Boissons préparées", "Pas encore lu".into()));
        return;
    };
    all.push(text(group, "total", "Boissons préparées", total.to_string()));
    all.extend(barista.known.today.map(|today| text(group, "today", "Aujourd'hui", today.to_string())));
    let mut drinks: Vec<_> = MENU
        .iter()
        .filter_map(|drink| Some((drink, *codes.get(usize::from(drink.code)).filter(|count| **count > 0)?)))
        .collect();
    drinks.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    all.extend(
        drinks
            .iter()
            .map(|(drink, count)| text(group, &format!("count-{}", drink.code), drink.name, count.to_string())),
    );
}
