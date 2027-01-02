use super::*;
use crate::simulated::{Asked, INFRARED_IN, INFRARED_OUT, RADIO_IN, RADIO_OUT, asked, heard, held, listed, nec};

const BOARD: &str = "7c:9e:bd:00:11:22";
const STATION: &str = "board-7c9ebd001122";

/// Un émetteur simulé, et ce que la maison sait.
struct House {
    controller: Controller,
    now_ms: u64,
    sent: Vec<Asked>,
    answers: Vec<Result<(), String>>,
    saved: Vec<u8>,
    panels: BTreeMap<String, Vec<Dial>>,
    devices: BTreeMap<String, Device>,
    on: BTreeMap<String, bool>,
    online: BTreeMap<String, bool>,
}

impl House {
    fn new(saved: &[u8]) -> Self {
        let mut house = Self {
            controller: Controller::new(saved),
            now_ms: 1_000_000,
            sent: Vec::new(),
            answers: Vec::new(),
            saved: saved.to_vec(),
            panels: BTreeMap::new(),
            devices: BTreeMap::new(),
            on: BTreeMap::new(),
            online: BTreeMap::new(),
        };
        let outputs = house.controller.boards(vec![BOARD.into(), "aa:aa:aa:aa:aa:aa".into()]);
        house.follow(outputs);
        house
    }

    fn joined(saved: &[u8]) -> Self {
        let mut house = Self::new(saved);
        house.join(&listed());
        house
    }

    fn join(&mut self, entities: &[(u32, Vec<u8>)]) {
        let outputs = self.controller.link(BOARD, true);
        self.follow(outputs);
        let about = genkano_link::wire::Writer::default().text(2, "salon").text(13, "Salon").done();
        self.hear((ABOUT_ANSWER, about));
        entities.iter().cloned().for_each(|message| self.hear(message));
        self.hear((LIST_DONE, Vec::new()));
    }

    fn hear(&mut self, (kind, payload): (u32, Vec<u8>)) {
        let outputs = self.controller.message(BOARD, kind, &payload, self.now_ms);
        self.follow(outputs);
    }

    fn follow(&mut self, outputs: Vec<Output>) {
        for output in outputs {
            match output {
                Output::Devices(all) => {
                    self.devices = all.into_iter().map(|one| (one.id.to_string(), one)).collect();
                }
                Output::Available(id, online) => {
                    self.online.insert(id.to_string(), online);
                }
                Output::State(id, State::Power(on)) => {
                    assert!(self.devices[id.as_str()].capabilities.contains(&Capability::Power));
                    self.on.insert(id.to_string(), on);
                }
                Output::State(..) => panic!(),
                Output::Panels(all) => self.panels = all.into_iter().map(|(id, all)| (id.to_string(), all)).collect(),
                Output::Readings(id, all) => {
                    for (control, value) in all {
                        let panel = self.panels.get_mut(id.as_str()).unwrap();
                        panel.iter_mut().find(|dial| dial.id == control).unwrap().value = value;
                    }
                }
                Output::Send { board, kind, payload } => {
                    assert_eq!(board, BOARD);
                    self.sent.extend(asked(kind, &payload));
                }
                Output::Sent(..) | Output::Done(_) => self.answers.push(Ok(())),
                Output::Failed(_, reason) | Output::Refused(_, reason) => self.answers.push(Err(reason)),
                Output::Save => self.saved = self.controller.saved(),
            }
        }
        // Ce que l'hôte refuserait.
        for (id, panel) in &self.panels {
            assert!(self.devices.contains_key(id) && panel.len() <= 120, "{id}");
            let ids: BTreeSet<_> = panel.iter().map(|dial| &dial.id).collect();
            assert_eq!(ids.len(), panel.len());
            for Dial { id, name, group, shape, confirm, value } in panel.clone() {
                let control = genkano_link::Control::new(id.clone(), name, shape, confirm.map(str::to_owned));
                let mut control = control.unwrap().grouped(group.map(str::to_owned)).unwrap();
                assert!(value.is_none() || control.report(value), "{id}");
            }
        }
    }

    fn wait(&mut self, ms: u64) {
        let end_ms = self.now_ms + ms;
        while self.now_ms < end_ms {
            self.now_ms += 500;
            if self.controller.wake_ms().is_some_and(|at_ms| at_ms <= self.now_ms) {
                let outputs = self.controller.timer(self.now_ms);
                self.follow(outputs);
            }
        }
    }

    fn set(&mut self, device: &str, control: &str, value: Option<&str>) -> Result<(), String> {
        let value = value.map(|value| Reading::Text(value.into()));
        let device = DeviceId::new(device).unwrap();
        let outputs = self.controller.adjusted(1, &device, control, value.as_ref(), self.now_ms);
        self.follow(outputs);
        self.answers.pop().unwrap()
    }

