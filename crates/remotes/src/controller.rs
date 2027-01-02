//! Tous les émetteurs et les appareils qu'ils commandent, et ce que l'hôte doit faire.

use std::collections::{BTreeMap, BTreeSet};

use genkano_link::Reading;
use genkano_model::{Capability, Command, Device, DeviceId, State};
use serde::{Deserialize, Serialize};

use crate::appliance::{Appliance, Part, device, named};
use crate::board::{
    ABOUT, ABOUT_ANSWER, HEARD, Heard, INFRARED_LISTED, LIST, LIST_DONE, Message, Ports, RADIO_LISTED, SERVICE, name,
    send,
};
use crate::learning::{Band, Learning, Step};
use crate::signal::Signal;
use crate::view::{Desk, Dial, Draft, band, kind, part, transmitter, workshop};

const MAX_APPLIANCES: usize = 40;
/// L'hôte garde 64 Ko. La plus longue touche doit encore y entrer.
const FULL: usize = 56 * 1024;
/// Un récepteur finit de rendre ce que son propre émetteur vient d'envoyer.
const ECHO_MS: u64 = 1_000;
/// Une touche tenue se répète plus vite que cela.
const HELD_MS: u64 = 500;
const DEFAULT_HZ: u32 = 433_920_000;

const PRESS: &str = "Presse la touche vers l'émetteur. Si c'est une télécommande radio, tiens-la 6 secondes";
const AGAIN: &str = "Entendue. Relâche-la, puis presse encore la même touche";
const CHANGING: &str = "Cette touche change de code à chaque appui : elle ne peut pas être copiée";
const SILENCE: &str = "Rien d'entendu. Rapproche la télécommande, puis recommence";
const LOST: &str = "L'émetteur n'est plus joint";

/// Ce qu'il faut faire après un évènement, dans cet ordre.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// La liste complète des appareils.
    Devices(Vec<Device>),
    /// L'appareil peut être commandé, ou non.
    Available(DeviceId, bool),
    /// L'état supposé, même s'il est déjà connu : il confirme peut-être une commande.
    State(DeviceId, State),
    /// Les réglages de tous les appareils ont changé de forme.
    Panels(Vec<(DeviceId, Vec<Dial>)>),
    /// Des valeurs ont changé.
    Readings(DeviceId, Vec<(String, Option<Reading>)>),
    /// Un message pour un appareil ESPHome.
    Send {
        /// Son adresse.
        board: String,
        /// Le numéro du message.
        kind: u32,
        /// Son contenu.
        payload: Vec<u8>,
    },
    /// La commande est partie.
    Sent(u64, State),
    /// La commande est impossible.
    Failed(u64, String),
    /// Le réglage est fait.
    Done(u64),
    /// Le réglage est impossible.
    Refused(u64, String),
    /// Ce que rend [`Controller::saved`] a changé.
    Save,
}

/// Ce qui survit à un redémarrage.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// Le prochain appareil. Un numéro ne resert jamais : le plan et les automatisations
    /// le gardent.
    next: u32,
    appliances: BTreeMap<u32, Appliance>,
    /// Le nom de chaque émetteur, par adresse.
    boards: BTreeMap<String, String>,
}

#[derive(Debug, Default)]
struct Board {
    online: bool,
    name: String,
    ports: Ports,
    /// Ce qui est déjà décrit, jusqu'à la fin de la liste.
    listing: Ports,
    draft: Draft,
    /// Ce qui est entendu avant ce moment vient de l'émetteur lui-même.
    deaf_until_ms: u64,
    /// La dernière touche entendue de la vraie télécommande.
    overheard: Option<(u32, String, u64)>,
}

/// Ce qui a déjà été dit d'un appareil.
#[derive(Debug, Clone, PartialEq)]
struct Said {
    device: Device,
    online: bool,
    on: Option<bool>,
    dials: Vec<Dial>,
}

