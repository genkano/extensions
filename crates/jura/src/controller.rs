//! Toutes les machines ajoutées, et ce que l'hôte doit faire pour elles.

use std::collections::{BTreeMap, BTreeSet};

use genkano_link::Reading;
use genkano_link::local::{Peer, Retry};
use genkano_link::{Health, Network, Node, Progress};
use genkano_model::{Device, DeviceId};

use crate::barista::{Barista, Memory};
use crate::machine::characteristic;
use crate::menu::is_known;
use crate::radio::{Exchange, News, Radio};
use crate::view::{Dial, dials};

const PRODUCT: &str = "Jura";
/// Le fabricant annoncé par un module protégé par un code.
const LOCKED: u16 = 172;
/// L'hôte cherche d'abord un relais qui entend la machine.
const OPEN_MS: u64 = 60_000;
/// Un code retiré dans l'application se voit sans redémarrer.
const REFUSED_MS: u64 = 10 * 60_000;
/// Les estimations avancent même si la machine se tait.
const REFRESH_MS: u64 = 60 * 60_000;

/// Ce qu'il faut faire après un évènement, dans cet ordre.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// La liste complète des machines.
    Devices(Vec<Device>),
    /// L'état de chaque machine, pour l'écran des appareils.
    Network(Network),
    /// La machine est jointe, ou non.
    Available(DeviceId, bool),
    /// Les réglages de toutes les machines ont changé de forme.
    Panels(Vec<(DeviceId, Vec<Dial>)>),
    /// Des valeurs ont changé.
    Readings(DeviceId, Vec<(String, Option<Reading>)>),
    /// Joint une machine.
    Open(String),
    /// La quitte.
    Close(String),
    /// Lit une valeur Bluetooth.
    Read(String, String),
    /// Écrit une valeur Bluetooth.
    Write(String, String, Vec<u8>),
    /// Le geste est fait.
    Done(u64),
    /// Le geste est impossible.
    Failed(u64, String),
    /// Ce que rend [`Controller::saved`] a changé.
    Save,
}

#[derive(Debug)]
enum Link {
    /// Essaie encore plus tard.
    Waiting {
        at_ms: u64,
        trouble: String,
    },
    Opening {
        until_ms: u64,
        trouble: String,
    },
    On(Radio),
}

#[derive(Debug)]
struct Machine {
    device: DeviceId,
    name: String,
    barista: Barista,
    link: Link,
    retry: Retry,
    /// Ce qui a déjà été dit.
    shown: Vec<Dial>,
    online: Option<bool>,
}

impl Machine {
    fn leave(&mut self, trouble: &str, at_ms: u64) {
        self.barista.forget();
        self.link = Link::Waiting { at_ms, trouble: trouble.to_owned() };
    }

    fn trouble(&self) -> Option<&str> {
        match &self.link {
            Link::Waiting { trouble, .. } | Link::Opening { trouble, .. } => Some(trouble),
            Link::On(_) => None,
        }
    }
}

const ABSENT: &str = "Éteinte, ou hors de portée du relais Bluetooth";

/// Suit les machines à partir de ce qu'elles envoient, sans réseau ni horloge.
#[derive(Debug, Default)]
pub struct Controller {
    machines: BTreeMap<String, Machine>,
    /// Ce qui a été gardé, par machine.
    memories: BTreeMap<String, Memory>,
    shown: bool,
    wake_ms: Option<u64>,
}

impl Controller {
    /// Reprend ce que [`saved`](Self::saved) avait gardé. Ce qui est abîmé est oublié.
    pub fn new(saved: &[u8]) -> Self {
        Self { memories: serde_json::from_slice(saved).unwrap_or_default(), ..Self::default() }
    }

    /// Ce qui doit survivre à un redémarrage.
    pub fn saved(&self) -> Vec<u8> {
        let all: BTreeMap<_, _> = self.machines.iter().map(|(peer, machine)| (peer, &machine.barista.memory)).collect();
        // Des clés en texte et des valeurs simples s'écrivent toujours.
        serde_json::to_vec(&all).unwrap_or_default()
    }

    /// Quand appeler [`timer`](Self::timer), s'il le faut.
    pub fn wake_ms(&self) -> Option<u64> {
        self.wake_ms
    }