    fn power(&mut self, device: &str, on: bool) -> Result<(), String> {
        let device = DeviceId::new(device).unwrap();
        let outputs = self.controller.command(1, &device, Command::SetPower(on), self.now_ms);
        self.follow(outputs);
        self.answers.pop().unwrap()
    }

    fn add(&mut self, kind: &str) {
        self.set(STATION, "kind", Some(kind)).unwrap();
        self.set(STATION, "add", None).unwrap();
    }

    /// Apprend une touche infrarouge.
    fn teach(&mut self, device: &str, key: &str, code: u32) {
        self.set(device, "key", Some(key)).unwrap();
        self.set(device, "learn", None).unwrap();
        self.hear(heard(INFRARED_IN, &nec(code, code)));
        assert!(self.read(device, "learning").starts_with("Touche apprise"));
        self.sent.clear();
    }

    fn read(&self, device: &str, id: &str) -> String {
        match self.panels[device].iter().find(|dial| dial.id == id).and_then(|dial| dial.value.clone()) {
            Some(Reading::Text(text)) => text,
            other => format!("{other:?}"),
        }
    }

    fn shows(&self, device: &str, id: &str) -> bool {
        self.panels[device].iter().any(|dial| dial.id == id)
    }

    /// Le seul signal parti depuis la dernière fois.
    fn emitted(&mut self) -> (u32, u32, Vec<i32>) {
        let [Asked::Send { key, hz, edges, .. }] = self.sent.as_slice() else { panic!("{:?}", self.sent) };
        let emitted = (*key, *hz, edges.clone());
        self.sent.clear();
        emitted
    }
}

fn is_like(one: &[i32], other: &[i32]) -> bool {
    one.iter().zip(other).all(|(one, other)| one.signum() == other.signum() && one.abs_diff(*other) < 110)
}

#[test]
fn only_transmitters_are_shown() {
    let mut house = House::new(&[]);
    assert!(house.devices.is_empty());
    house.join(&[]);
    assert!(house.devices.is_empty());
    house.join(&listed());
    assert_eq!(house.devices[STATION].name, "Émetteur Salon");
    assert_eq!(house.read(STATION, "state"), "Émet en infrarouge et en radio");
    // Il reste connu après un redémarrage, même éteint.
    let again = House::new(&house.saved);
    assert_eq!((again.online[STATION], again.read(STATION, "state")), (false, "Hors de portée".into()));
}

#[test]
fn an_air_conditioner_keeps_whole_settings() {
    let mut house = House::joined(&[]);
    house.set(STATION, "name", Some("Clim")).unwrap();
    house.add("air-conditioner");
    assert_eq!(house.devices["1"].name, "Clim");
    assert!(house.devices["1"].capabilities.is_empty() && house.power("1", true).is_err());

    house.teach("1", "off", 1);
    house.set("1", "own", Some("Froid 22")).unwrap();
    house.teach("1", "own-1", 2);
    house.set("1", "own", Some("Froid 20")).unwrap();
    house.teach("1", "own-2", 3);
    assert!(!house.on["1"]);

    house.set("1", "level", Some("own-2")).unwrap();
    let (key, hz, edges) = house.emitted();
    assert_eq!((key, hz), (INFRARED_OUT, 38_000));
    assert!(is_like(&edges, &nec(3, 0)));
    assert!(house.on["1"]);
    house.power("1", false).unwrap();
    assert!(is_like(&house.emitted().2, &nec(1, 0)) && !house.on["1"]);
    house.power("1", true).unwrap();
    assert!(is_like(&house.emitted().2, &nec(3, 0)));

    // Tout revient après un redémarrage.
    let mut again = House::joined(&house.saved);
    assert!(again.on["1"]);
    assert_eq!(again.read("1", "level"), "own-2");
    again.power("1", false).unwrap();
}

