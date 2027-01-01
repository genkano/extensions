//! Les machines à café Jura, par Bluetooth.
//!
//! Tout ce qui comprend une Jura est dans `crates/jura`, sans radio ni WebAssembly : la
//! carte des boissons, les recettes, la file et l'entretien. Ce fichier la relie à la maison.

use std::time::{SystemTime, UNIX_EPOCH};

use genkano_jura::{Controller, Dial, Output};
use genkano_kit::controls::{self, Choice, Control, Panel, Range, Reading, Shape};
use genkano_kit::provider::{self, Availability, Report};
use genkano_kit::{Adjustment, ControlValue, Event, Extension, bluetooth, extension, log, save, saved, wake_in};
use genkano_link as link;
use genkano_link::local::Peer;
use genkano_model::DeviceId;

struct Jura(Controller);

extension!(Jura, "manifest.json");

impl Extension for Jura {
    fn start() -> Result<Self, String> {
        provider::reachable(true);
        Ok(Self(Controller::new(&saved())))
    }

    fn handle(&mut self, event: Event) {
        let now_ms = now_ms();
        let jura = &mut self.0;
        let outputs = match event {
            Event::Peers(all) => {
                jura.peers(all.into_iter().map(|peer| Peer { id: peer.id, name: peer.name }).collect(), now_ms)
            }
            Event::BluetoothOpened(opened) => {
                let announced: Vec<_> = opened.announced.into_iter().map(|maker| (maker.company, maker.data)).collect();
                jura.opened(&opened.peer, &announced, now_ms)
            }
            Event::BluetoothClosed(peer) => jura.closed(&peer, now_ms),
            Event::BluetoothAnswered(answer) => jura.answered(&answer.peer, answer.value.as_deref(), now_ms),
            Event::Adjusted(Adjustment { id, device, control, value }) => match DeviceId::new(device) {
                Ok(device) => jura.adjusted(id, &device, &control, value.map(read).as_ref(), now_ms),
                Err(_) => vec![Output::Failed(id, "cette machine n'est plus là".into())],
            },
            Event::Timer => jura.timer(now_ms),
            _ => return,
        };
        self.follow(outputs);
        if let Some(at_ms) = self.0.wake_ms() {
            let seconds = at_ms.saturating_sub(now_ms).div_ceil(1000);
            wake_in(u32::try_from(seconds).unwrap_or(u32::MAX));
        }
    }
}

impl Jura {
    fn follow(&mut self, outputs: Vec<Output>) {
        for output in outputs {
            match output {
                Output::Devices(devices) => {
                    let devices: Vec<_> = devices.into_iter().map(Into::into).collect();
                    if let Err(refusal) = provider::offer(&devices) {
                        log::error(&format!("liste d'appareils refusée : {refusal:?}"));
                    }
                }
                Output::Network(network) => {
                    if let Err(refusal) = provider::describe(&network.into()) {
                        log::error(&format!("réseau refusé : {refusal:?}"));
                    }
                }
                Output::Available(device, online) => {
                    provider::tell(&[Report::Available(Availability { device: device.into(), online })]);
                }
                Output::Panels(all) => show(all),
                Output::Readings(device, changed) => {
                    let device = String::from(device);
                    let named = |(control, value): (String, Option<link::Reading>)| Reading {
                        device: device.clone(),
                        control,
                        value: value.map(written),
                    };
                    controls::tell(&changed.into_iter().map(named).collect::<Vec<_>>());
                }
                Output::Open(peer) => refused("connexion", bluetooth::open(&peer)),
                Output::Close(peer) => bluetooth::close(&peer),
                Output::Read(peer, wanted) => refused("lecture", bluetooth::read(&peer, &wanted)),
                Output::Write(peer, wanted, data) => refused("écriture", bluetooth::write(&peer, &wanted, &data)),
                Output::Done(order) => controls::sent(order, &[], None),
                Output::Failed(order, reason) => controls::failed(order, &reason),
                Output::Save => {
                    if !save(&self.0.saved()) {
                        log::error("mémoire pleine : les dernières recettes seront oubliées au redémarrage");
                    }
                }
            }
        }
    }
}

/// Sans réponse, le contrôleur recommence de lui-même.
fn refused(asked: &str, result: Result<(), bluetooth::Refusal>) {
    if let Err(refusal) = result
        && refusal != bluetooth::Refusal::Offline
    {
        log::warning(&format!("{asked} Bluetooth refusée : {refusal:?}"));
    }
}

/// Décrit tous les réglages, puis donne leurs valeurs.
fn show(all: Vec<(DeviceId, Vec<Dial>)>) {
    let mut readings = Vec::new();
    let mut panels = Vec::new();
    for (device, dials) in all {
        let device = String::from(device);
        let mut controls = Vec::new();
        for Dial { id, name, group, shape, confirm, value } in dials {
            readings.push(Reading { device: device.clone(), control: id.clone(), value: value.map(written) });
            controls.push(Control {
                id,
                name,
                shape: shaped(shape),
                confirm: confirm.map(str::to_owned),
                group: group.map(str::to_owned),
            });
        }
        panels.push(Panel { device, controls });
    }
    match controls::offer(&panels) {
        Ok(()) => controls::tell(&readings),
        Err(refusal) => log::error(&format!("réglages refusés : {refusal:?}")),
    }
}

fn shaped(shape: link::Shape) -> Shape {
    let choices = |options: Vec<link::Choice>| {
        options.into_iter().map(|link::Choice { value, label, confirm }| Choice { value, label, confirm }).collect()
    };
    match shape {
        link::Shape::Switch => Shape::Switch,
        link::Shape::Choice { options } => Shape::Choice(choices(options)),
        link::Shape::Number(link::Range { min, max, step, decimals, unit }) => {
            Shape::Number(Range { min, max, step, decimals, unit })
        }
        link::Shape::Button => Shape::Button,
        link::Shape::Text => Shape::Text,
        link::Shape::Entry { longest } => Shape::Entry(longest),
        link::Shape::Actions { options } => Shape::Actions(choices(options)),
    }
}

fn written(value: link::Reading) -> ControlValue {
    match value {
        link::Reading::On(on) => ControlValue::On(on),
        link::Reading::Number(number) => ControlValue::Number(number),
        link::Reading::Text(text) => ControlValue::Text(text),
    }
}

fn read(value: ControlValue) -> link::Reading {
    match value {
        ControlValue::On(on) => link::Reading::On(on),
        ControlValue::Number(number) => link::Reading::Number(number),
        ControlValue::Text(text) => link::Reading::Text(text),
    }
}

fn now_ms() -> u64 {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since_epoch.as_millis()).unwrap_or(u64::MAX)
}