    /// La liste des machines, au départ puis à chaque changement.
    pub fn peers(&mut self, peers: Vec<Peer>, now_ms: u64) -> Vec<Output> {
        let kept: BTreeSet<_> = peers.iter().map(|peer| peer.id.clone()).collect();
        let before = self.machines.len();
        self.machines.retain(|peer, _| kept.contains(peer));
        let removed = self.machines.len() < before;
        for Peer { id, name } in peers {
            if let Some(machine) = self.machines.get_mut(&id) {
                machine.name = name;
                continue;
            }
            let Ok(device) = DeviceId::new(id.clone()) else { continue };
            let barista = Barista::new(self.memories.remove(&id).unwrap_or_default());
            let link = Link::Waiting { at_ms: now_ms, trouble: "Connexion en cours".into() };
            let machine =
                Machine { device, name, barista, link, retry: Retry::default(), shown: Vec::new(), online: None };
            self.machines.insert(id, machine);
        }
        let devices = self.machines.values().map(|machine| Device {
            id: machine.device.clone(),
            name: machine.name.clone(),
            placement: None,
            capabilities: BTreeSet::new(),
            thermostat: None,
            actions: BTreeSet::new(),
        });
        let mut outputs = vec![Output::Devices(devices.collect())];
        if removed {
            outputs.push(Output::Save);
        }
        self.shown = false;
        self.settle(now_ms, &mut outputs);
        outputs
    }

    /// Une machine est jointe. `announced` contient ce qu'elle dit à tout le
    /// voisinage, par fabricant.
    pub fn opened(&mut self, peer: &str, announced: &[(u16, Vec<u8>)], now_ms: u64) -> Vec<Output> {
        let mut outputs = Vec::new();
        let Some(machine) = self.machines.get_mut(peer) else { return outputs };
        let refusal = match announced {
            [(LOCKED, _), ..] => "Protégée par un code : retire-le dans l'application J.O.E.".into(),
            [(_, data), ..] if data.len() >= 6 => {
                let article = u16::from_le_bytes([data[4], data[5]]);
                if is_known(article) {
                    machine.retry = Retry::default();
                    machine.link = Link::On(Radio::new(data[0], now_ms));
                    self.settle(now_ms, &mut outputs);
                    return outputs;
                }
                format!("Ce modèle n'est pas encore géré : article {article}")
            }
            _ => "Ce n'est pas une machine Jura".into(),
        };
        machine.leave(&refusal, now_ms + REFUSED_MS);
        outputs.push(Output::Close(peer.to_owned()));
        self.settle(now_ms, &mut outputs);
        outputs
    }

    /// Une machine n'a pas pu être jointe, ou la liaison s'est coupée.
    pub fn closed(&mut self, peer: &str, now_ms: u64) -> Vec<Output> {
        let mut outputs = Vec::new();
        if let Some(machine) = self.machines.get_mut(peer) {
            let at_ms = machine.retry.next(now_ms);
            machine.leave(ABSENT, at_ms);
        }
        self.settle(now_ms, &mut outputs);
        outputs
    }

    /// La réponse à `Read` ou `Write`, vide après une écriture. `None` après un échec.
    pub fn answered(&mut self, peer: &str, answer: Option<&[u8]>, now_ms: u64) -> Vec<Output> {
        let mut outputs = Vec::new();
        let Some(machine) = self.machines.get_mut(peer) else { return outputs };
        let Link::On(radio) = &mut machine.link else { return outputs };
        let news = radio.answered(answer, now_ms);
        let lost = news == News::Lost;
        machine.barista.learn(news, now_ms);
        if lost {
            let at_ms = machine.retry.next(now_ms);
            machine.leave(ABSENT, at_ms);
            outputs.push(Output::Close(peer.to_owned()));
        }
        self.settle(now_ms, &mut outputs);
        outputs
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
        let machine = self.machines.values_mut().find(|machine| machine.device == *device);
        let done = machine.ok_or("cette machine n'est plus là").and_then(|one| one.barista.adjust(control, value));
        let mut outputs = vec![match done {
            Ok(()) => Output::Done(order),
            Err(reason) => Output::Failed(order, reason.to_owned()),
        }];
        self.settle(now_ms, &mut outputs);
        outputs
    }

    /// Du temps a passé.
    pub fn timer(&mut self, now_ms: u64) -> Vec<Output> {
        let mut outputs = Vec::new();
        for (peer, machine) in &mut self.machines {
            let silent = match &machine.link {
                Link::On(radio) => radio.is_silent(now_ms),
                Link::Opening { until_ms, .. } => *until_ms <= now_ms,
                Link::Waiting { .. } => false,
            };
            if silent {
                let at_ms = machine.retry.next(now_ms);
                machine.leave(ABSENT, at_ms);
                outputs.push(Output::Close(peer.clone()));
            }
        }
        self.settle(now_ms, &mut outputs);
        outputs
    }