/// Suit les émetteurs à partir de leurs messages, sans réseau ni horloge.
#[derive(Debug, Default)]
pub struct Controller {
    memory: Memory,
    boards: BTreeMap<String, Board>,
    desks: BTreeMap<u32, Desk>,
    /// Un seul apprentissage à la fois.
    learning: Option<(u32, Learning)>,
    said: Option<Vec<Said>>,
}

type Done = Result<(), &'static str>;

impl Controller {
    /// Reprend ce que [`saved`](Self::saved) avait gardé. Ce qui est abîmé est oublié.
    pub fn new(saved: &[u8]) -> Self {
        Self { memory: serde_json::from_slice(saved).unwrap_or_default(), ..Self::default() }
    }

    /// Ce qui doit survivre à un redémarrage.
    pub fn saved(&self) -> Vec<u8> {
        // Des clés simples et des valeurs simples s'écrivent toujours.
        serde_json::to_vec(&self.memory).unwrap_or_default()
    }

    /// Quand appeler [`timer`](Self::timer), s'il le faut.
    pub fn wake_ms(&self) -> Option<u64> {
        self.learning.as_ref().map(|(_, learning)| learning.wake_ms())
    }

    /// Reçoit la liste complète des appareils ESPHome.
    pub fn boards(&mut self, addresses: Vec<String>) -> Vec<Output> {
        let wanted: BTreeSet<_> = addresses.into_iter().collect();
        self.boards.retain(|address, _| wanted.contains(address));
        let mut outputs = Vec::new();
        let before = self.memory.boards.len();
        self.memory.boards.retain(|address, _| wanted.contains(address));
        if self.memory.boards.len() < before {
            outputs.push(Output::Save);
        }
        for address in wanted {
            let name = self.memory.boards.get(&address).cloned().unwrap_or_default();
            self.boards.entry(address).or_insert_with(|| Board { name, ..Board::default() });
        }
        self.settle(&mut outputs);
        outputs
    }

    /// Un appareil ESPHome est joint, ou perdu.
    pub fn link(&mut self, address: &str, online: bool) -> Vec<Output> {
        let mut outputs = Vec::new();
        let Some(board) = self.boards.get_mut(address) else { return outputs };
        board.online = false;
        board.listing = Ports::default();
        if online {
            outputs.extend([ABOUT, LIST].map(|kind| to(address, (kind, Vec::new()))));
        } else if let Some((number, _)) = &self.learning
            && self.memory.appliances.get(number).is_some_and(|one| one.board == address)
        {
            self.end_learning(LOST, &mut outputs);
        }
        self.settle(&mut outputs);
        outputs
    }

    /// Reçoit un message d'un appareil ESPHome.
    pub fn message(&mut self, address: &str, kind: u32, payload: &[u8], now_ms: u64) -> Vec<Output> {
        let mut outputs = Vec::new();
        let Some(board) = self.boards.get_mut(address) else { return outputs };
        match kind {
            ABOUT_ANSWER => board.name = name(payload).unwrap_or_else(|| address.to_owned()),
            INFRARED_LISTED | RADIO_LISTED | SERVICE => {
                board.listing.add(kind, payload);
                return outputs;
            }
            LIST_DONE => {
                board.ports = std::mem::take(&mut board.listing);
                board.online = true;
                let known = (!board.ports.is_empty()).then(|| board.name.clone());
                if self.memory.boards.get(address) != known.as_ref() {
                    match known {
                        Some(name) => self.memory.boards.insert(address.to_owned(), name),
                        None => self.memory.boards.remove(address),
                    };
                    outputs.push(Output::Save);
                }
            }
            HEARD => {
                let Some(heard) = board.ports.heard(payload).filter(|_| now_ms >= board.deaf_until_ms) else {
                    return outputs;
                };
                self.hear(address, heard, now_ms, &mut outputs);
            }
            _ => return outputs,
        }
        self.settle(&mut outputs);
        outputs
    }

