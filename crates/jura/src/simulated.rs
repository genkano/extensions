//! Une machine imaginaire, qui répond comme le décrivent Jutta-Proto et `jura-connect`.

use crate::machine::{BEAT, COUNT_ORDER, COUNTS, PROGRESS, START, STATUS, characteristic};
use crate::seal::{opened, scrambled, sealed};

/// Ce que la machine montre d'une boisson, à chaque lecture. Elle chauffe entre le lait et
/// le café, et dit plusieurs fois de savourer.
const STEPS: [u8; 13] = [0x21, 0x32, 0x34, 0x21, 0x21, 0x21, 0x21, 0x39, 0x3c, 0x3c, 0x3e, 0x3e, 0x3e];

/// Une Z8.
#[derive(Debug, Clone)]
pub struct Z8 {
    key: u8,
    article: u16,
    /// Les bits d'état, sans la clé.
    pub status: [u8; 8],
    /// Les boissons faites, par code.
    pub made: [u32; 64],
    /// Les demandes reçues, lisibles.
    pub orders: Vec<Vec<u8>>,
    /// Les demandes ignorées, reçues pendant une autre boisson.
    pub ignored: usize,
    /// Ne dit jamais où en est une boisson.
    pub secretive: bool,
    brewing: Option<(u8, usize)>,
    counting: u8,
    gathering: u8,
}

impl Default for Z8 {
    fn default() -> Self {
        Self::new(15_192)
    }
}

impl Z8 {
    /// Une machine de ce numéro d'article.
    pub fn new(article: u16) -> Self {
        let mut made = [0; 64];
        made[3] = 152;
        made[1] = 20;
        Self {
            key: 0x2a,
            article,
            status: [0; 8],
            made,
            orders: Vec::new(),
            ignored: 0,
            secretive: false,
            brewing: None,
            counting: 0,
            gathering: 0,
        }
    }

    /// Ce qu'elle annonce sous le nom de son fabricant.
    pub fn announced(&self) -> Vec<u8> {
        let [low, high] = self.article.to_le_bytes();
        vec![self.key, 1, 1, 0, low, high, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    }

    /// Ce qu'elle répond à une lecture, ou rien si la valeur n'existe pas.
    pub fn read(&mut self, wanted: &str) -> Option<Vec<u8>> {
        let is = |short: u16| wanted == characteristic(short);
        let with_key = |content: &[u8]| sealed([&[0], content].concat(), self.key);
        if is(STATUS) {
            return Some(with_key(&self.status));
        }
        if is(PROGRESS) {
            let Some((code, at)) = self.brewing.filter(|_| !self.secretive) else { return Some(with_key(&[0, 0])) };
            self.brewing = (at + 1 < STEPS.len()).then_some((code, at + 1));
            return Some(with_key(&[STEPS[at], code]));
        }
        if is(COUNT_ORDER) {
            self.gathering = self.gathering.saturating_sub(1);
            return Some(with_key(&[u8::from(self.gathering == 0)]));
        }
        is(COUNTS).then(|| scrambled(&self.counts(), self.key))
    }

    fn counts(&self) -> Vec<u8> {
        let total: u32 = self.made.iter().sum();
        match self.counting {
            0x01 => {
                let all = std::iter::once(&total).chain(&self.made[1..]);
                all.flat_map(|count| count.to_be_bytes()[1..].to_vec()).collect()
            }
            0x10 => vec![0, 0, 4],
            0x04 => vec![0, 12, 0, 9, 0, 3, 1, 4, 2, 1, 0, 40],
            0x08 => vec![62, 38, 80],
            _ => vec![0x0e],
        }
    }

    /// Écrit une valeur. Rend faux si la machine coupe la liaison.
    pub fn write(&mut self, wanted: &str, data: &[u8]) -> bool {
        let is = |short: u16| wanted == characteristic(short);
        let Some(clear) = opened(data, self.key) else { return false };
        if is(START) && self.brewing.is_some() && !self.secretive {
            self.ignored += 1;
        } else if is(START) {
            let code = clear[0];
            self.orders.push(clear);
            self.made[usize::from(code)] += 1;
            self.brewing = Some((code, 0));
        } else if is(COUNT_ORDER) {
            self.counting = clear[1];
            self.gathering = 2;
        } else {
            return is(BEAT) && clear == [0x7f, 0x80];
        }
        true
    }
}