    /// Fait avancer chaque machine, puis dit ce qui a changé.
    fn settle(&mut self, now_ms: u64, outputs: &mut Vec<Output>) {
        let mut save = false;
        let mut reshaped = !self.shown;
        let mut moved = !self.shown;
        let mut wake_ms = now_ms + REFRESH_MS;
        for (peer, machine) in &mut self.machines {
            if let Some(coffee) = machine.barista.advance(now_ms)
                && let Link::On(radio) = &mut machine.link
            {
                radio.order(coffee);
            }
            match &mut machine.link {
                Link::Waiting { at_ms, trouble } if *at_ms <= now_ms => {
                    let trouble = std::mem::take(trouble);
                    machine.link = Link::Opening { until_ms: now_ms + OPEN_MS, trouble };
                    outputs.push(Output::Open(peer.clone()));
                }
                Link::On(radio) => {
                    radio.watch(machine.barista.queue.is_pouring(), now_ms);
                    outputs.extend(radio.next(now_ms).map(|exchange| match exchange {
                        Exchange::Read(short) => Output::Read(peer.clone(), characteristic(short)),
                        Exchange::Write(short, data) => Output::Write(peer.clone(), characteristic(short), data),
                    }));
                }
                _ => {}
            }
            wake_ms = wake_ms.min(match &machine.link {
                Link::Waiting { at_ms, .. } => *at_ms,
                Link::Opening { until_ms, .. } => *until_ms,
                Link::On(radio) => radio.wake_ms(),
            });
            save |= std::mem::take(&mut machine.barista.save);

            let online = matches!(machine.link, Link::On(_));
            if machine.online.replace(online) != Some(online) || !self.shown {
                outputs.push(Output::Available(machine.device.clone(), online));
                moved = true;
            }
            let dials = dials(&machine.barista, machine.trouble(), now_ms);
            let shape = |dial: &Dial| Dial { value: None, ..dial.clone() };
            if !dials.iter().map(shape).eq(machine.shown.iter().map(shape)) {
                reshaped = true;
            } else if self.shown {
                let changed = dials.iter().zip(&machine.shown).filter(|(now, before)| now.value != before.value);
                let changed: Vec<_> = changed.map(|(now, _)| (now.id.clone(), now.value.clone())).collect();
                if !changed.is_empty() {
                    outputs.push(Output::Readings(machine.device.clone(), changed));
                }
            }
            machine.shown = dials;
        }
        if moved {
            outputs.push(Output::Network(self.network()));
        }
        if reshaped {
            let all = self.machines.values().map(|machine| (machine.device.clone(), machine.shown.clone()));
            outputs.push(Output::Panels(all.collect()));
        }
        if save {
            outputs.push(Output::Save);
        }
        self.shown = true;
        self.wake_ms = (!self.machines.is_empty()).then_some(wake_ms);
    }