    fn hear(&mut self, address: &str, heard: Heard, now_ms: u64, outputs: &mut Vec<Output>) {
        let here = |number: &u32| self.memory.appliances.get(number).is_some_and(|one| one.board == address);
        let Some((number, learning)) = self.learning.as_mut().filter(|(number, _)| here(number)) else {
            self.overhear(address, &heard, now_ms, outputs);
            return;
        };
        let number = *number;
        match learning.hear(heard, now_ms) {
            Step::Waiting => {}
            Step::Again => self.note(number, AGAIN),
            Step::Changing => self.end_learning(CHANGING, outputs),
            Step::Learned(signals) => {
                let id = learning.key.clone();
                let key = self.memory.appliances.get_mut(&number).and_then(|one| one.key_mut(&id));
                let notice = key.map_or_else(String::new, |key| {
                    key.signals = signals;
                    format!("Touche apprise : {}", key.name)
                });
                outputs.push(Output::Save);
                self.end_learning(&notice, outputs);
            }
        }
    }

    /// La vraie télécommande sert toujours : l'état supposé la suit, si l'émetteur l'entend.
    fn overhear(&mut self, address: &str, heard: &Heard, now_ms: u64, outputs: &mut Vec<Output>) {
        let Heard::Infrared(edges) = heard else { return };
        let (Some(signal), Some(board)) = (Signal::infrared(edges), self.boards.get_mut(address)) else { return };
        let held = board.overheard.take().filter(|(.., last_ms)| now_ms.saturating_sub(*last_ms) < HELD_MS);
        for (number, one) in self.memory.appliances.iter_mut().filter(|(_, one)| one.board == address) {
            if let Some((_, id, _)) = held.as_ref().filter(|(known, ..)| known == number)
                && one.key(id).is_some_and(|key| key.signals.iter().any(|known| known.is(&signal)))
            {
                board.overheard = Some((*number, id.clone(), now_ms));
                return;
            }
            if let Some(id) = one.overheard(&signal) {
                board.overheard = Some((*number, id, now_ms));
                outputs.push(Output::Save);
                return;
            }
        }
    }

    /// Prépare une commande de la maison ou d'une automatisation.
    pub fn command(&mut self, order: u64, device: &DeviceId, command: Command, now_ms: u64) -> Vec<Output> {
        let mut outputs = Vec::new();
        match self.power(device, command, now_ms, &mut outputs) {
            Ok(state) => {
                outputs.extend([Output::Sent(order, state), Output::State(device.clone(), state)]);
            }
            Err(reason) => outputs.push(Output::Failed(order, reason.to_owned())),
        }
        self.settle(&mut outputs);
        outputs
    }

