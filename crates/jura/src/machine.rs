//! Ce que dit la machine : ses alertes, le café en cours, ses compteurs.

use crate::menu::Kind;

/// Les identifiants des valeurs Bluetooth, après `5a40` dans leur nom complet.
pub(crate) const STATUS: u16 = 0x1524;
pub(crate) const START: u16 = 0x1525;
pub(crate) const PROGRESS: u16 = 0x1527;
pub(crate) const BEAT: u16 = 0x1529;
pub(crate) const COUNT_ORDER: u16 = 0x1533;
pub(crate) const COUNTS: u16 = 0x1534;

pub(crate) fn characteristic(short: u16) -> String {
    format!("5a40{short:04x}-ab2e-2548-c435-08c300000710")
}

/// Ce qu'une alerte empêche.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Blocks {
    Everything,
    Coffee,
    Milk,
    Nothing,
}

/// Le bit de chaque alerte, ce qu'elle empêche, et ce qu'il faut faire.
const ALERTS: &[(usize, Blocks, &str)] = &[
    (0, Blocks::Everything, "Replace le bac d'égouttage"),
    (1, Blocks::Everything, "Remplis le réservoir d'eau"),
    (2, Blocks::Everything, "Vide le marc"),
    (3, Blocks::Everything, "Vide le bac d'égouttage"),
    (4, Blocks::Everything, "Replace le récipient à marc"),
    (5, Blocks::Everything, "Replace la sortie des boissons"),
    (6, Blocks::Everything, "Replace le capot arrière"),
    (8, Blocks::Everything, "Le circuit d'eau est à remplir sur la machine"),
    (10, Blocks::Coffee, "Ajoute des grains de café"),
    (12, Blocks::Everything, "Chauffe"),
    (14, Blocks::Milk, "Le lait n'est pas prêt"),
    (15, Blocks::Milk, "Le lait n'est pas prêt"),
    (16, Blocks::Milk, "Le lait n'est pas prêt"),
    (17, Blocks::Everything, "Patiente un instant"),
    (27, Blocks::Milk, "Le lait n'est pas prêt"),
    (30, Blocks::Everything, "La machine signale une erreur"),
    (47, Blocks::Everything, "S'éteint"),
    (32, Blocks::Nothing, "Change le filtre à eau"),
    (33, Blocks::Nothing, "Détartre la machine"),
    (34, Blocks::Nothing, "Nettoie la machine"),
    (35, Blocks::Nothing, "Rince le système de lait"),
    (41, Blocks::Nothing, "Nettoie le système de lait"),
    (42, Blocks::Nothing, "Système de lait bientôt à nettoyer"),
    (43, Blocks::Nothing, "Nettoyage bientôt à faire"),
    (44, Blocks::Nothing, "Détartrage bientôt à faire"),
    (45, Blocks::Nothing, "Filtre bientôt à changer"),
];

/// À partir de ce bit, l'entretien est seulement annoncé.
const SOON: usize = 42;

/// Les alertes présentes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Status(Vec<&'static (usize, Blocks, &'static str)>);

impl Status {
    /// Lit l'état, sans la clé.
    pub(crate) fn read(bits: &[u8]) -> Self {
        let is_set = |bit: usize| bits.get(bit / 8).is_some_and(|byte| byte >> (7 - bit % 8) & 1 == 1);
        Self(ALERTS.iter().filter(|(bit, ..)| is_set(*bit)).collect())
    }

    /// Ce qui empêche cette boisson.
    pub(crate) fn blocking(&self, kind: Kind) -> Option<&'static str> {
        let stops = |blocks: Blocks| match blocks {
            Blocks::Everything => true,
            Blocks::Coffee => kind.has_coffee(),
            Blocks::Milk => kind.has_milk(),
            Blocks::Nothing => false,
        };
        self.0.iter().find(|(_, blocks, _)| stops(*blocks)).map(|(.., text)| *text)
    }

    /// Ce que la personne doit régler avant un café.
    pub(crate) fn trouble(&self) -> Option<&'static str> {
        self.0.iter().find(|(_, blocks, _)| *blocks != Blocks::Nothing).map(|(.., text)| *text)
    }

    /// L'entretien à faire : son numéro, son nom, et s'il peut attendre.
    pub(crate) fn upkeep(&self) -> impl Iterator<Item = (usize, &'static str, bool)> {
        let upkeep = self.0.iter().filter(|(_, blocks, _)| *blocks == Blocks::Nothing);
        upkeep.map(|(bit, _, text)| (*bit, *text, *bit >= SOON))
    }
}

/// Où en est la boisson.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Progress {
    Idle,
    Brewing(&'static str),
    /// Chauffe, rince ou patiente : avant, pendant ou après une boisson.
    Busy,
    /// La machine dit de savourer.
    Done,
    /// Une alerte ou un écran : ni une boisson, ni la fin d'une boisson.
    Other,
}

impl Progress {
    pub(crate) fn read(message: &[u8]) -> Self {
        match message.first() {
            Some(0x31 | 0x39) => Self::Brewing("moud le café"),
            Some(0x32) => Self::Brewing("verse le lait"),
            Some(0x33) => Self::Brewing("fait une pause"),
            Some(0x34) => Self::Brewing("fait mousser le lait"),
            Some(0x37 | 0x3c) => Self::Brewing("verse le café"),
            Some(0x40 | 0x41) => Self::Brewing("verse l'eau"),
            Some(0x15 | 0x20..=0x23) => Self::Busy,
            Some(0x24 | 0x3e) => Self::Done,
            Some(0x38 | 0x3d | 0x42..=0x49) => Self::Brewing("prépare la boisson"),
            None | Some(0) => Self::Idle,
            Some(_) => Self::Other,
        }
    }
}