#[test]
fn a_fan_and_its_light_are_found_by_radio() {
    let mut house = House::joined(&[]);
    house.add("fan");
    house.set("1", "key", Some("light")).unwrap();
    house.set("1", "learn", None).unwrap();
    assert!(house.set("1", "learn", None).is_err());
    house.wait(1_000);
    let tuned = std::mem::take(&mut house.sent);
    assert_eq!(tuned, [Asked::Listen(433_920_000, 4), Asked::Listen(303_875_000, 4)]);
    house.now_ms += 200;
    house.hear(heard(RADIO_IN, &held(0xa5c, 5, 1)));
    assert_eq!(house.read("1", "learning"), AGAIN);
    house.now_ms += 1_000;
    house.hear(heard(RADIO_IN, &held(0xa5c, 5, 2)));
    assert_eq!(house.read("1", "learning"), "Touche apprise : Lumière (même touche)");
    // L'écoute s'arrête.
    assert_eq!(house.sent.pop(), Some(Asked::Listen(DEFAULT_HZ, 0)));
    house.sent.clear();
    assert_eq!(house.read("1", "key-light"), "Radio, 303,875 MHz");

    assert_eq!(house.devices["1-light"].name, "Ventilateur de plafond (lumière)");
    house.power("1-light", true).unwrap();
    let [Asked::Send { key: RADIO_OUT, hz: 303_875_000, repeat: 10, edges }] = house.sent.as_slice() else { panic!() };
    assert!(is_like(edges, &held(0xa5c, 1, 0)));
    house.sent.clear();
    // Déjà allumée : la même touche l'éteindrait.
    house.power("1-light", true).unwrap();
    assert!(house.sent.is_empty() && house.on["1-light"]);
    house.set("1-light", "wrong", None).unwrap();
    assert!(house.sent.is_empty() && !house.on["1-light"]);

    // La touche suivante s'écoute directement au bon endroit.
    house.set("1", "key", Some("off")).unwrap();
    house.set("1", "learn", None).unwrap();
    assert_eq!(house.sent, [Asked::Listen(303_875_000, 13)]);
}

#[test]
fn the_real_remote_is_followed_but_not_the_echo() {
    let mut house = House::joined(&[]);
    house.add("fireplace");
    house.teach("1", "toggle", 5);
    house.power("1", true).unwrap();
    house.hear(heard(INFRARED_IN, &nec(5, 3)));
    assert!(house.on["1"], "c'était son propre signal");
    house.wait(3_000);
    // Une touche tenue ne compte qu'une fois.
    for _ in 0..4 {
        house.hear(heard(INFRARED_IN, &nec(5, 3)));
        house.now_ms += 110;
    }
    assert!(!house.on["1"]);
    house.wait(1_000);
    house.hear(heard(INFRARED_IN, &nec(5, 8)));
    assert!(house.on["1"]);
}

#[test]
fn silence_and_a_lost_board_end_the_lesson() {
    let mut house = House::joined(&[]);
    house.add("light");
    house.set("1", "learn", None).unwrap();
    house.wait(61_000);
    assert_eq!((house.read("1", "learning"), house.controller.wake_ms()), (SILENCE.into(), None));
    house.set("1", "learn", None).unwrap();
    let outputs = house.controller.link(BOARD, false);
    house.follow(outputs);
    assert_eq!((house.read("1", "learning"), house.online["1"]), (LOST.into(), false));
    assert_eq!(house.set("1", "learn", None), Err(LOST.into()));
}

#[test]
fn a_board_without_the_action_hears_one_frequency() {
    let mut house = House::new(&[]);
    let mut entities = listed();
    entities.pop();
    house.join(&entities);
    house.add("fan");
    house.set("1", "band", Some("315000000")).unwrap();
    assert!(house.set("1", "learn", None).is_err());
    house.set("1", "band", Some("any")).unwrap();
    house.set("1", "learn", None).unwrap();
    for _ in 0..2 {
        house.wait(2_000);
        house.hear(heard(RADIO_IN, &held(0x123, 4, 1)));
    }
    assert!(house.sent.is_empty());
    assert_eq!(house.read("1", "key-off"), "Radio, 433,92 MHz");
}

#[test]
fn keys_and_appliances_are_forgotten() {
    let mut house = House::joined(&[]);
    house.add("light");
    house.teach("1", "toggle", 5);
    house.set("1", "key-toggle", Some("erase")).unwrap();
    assert!(!house.shows("1", "key-toggle") && house.devices["1"].capabilities.is_empty());
    house.set("1", "remove", None).unwrap();
    assert!(!house.devices.contains_key("1"));
    // Son numéro ne resert pas.
    house.add("light");
    assert!(house.devices.contains_key("2"));
    assert!(house.set("2", "name", Some(" ")).is_err() && house.set("2", "level", Some("x")).is_err());
}

#[test]
fn the_fullest_memory_fits_in_the_host() {
    let mut house = House::joined(&[]);
    house.add("air-conditioner");
    house.teach("1", "off", 1);
    let mut number = 0;
    let refused = loop {
        // Une touche de climatiseur : trois cents durées de quatre sortes.
        let edges: Vec<_> = nec(number, 1).into_iter().take(67).chain([-5_000]).cycle().take(68 * 5 - 1).collect();
        number += 1;
        let device = if number <= 42 { "1" } else { "2" };
        if number == 43 {
            house.add("air-conditioner");
        }
        house.set(device, "own", Some(&format!("Réglage {number}"))).unwrap();
        if let Err(reason) = house.set(device, "learn", None) {
            break reason;
        }
        house.hear(heard(INFRARED_IN, &edges));
        if number == 84 {
            break String::new();
        }
    };
    assert!(house.saved.len() < 64 * 1024, "{refused} {}", house.saved.len());
    assert!(number > 80, "{number}");
}
