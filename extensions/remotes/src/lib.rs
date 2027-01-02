//! Les appareils à télécommande infrarouge ou radio, par un émetteur ESPHome.
//!
//! Tout ce qui comprend un signal est dans `crates/remotes`, sans réseau ni WebAssembly.
//! Ce fichier le relie à la maison.

use std::time::{SystemTime, UNIX_EPOCH};

use genkano_kit::controls::{self, Choice, Control, Panel, Range, Reading, Shape};
use genkano_kit::provider::{self, Availability, Report};
use genkano_kit::{
    Adjustment, ControlValue, EsphomeLink, EsphomeMessage, Event, Extension, Order, StateChange, esphome, extension,
    log, save, saved, wake_in,
};
use genkano_link as link;
use genkano_model::DeviceId;
use genkano_remotes::{Controller, Dial, Output};

struct Remotes(Controller);

extension!(Remotes, "manifest.json");

const GONE: &str = "cet appareil n'est plus là";

impl Extension for Remotes {
    fn start() -> Result<Self, String> {
        provider::reachable(true);
        Ok(Self(Controller::new(&saved())))
    }

    fn handle(&mut self, event: Event) {
        let now_ms = now_ms();
        let remotes = &mut self.0;
        let outputs = match event {
            Event::EsphomeBoards(boards) => remotes.boards(boards),
            Event::Esphome(EsphomeLink { board, online }) => remotes.link(&board, online),
            Event::EsphomeMessage(EsphomeMessage { board, kind, payload }) => {
                remotes.message(&board, kind, &payload, now_ms)
            }
            Event::Ordered(Order { id, device, command }) => match (DeviceId::new(device), command.try_into()) {
                (Ok(device), Ok(command)) => remotes.command(id, &device, command, now_ms),
                _ => vec![Output::Failed(id, GONE.into())],
            },
            Event::Adjusted(Adjustment { id, device, control, value }) => match DeviceId::new(device) {
                Ok(device) => remotes.adjusted(id, &device, &control, value.map(read).as_ref(), now_ms),
                Err(_) => vec![Output::Refused(id, GONE.into())],
            },
            Event::Timer => remotes.timer(now_ms),
            _ => return,
        };
        self.follow(outputs);
        if let Some(at_ms) = self.0.wake_ms() {
            let seconds = at_ms.saturating_sub(now_ms).div_ceil(1000);
            wake_in(u32::try_from(seconds).unwrap_or(u32::MAX));
        }
    }
}

impl Remotes {
    fn follow(&mut self, outputs: Vec<Output>) {
        // Un ordre suit toujours ses messages.
        let mut lost = false;
        for output in outputs {
            match output {
                Output::Devices(devices) => {
                    let devices: Vec<_> = devices.into_iter().map(Into::into).collect();
                    if let Err(refusal) = provider::offer(&devices) {
                        log::error(&format!("liste d'appareils refusée : {refusal:?}"));
                    }
                }
                Output::Available(device, online) => {
                    provider::tell(&[Report::Available(Availability { device: device.into(), online })]);
                }
                Output::State(device, state) => {
                    provider::tell(&[Report::State(StateChange { device: device.into(), state: state.into() })]);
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
                Output::Send { board, kind, payload } => {
                    if let Err(refusal) = esphome::send(&board, kind, &payload) {
                        lost = true;
                        log::warning(&format!("message non envoyé à l'émetteur {board} : {refusal:?}"));
                    }
                }
                Output::Sent(order, _) if lost => provider::failed(order, UNSENT),
                Output::Done(order) if lost => controls::failed(order, UNSENT),
                Output::Sent(order, expected) => provider::sent(order, expected.into()),
                Output::Failed(order, reason) => provider::failed(order, &reason),
                Output::Done(order) => controls::sent(order, &[], None),
                Output::Refused(order, reason) => controls::failed(order, &reason),
                Output::Save => {
                    if !save(&self.0.saved()) {
                        log::error("mémoire pleine : les dernières touches seront oubliées au redémarrage");
                    }
                }
            }
        }
    }
}

const UNSENT: &str = "le signal n'est pas parti";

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