    fn power(
        &mut self,
        device: &DeviceId,
        command: Command,
        now_ms: u64,
        outputs: &mut Vec<Output>,
    ) -> Result<State, &'static str> {
        let Command::SetPower(on) = command else { return Err("cet appareil ne sait pas le faire") };
        let (number, part) = self.find(device).ok_or("cet appareil n'est plus là")?;
        let one = self.memory.appliances.get(&number).ok_or("cet appareil n'est plus là")?;
        if let Some(key) = one.power(part, on)? {
            let id = key.id.clone();
            self.press(number, &id, now_ms, outputs)?;
        } else if !self.boards.get(&one.board).is_some_and(|board| board.online) {
            return Err(LOST);
        }
        Ok(State::Power(on))
    }

    fn find(&self, wanted: &DeviceId) -> Option<(u32, Part)> {
        let all = self.memory.appliances.iter().flat_map(|(number, one)| one.parts().map(|part| (*number, part)));
        all.into_iter().find(|(number, part)| device(*number, *part).as_ref() == Some(wanted))
    }

    /// Envoie une touche apprise.
    fn press(&mut self, number: u32, id: &str, now_ms: u64, outputs: &mut Vec<Output>) -> Done {
        let one = self.memory.appliances.get_mut(&number).ok_or("cet appareil n'est plus là")?;
        let board = self.boards.get_mut(&one.board).filter(|board| board.online).ok_or(LOST)?;
        let radio = one.key(id).and_then(|key| key.signals.first()).ok_or("cette touche n'est pas apprise")?.is_radio();
        let port = if radio { board.ports.radio_out } else { board.ports.infrared_out };
        let port = port.ok_or("cet émetteur n'envoie pas ce genre de signal")?;
        let signal = one.press(id).ok_or("cette touche n'est pas apprise")?;
        board.deaf_until_ms = now_ms + signal.air_ms() + ECHO_MS;
        outputs.push(to(&one.board, send(port, signal.hz(), signal.repeat(), signal.edges())));
        outputs.push(Output::Save);
        Ok(())
    }

    /// Une personne change un réglage.
    pub fn adjusted(
        &mut self,
        order: u64,
        device: &DeviceId,
        control: &str,
        value: Option<&Reading>,
        now_ms: u64,
    ) -> Vec<Output> {
        let text = if let Some(Reading::Text(text)) = value { text.as_str() } else { "" };
        let mut outputs = Vec::new();
        let address = self.boards.keys().find(|address| transmitter_id(address).as_ref() == Some(device)).cloned();
        let done = if let Some(address) = address {
            self.adjust_board(&address, control, text, &mut outputs)
        } else if let Some((number, part)) = self.find(device) {
            self.adjust(number, part, control, text, now_ms, &mut outputs)
        } else {
            Err("cet appareil n'est plus là")
        };
        outputs.push(match done {
            Ok(()) => Output::Done(order),
            Err(reason) => Output::Refused(order, reason.to_owned()),
        });
        self.settle(&mut outputs);
        outputs
    }

    fn adjust_board(&mut self, address: &str, control: &str, text: &str, outputs: &mut Vec<Output>) -> Done {
        let board = self.boards.get_mut(address).ok_or(LOST)?;
        match control {
            "kind" => board.draft.kind = kind(text).ok_or("ce réglage n'existe pas")?,
            "name" if text.trim().is_empty() => board.draft.name.clear(),
            "name" => board.draft.name = named(text).ok_or("ce nom ne convient pas")?,
            "add" => {
                if self.memory.appliances.len() >= MAX_APPLIANCES {
                    return Err("il y a déjà trop d'appareils");
                }
                let Draft { kind, name } = std::mem::take(&mut board.draft);
                let name = if name.is_empty() { kind.name().to_owned() } else { name };
                self.memory.next += 1;
                self.memory.appliances.insert(self.memory.next, Appliance::new(name, kind, address.to_owned()));
                outputs.push(Output::Save);
            }
            _ => return Err("ce réglage n'existe pas"),
        }
        Ok(())
    }

    fn adjust(
        &mut self,
        number: u32,
        part: Part,
        control: &str,
        text: &str,
        now_ms: u64,
        outputs: &mut Vec<Output>,
    ) -> Done {
        let one = self.memory.appliances.get_mut(&number).ok_or("cet appareil n'est plus là")?;
        if let Some(id) = control.strip_prefix("press-") {
            return self.press(number, id, now_ms, outputs);
        }
        if let Some(id) = control.strip_prefix("key-") {
            if text == "try" {
                return self.press(number, id, now_ms, outputs);
            }
            one.forget(id);
            if one.key(id).is_none() {
                self.desks.remove(&number);
            }
            self.drop_learning(number, outputs);
            outputs.push(Output::Save);
            return Ok(());
        }
        if control == "level" {
            return self.press(number, text, now_ms, outputs);
        }
        let desk = self.desks.entry(number).or_insert_with(|| Desk::new(one));
        match control {
            "wrong" => {
                let guess = one.guesses.entry(part).or_default();
                guess.on = !guess.on;
            }
            "key" => {
                desk.key = one.key(text).ok_or("cette touche n'existe plus")?.id.clone();
                self.drop_learning(number, outputs);
                return Ok(());
            }
            "band" => {
                desk.band = band(text).ok_or("ce réglage n'existe pas")?;
                self.drop_learning(number, outputs);
                return Ok(());
            }
            "own" => {
                desk.key = one.add_key(named(text).ok_or("ce nom ne convient pas")?)?;
                self.drop_learning(number, outputs);
            }
            "learn" => return self.learn(number, now_ms, outputs),
            "stop" => {
                self.drop_learning(number, outputs);
                return Ok(());
            }
            "name" => one.name = named(text).ok_or("ce nom ne convient pas")?,
            "board" => {
                if !self.memory.boards.contains_key(text) {
                    return Err("cet émetteur n'est plus là");
                }
                text.clone_into(&mut one.board);
                self.drop_learning(number, outputs);
            }
            "remove" => {
                self.drop_learning(number, outputs);
                self.memory.appliances.remove(&number);
                self.desks.remove(&number);
            }
            _ => return Err("ce réglage n'existe pas"),
        }
        outputs.push(Output::Save);
        Ok(())
    }

    fn learn(&mut self, number: u32, now_ms: u64, outputs: &mut Vec<Output>) -> Done {
        if self.learning.is_some() {
            return Err("une autre touche est en train d'être apprise");
        }
        if self.saved().len() > FULL {
            return Err("la mémoire est pleine : efface des touches");
        }
        let one = self.memory.appliances.get(&number).ok_or("cet appareil n'est plus là")?;
        let ports = &self.boards.get(&one.board).filter(|board| board.online).ok_or(LOST)?.ports;
        let desk = self.desks.entry(number).or_insert_with(|| Desk::new(one));
        let wanted = if desk.band == Band::Any { one.band() } else { desk.band };
        let wanted = match wanted {
            Band::Infrared if ports.infrared_in.is_none() => return Err("cet émetteur n'entend pas l'infrarouge"),
            Band::Radio(_) if ports.radio_in.is_none() => return Err("cet émetteur n'entend pas la radio"),
            Band::Any if ports.radio_in.is_none() && ports.infrared_in.is_none() => {
                return Err("cet émetteur n'entend pas les télécommandes");
            }
            Band::Any if ports.radio_in.is_none() => Band::Infrared,
            Band::Radio(hz) if ports.listen.is_none() && hz != fixed(ports) => {
                return Err("cet émetteur n'entend pas cette fréquence");
            }
            other => other,
        };
        self.learning = Some((number, Learning::new(desk.key.clone(), wanted, now_ms)));
        PRESS.clone_into(&mut desk.notice);
        self.tune(now_ms, outputs);
        Ok(())
    }

    /// Fait écouter la bonne fréquence, quand c'est le moment.
    fn tune(&mut self, now_ms: u64, outputs: &mut Vec<Output>) {
        let Some((number, learning)) = &mut self.learning else { return };
        let Some(one) = self.memory.appliances.get(number) else { return };
        let Some(board) = self.boards.get(&one.board) else { return };
        let only = board.ports.listen.is_none().then(|| fixed(&board.ports));
        if let Some((hz, seconds)) = learning.tune(only, now_ms) {
            outputs.extend(board.ports.listen(hz, seconds).map(|message| to(&one.board, message)));
        }
    }

    /// Arrête l'apprentissage de cet appareil, s'il y en a un.
    fn drop_learning(&mut self, number: u32, outputs: &mut Vec<Output>) {
        if self.learning.as_ref().is_some_and(|(learning, _)| *learning == number) {
            self.end_learning("Choisis une touche, puis commence", outputs);
        }
    }

    fn end_learning(&mut self, notice: &str, outputs: &mut Vec<Output>) {
        let Some((number, learning)) = self.learning.take() else { return };
        self.note(number, notice);
        let Some(one) = self.memory.appliances.get(&number) else { return };
        if let Some(board) = self.boards.get(&one.board).filter(|board| board.online && learning.is_tuned()) {
            outputs.extend(board.ports.listen(DEFAULT_HZ, 0).map(|message| to(&one.board, message)));
        }
    }

    fn note(&mut self, number: u32, notice: &str) {
        if let Some(desk) = self.desks.get_mut(&number) {
            notice.clone_into(&mut desk.notice);
        }
    }

    /// Du temps a passé.
    pub fn timer(&mut self, now_ms: u64) -> Vec<Output> {
        let mut outputs = Vec::new();
        if self.learning.as_ref().is_some_and(|(_, learning)| learning.is_over(now_ms)) {
            self.end_learning(SILENCE, &mut outputs);
        }
        self.tune(now_ms, &mut outputs);
        self.settle(&mut outputs);
        outputs
    }

    /// Dit ce qui a changé.
    fn settle(&mut self, outputs: &mut Vec<Output>) {
        let now = self.describe();
        let before = self.said.take();
        let old = before.as_deref().unwrap_or_default();
        let same = |one: &Said| old.iter().find(|old| old.device.id == one.device.id);
        let listed = before.is_some() && now.iter().map(|one| &one.device).eq(old.iter().map(|one| &one.device));
        if !listed {
            outputs.push(Output::Devices(now.iter().map(|one| one.device.clone()).collect()));
        }
        for one in &now {
            let known = same(one).filter(|_| listed);
            if known.is_none_or(|known| known.online != one.online) {
                outputs.push(Output::Available(one.device.id.clone(), one.online));
            }
            if let Some(on) = one.on
                && known.is_none_or(|known| known.on != one.on)
            {
                outputs.push(Output::State(one.device.id.clone(), State::Power(on)));
            }
        }
        let shape = |dial: &Dial| Dial { value: None, ..dial.clone() };
        let shaped =
            |one: &Said| same(one).is_some_and(|known| one.dials.iter().map(shape).eq(known.dials.iter().map(shape)));
        if !listed || !now.iter().all(shaped) {
            outputs.push(Output::Panels(now.iter().map(|one| (one.device.id.clone(), one.dials.clone())).collect()));
        } else {
            for one in &now {
                let old = same(one).map_or(&[][..], |known| &known.dials);
                let changed = one.dials.iter().zip(old).filter(|(now, before)| now.value != before.value);
                let changed: Vec<_> = changed.map(|(now, _)| (now.id.clone(), now.value.clone())).collect();
                if !changed.is_empty() {
                    outputs.push(Output::Readings(one.device.id.clone(), changed));
                }
            }
        }
        self.said = Some(now);
    }

    fn describe(&self) -> Vec<Said> {
        let said = |id, name: String, online, on: Option<bool>, dials| Said {
            device: Device {
                id,
                name,
                placement: None,
                capabilities: on.map(|_| Capability::Power).into_iter().collect(),
                thermostat: None,
                actions: BTreeSet::new(),
            },
            online,
            on,
            dials,
        };
        let mut all = Vec::new();
        let boards: Vec<_> =
            self.memory.boards.iter().map(|(address, name)| (address.as_str(), name.as_str())).collect();
        for (address, name) in &boards {
            let (Some(id), Some(board)) = (transmitter_id(address), self.boards.get(*address)) else { continue };
            let dials = transmitter(board.online.then_some(&board.ports), &board.draft);
            all.push(said(id, format!("Émetteur {name}"), board.online, None, dials));
        }
        for (number, one) in &self.memory.appliances {
            let online = self.boards.get(&one.board).is_some_and(|board| board.online);
            let learning = self.learning.as_ref().is_some_and(|(learning, _)| learning == number);
            for piece in one.parts() {
                let Some(id) = device(*number, piece) else { continue };
                let mut dials = part(one, piece);
                let mut name = one.name.clone();
                if piece == Part::Main {
                    let desk = self.desks.get(number).cloned().unwrap_or_else(|| Desk::new(one));
                    dials.extend(workshop(one, &desk, learning, &boards));
                } else {
                    name.push_str(" (lumière)");
                }
                all.push(said(id, name, online, one.has_power(piece).then(|| one.guess(piece).on), dials));
            }
        }
        all
    }
}

fn fixed(ports: &Ports) -> u32 {
    if ports.radio_hz == 0 { DEFAULT_HZ } else { ports.radio_hz }
}

fn transmitter_id(address: &str) -> Option<DeviceId> {
    DeviceId::new(format!("board-{}", address.replace(':', ""))).ok()
}

fn to(board: &str, (kind, payload): Message) -> Output {
    Output::Send { board: board.to_owned(), kind, payload }
}

#[cfg(test)]
mod tests;