    fn network(&self) -> Network {
        let nodes = self.machines.iter().map(|(peer, machine)| Node {
            address: peer.clone(),
            name: machine.name.clone(),
            product: Some(PRODUCT.to_owned()),
            progress: Progress::Ready,
            devices: vec![machine.device.clone()],
            health: Health { silent: !matches!(machine.link, Link::On(_)), ..Health::default() },
            calls: Vec::new(),
        });
        Network { availability: true, nodes: nodes.collect(), ..Network::default() }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::simulated::Z8;

    /// La maison : ce que voit une personne, et la machine au bout des ondes.
    struct House {
        controller: Controller,
        z8: Z8,
        now_ms: u64,
        panel: Vec<Dial>,
        online: bool,
        answers: Vec<Result<(), String>>,
        opened: usize,
        saved: Vec<u8>,
        /// La machine ne répond plus à personne.
        deaf: bool,
    }

    impl House {
        fn new(z8: Z8, saved: &[u8]) -> Self {
            let mut house = Self {
                controller: Controller::new(saved),
                z8,
                now_ms: 1_000,
                panel: Vec::new(),
                online: false,
                answers: Vec::new(),
                opened: 0,
                saved: saved.to_vec(),
                deaf: false,
            };
            let outputs = house.controller.peers(vec![Peer { id: "z8".into(), name: "Jura".into() }], 1_000);
            house.follow(outputs);
            house
        }

        fn follow(&mut self, outputs: Vec<Output>) {
            let mut outputs = VecDeque::from(outputs);
            while let Some(output) = outputs.pop_front() {
                let now_ms = self.now_ms;
                let next = match output {
                    Output::Open(peer) => {
                        self.opened += 1;
                        if self.deaf {
                            self.controller.closed(&peer, now_ms)
                        } else {
                            self.controller.opened(&peer, &[(171, self.z8.announced())], now_ms)
                        }
                    }
                    Output::Read(..) | Output::Write(..) if self.deaf => continue,
                    Output::Read(peer, wanted) => {
                        let answer = self.z8.read(&wanted);
                        self.controller.answered(&peer, answer.as_deref(), now_ms)
                    }
                    Output::Write(peer, wanted, data) => {
                        let heard = self.z8.write(&wanted, &data);
                        self.controller.answered(&peer, heard.then_some(&[]), now_ms)
                    }
                    Output::Panels(all) => {
                        self.panel = all.into_iter().next().unwrap().1;
                        continue;
                    }
                    Output::Readings(_, changed) => {
                        for (id, value) in changed {
                            self.panel.iter_mut().find(|dial| dial.id == id).unwrap().value = value;
                        }
                        continue;
                    }
                    Output::Available(_, online) => {
                        self.online = online;
                        continue;
                    }
                    Output::Done(_) => {
                        self.answers.push(Ok(()));
                        continue;
                    }
                    Output::Failed(_, reason) => {
                        self.answers.push(Err(reason));
                        continue;
                    }
                    Output::Save => {
                        self.saved = self.controller.saved();
                        continue;
                    }
                    Output::Close(_) | Output::Devices(_) | Output::Network(_) => continue,
                };
                outputs.extend(next);
            }
        }

        fn run(&mut self, seconds: u64) {
            for _ in 0..seconds {
                self.now_ms += 1_000;
                if self.controller.wake_ms().is_some_and(|at_ms| at_ms <= self.now_ms) {
                    let outputs = self.controller.timer(self.now_ms);
                    self.follow(outputs);
                }
            }
        }

        fn tap(&mut self, control: &str, value: Option<&str>) -> Result<(), String> {
            let value = value.map(|value| Reading::Text(value.into()));
            let device = DeviceId::new("z8").unwrap();
            let outputs = self.controller.adjusted(1, &device, control, value.as_ref(), self.now_ms);
            self.follow(outputs);
            self.answers.pop().unwrap()
        }

        fn read(&self, id: &str) -> String {
            match self.panel.iter().find(|dial| dial.id == id).and_then(|dial| dial.value.clone()) {
                Some(Reading::Text(text)) => text,
                other => format!("{other:?}"),
            }
        }

        fn shows(&self, id: &str) -> bool {
            self.panel.iter().any(|dial| dial.id == id)
        }
    }

    #[test]
    fn a_machine_tells_its_counters_and_upkeep() {
        let mut house = House::new(Z8::default(), &[]);
        assert!(house.online);
        house.run(15);
        assert_eq!(house.read("state"), "Prête");
        assert_eq!(
            (house.read("total"), house.read("count-3"), house.read("today")),
            ("172".into(), "152".into(), "4".into())
        );
        assert_eq!((house.read("filters"), house.read("milk-cleaned")), ("9".into(), "40".into()));
        assert_eq!(house.read("filter"), "Indicateur de la machine : 38 %, date bientôt estimée");
        assert_eq!(house.read("upkeep"), "Rien pour l'instant");
        house.z8.status[4] = 0b0010_1000;
        house.z8.status[0] = 0b0100_0000;
        house.run(6);
        assert_eq!(house.read("state"), "Remplis le réservoir d'eau");
        assert_eq!(house.read("upkeep-34"), "À faire maintenant");
    }

    #[test]
    fn kim_gets_a_flat_white_then_a_ristretto() {
        let mut house = House::new(Z8::default(), &[]);
        house.tap("add", Some("46")).unwrap();
        house.tap("add", Some("1")).unwrap();
        house.tap("name", Some("Kim")).unwrap();
        house.tap("save", None).unwrap();
        assert_eq!(house.read("recipe-1"), "Flat White, puis Ristretto");
        house.run(2);

        house.tap("pour-1", None).unwrap();
        assert!(!house.shows("resume"));
        // Elle chauffe entre le lait et le café : ce n'est pas la fin.
        house.run(8);
        assert!(house.read("state").starts_with("Flat White : la machine"), "{}", house.read("state"));
        assert!(!house.shows("resume"));
        house.run(20);
        assert_eq!(house.z8.orders.len(), 1);
        assert_eq!(house.z8.orders[0][0], 0x2e);
        assert_eq!(house.read("state"), "Place une tasse pour : Ristretto");
        house.run(600);
        assert_eq!(house.z8.orders.len(), 1);
        house.tap("resume", None).unwrap();
        house.run(28);
        assert_eq!((house.z8.orders.len(), house.z8.orders[1][0], house.z8.ignored), (2, 1, 0));
        assert_eq!((house.read("state"), house.read("line")), ("Prête".into(), "Aucun café en attente".into()));

        // La recette est encore là après un redémarrage, pas la file.
        house.tap("make", None).unwrap();
        let again = House::new(Z8::default(), &house.saved);
        assert!(again.shows("pour-1") && again.z8.orders.is_empty());
    }

    #[test]
    fn one_cup_gets_both_coffees_one_after_the_other() {
        let mut house = House::new(Z8::default(), &[]);
        house.tap("add", Some("46")).unwrap();
        house.tap("add", Some("1")).unwrap();
        house.tap("name", Some("Kim")).unwrap();
        let device = DeviceId::new("z8").unwrap();
        let outputs = house.controller.adjusted(1, &device, "same-cup", Some(&Reading::On(true)), house.now_ms);
        house.follow(outputs);
        house.tap("save", None).unwrap();
        house.tap("pour-1", None).unwrap();
        house.run(60);
        assert_eq!((house.z8.orders.len(), house.z8.ignored), (2, 0));
        assert_eq!(house.read("line"), "Aucun café en attente");
    }

    #[test]
    fn a_secretive_machine_still_ends_its_coffee() {
        let mut house = House::new(Z8::default(), &[]);
        house.z8.secretive = true;
        house.run(20);
        house.tap("make", None).unwrap();
        house.tap("make", None).unwrap();
        house.run(60);
        assert_eq!((house.z8.orders.len(), house.shows("resume")), (1, false));
        house.run(40);
        assert_eq!((house.z8.orders.len(), house.shows("resume")), (1, true));
    }

    #[test]
    fn a_cut_line_never_pours_twice() {
        let mut house = House::new(Z8::default(), &[]);
        house.z8.secretive = true;
        house.tap("make", None).unwrap();
        house.run(2);
        assert_eq!(house.z8.orders.len(), 1);
        house.deaf = true;
        house.run(60);
        assert!(!house.online);
        assert_eq!(house.read("state"), ABSENT);
        house.deaf = false;
        house.run(120);
        assert!(house.online);
        assert_eq!(house.z8.orders.len(), 1);
        assert!(house.read("state").starts_with("Ristretto est arrêté"), "{}", house.read("state"));
        house.tap("clear", None).unwrap();
        assert_eq!(house.read("state"), "Prête");
    }

    #[test]
    fn another_machine_is_refused_with_its_number() {
        let mut house = House::new(Z8::new(15_999), &[]);
        assert_eq!(house.read("state"), "Ce modèle n'est pas encore géré : article 15999");
        house.run(300);
        assert_eq!((house.opened, house.online), (1, false));

        let locked = [(LOCKED, Z8::default().announced())];
        let outputs = house.controller.opened("z8", &locked, house.now_ms);
        house.follow(outputs);
        assert!(house.read("state").starts_with("Protégée par un code"));
    }

    #[test]
    fn the_fullest_panel_is_accepted() {
        let mut house = House::new(Z8::default(), &[]);
        house.z8.made = [1; 64];
        house.run(20);
        house.tap("drink", Some("7")).unwrap();
        for recipe in 0..24 {
            for _ in 0..8 {
                house.tap("add", Some("6")).unwrap();
            }
            house.tap("name", Some(&format!("{recipe:0>40}"))).unwrap();
            house.tap("save", None).unwrap();
        }
        for _ in 0..8 {
            house.tap("add", Some("5")).unwrap();
        }
        assert!(house.tap("add", Some("5")).is_err());
        for _ in 0..2 {
            house.tap("recipe-1", Some("make")).unwrap();
        }
        assert!(house.tap("make", None).is_err());
        house.run(8);
        house.z8.status = [0xff; 8];
        house.run(6);
        assert!(house.panel.len() <= 120, "{}", house.panel.len());
        let ids: BTreeSet<_> = house.panel.iter().map(|dial| &dial.id).collect();
        assert_eq!(ids.len(), house.panel.len());
        for Dial { id, name, group, shape, confirm, value } in house.panel.clone() {
            let control = genkano_link::Control::new(id.clone(), name, shape, confirm.map(str::to_owned));
            let mut control = control.unwrap().grouped(group.map(str::to_owned)).unwrap();
            assert!(value.is_none() || control.report(value), "{id}");
        }
    }
}