/// Ce qu'on peut demander à compter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Counter {
    Total,
    Today,
    /// Les entretiens faits.
    Done,
    /// Où en est chaque entretien.
    Wear,
}

impl Counter {
    pub(crate) const ALL: [Self; 4] = [Self::Total, Self::Today, Self::Wear, Self::Done];

    /// La demande, avant d'être brouillée.
    pub(crate) fn order(self) -> Vec<u8> {
        let mode = match self {
            Self::Total => 0x01,
            Self::Today => 0x10,
            Self::Done => 0x04,
            Self::Wear => 0x08,
        };
        vec![0, 0, mode, 0xff, 0xff]
    }
}

/// Le nombre de boissons : toutes, puis par code.
pub(crate) fn cups(message: &[u8]) -> Option<(u32, Vec<u32>)> {
    // Au-delà, la case n'est pas un compte.
    const MOST: u32 = 999_999;
    let count = |block: &[u8]| block.iter().fold(0, |sum, byte| sum << 8 | u32::from(*byte));
    let all: Vec<_> =
        message.as_chunks::<3>().0.iter().map(|block| Some(count(block)).filter(|count| *count <= MOST)).collect();
    let total = all.first().copied().flatten()?;
    // Les premiers compteurs d'une machine sont aussi les plus vieux : rien n'est plus grand que le total.
    let codes: Vec<_> = all.into_iter().map(|count| count.filter(|count| *count <= total).unwrap_or(0)).collect();
    Some((total, codes))
}

/// Combien de fois chaque entretien a été fait : nettoyage, filtre, détartrage, rinçage
/// du lait, rinçage du café, nettoyage du lait. `None` si cela n'y ressemble pas.
pub(crate) fn upkeeps(message: &[u8]) -> Option<[u16; 6]> {
    let counts: Vec<_> = message.as_chunks().0.iter().take(6).map(|two| u16::from_be_bytes(*two)).collect();
    let counts: [u16; 6] = counts.try_into().ok()?;
    let likely = counts.iter().all(|count| *count < 30_000) && counts.iter().any(|count| *count > 0);
    likely.then_some(counts)
}

/// Le pourcentage du nettoyage, du filtre et du détartrage. 0xFF : sans objet.
pub(crate) fn wear(message: &[u8]) -> Option<[Option<u8>; 3]> {
    let [cleaning, filter, descaling, ..] = *message else { return None };
    let all = [cleaning, filter, descaling];
    all.iter()
        .all(|percent| *percent <= 100 || *percent == 0xff)
        .then(|| all.map(|percent| (percent <= 100).then_some(percent)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alert_stops_only_what_it_concerns() {
        let beans = Status::read(&[0, 0b0010_0000, 0, 0, 0b1000_0000]);
        assert_eq!(beans.blocking(Kind::Coffee), Some("Ajoute des grains de café"));
        assert_eq!(beans.blocking(Kind::Milk), None);
        assert_eq!(beans.trouble(), Some("Ajoute des grains de café"));
        assert_eq!(beans.upkeep().collect::<Vec<_>>(), [(32, "Change le filtre à eau", false)]);
        assert_eq!(Status::read(&[0b0100_0000]).blocking(Kind::Water), Some("Remplis le réservoir d'eau"));
        assert_eq!(Status::read(&[]), Status::default());
        // Café prêt n'est pas une alerte.
        assert_eq!(Status::read(&[0, 0b0000_0100]), Status::default());
    }

    #[test]
    fn a_pause_is_not_a_rest() {
        assert_eq!(Progress::read(&[0x21, 0x2e]), Progress::Busy);
        assert_eq!(Progress::read(&[0x3e, 0x2e]), Progress::Done);
        assert_eq!(Progress::read(&[0x02]), Progress::Other);
        assert_eq!((Progress::read(&[0, 0]), Progress::read(&[])), (Progress::Idle, Progress::Idle));
    }

    #[test]
    fn counters_that_make_no_sense_are_left_out() {
        // L'exemple publié : 334 boissons, dont 152 cafés.
        let (total, codes) = cups(&[0, 1, 0x4e, 0, 0, 9, 0, 0, 5, 0, 0, 0x98, 0xff, 0xff, 0xff]).unwrap();
        assert_eq!((total, codes[3], codes[4]), (334, 152, 0));
        assert_eq!(cups(&[0xff; 6]), None);
        assert_eq!(wear(&[40, 0xff, 100]), Some([Some(40), None, Some(100)]));
        assert_eq!(wear(&[40, 120, 100]), None);
        assert_eq!(upkeeps(&[0, 3, 0, 2, 0, 1, 1, 0, 2, 0, 0, 9]), Some([3, 2, 1, 256, 512, 9]));
        assert_eq!(upkeeps(&[0xff; 12]), None);
        assert_eq!(upkeeps(&[0; 12]), None);
        assert_eq!(upkeeps(&[0, 1]), None);
    }
}
