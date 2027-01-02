//! Le programme réel, un relais Bluetooth simulé et une machine à café simulée : l'ajout,
//! une recette, sa file, et l'entretien.
#![allow(clippy::unwrap_used)]

mod relay;
mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::SinkExt;
use genkano_esphome::bluetooth::simulated::{Asked, advert, answer, linked, listed};
use genkano_jura::simulated::Z8;
use serde_json::{Value, json};
use support::{
    Folder, Socket, built, http, install, open, read, shipped, start_server_with, wait_for, wait_longer_for,
};
use tokio_tungstenite::tungstenite::Message;

const RELAY: &str = "7c:9e:bd:00:11:22";
const ADDRESS: u64 = 0xc0ff_ee00_1122;
const WRITTEN: &str = "c0:ff:ee:00:11:22";
const JURA: &str = "jura:1";

/// Un relais près d'une Z8. Sa position dans la liste est le numéro d'une valeur.
async fn kitchen(z8: &Arc<Mutex<Z8>>) -> u16 {
    let shorts = [0x1524, 0x1525, 0x1527, 0x1529, 0x1533, 0x1534];
    let values = shorts.map(|short| format!("5a40{short:04x}-ab2e-2548-c435-08c300000710"));
    let (z8, mut joined) = (Arc::clone(z8), false);
    let named = move |handle: u64| values[usize::try_from(handle).unwrap() - 1].clone();
    let relaying = move |asked| {
        let mut z8 = z8.lock().unwrap();
        match asked {
            // Une machine jointe ne s'annonce plus.
            Asked::Listen if joined => Vec::new(),
            Asked::Listen => vec![advert(ADDRESS, -60, "TT214H BlueFrog", 171, &z8.announced())],
            Asked::Link(address, wanted) => {
                joined = wanted;
                vec![linked(address, wanted)]
            }
            Asked::List(address) => {
                let all: Vec<_> = (1..=6_u32).map(|handle| (named(handle.into()), handle)).collect();
                listed(address, &all).into()
            }
            Asked::Read(address, handle) => {
                let value = z8.read(&named(handle));
                vec![answer(address, handle, value.as_deref().map(Some).ok_or(()))]
            }
            Asked::Write(address, handle, data) => {
                let heard = z8.write(&named(handle), &data);
                vec![answer(address, handle, if heard { Ok(None) } else { Err(()) })]
            }
        }
    };
    relay::relay(RELAY, relaying).await
}

/// Change un réglage, et attend que l'extension l'accepte.
async fn adjust(socket: &mut Socket, control: &str, value: Value) {
    let asked = json!({"device": JURA, "control": control, "value": value});
    socket.send(Message::text(asked.to_string())).await.unwrap();
    let ended = |message: &Value| {
        let status = &message["event"]["data"]["status"]["status"];
        status == "confirmed" || status == "failed" || message["type"] == "rejected"
    };
    let end = wait_for(socket, ended).await;
    assert_eq!(end["event"]["data"]["status"]["status"], "confirmed", "{control} : {end}");
}

/// Attend cette valeur, lue de nouveau à chaque essai.
async fn shown(url: &str, cookie: &str, control: &str, wanted: &str) {
    let mut last = Value::Null;
    for _ in 0..60 {
        let mut socket = open(url, cookie).await.unwrap();
        let snapshot = wait_for(&mut socket, |message| message["type"] == "snapshot").await;
        let all = snapshot["controls"][JURA].as_array().cloned().unwrap_or_default();
        last = all.iter().find(|one| one["id"] == control).map_or(Value::Null, |one| one["value"].clone());
        if last == wanted {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("{control} : {last}");
}

#[tokio::test]
#[ignore = "demande la cible wasm32-wasip2"]
async fn kim_gets_two_coffees_in_a_row() {
    let z8 = Arc::new(Mutex::new(Z8::default()));
    let port = kitchen(&z8).await;
    let folder = Folder::new("jura");
    // Le relais est un appareil ESPHome : l'extension livrée le relie.
    let shipped = shipped();
    let sources = ["--esphome", "--extensions", shipped.to_str().unwrap()];
    let (_server, url, code) = start_server_with(&sources, &folder, true);
    let person = json!({"code": code, "name": "Alice", "password": "mot de passe"});
    let (_, cookie) = http(&url, "POST", "setup", "", &person).await;
    install(&url, &cookie, &built("extensions/jura", "jura")).await;

    // Sans relais, rien n'est trouvé ni ajouté.
    let peers = "extensions/jura/peers";
    let found = format!("{peers}/found");
    let machine = json!({"host": WRITTEN.to_uppercase(), "name": "Café"});
    assert_eq!(http(&url, "GET", &found, &cookie, &Value::Null).await.0, 409);
    let board = json!({"host": "127.0.0.1", "port": port});
    assert_eq!(http(&url, "POST", "esphome", &cookie, &board).await.0, 201);
    let expected = json!([{"name": "TT214H BlueFrog", "model": null, "host": WRITTEN, "added": false}]);
    assert_eq!(read(&url, &found, &cookie).await, expected);
    assert_eq!(http(&url, "POST", peers, &cookie, &json!({"host": "salon.local"})).await.0, 422);
    assert_eq!(http(&url, "POST", peers, &cookie, &json!({"host": "00:00:00:00:00:01"})).await.0, 502);
    assert_eq!(http(&url, "POST", peers, &cookie, &machine).await.0, 201);

    let mut socket = open(&url, &cookie).await.unwrap();
    let snapshot = wait_for(&mut socket, |message| message["type"] == "snapshot").await;
    assert_eq!((&snapshot["linked"][0]["bluetooth"], &snapshot["linked"][0]["consent"]), (&json!(true), &json!(false)));
    shown(&url, &cookie, "state", "Prête").await;
    shown(&url, &cookie, "filters", "9").await;
    shown(&url, &cookie, "count-3", "152").await;

    adjust(&mut socket, "add", json!("46")).await;
    adjust(&mut socket, "add", json!("1")).await;
    adjust(&mut socket, "name", json!("Kim")).await;
    adjust(&mut socket, "save", Value::Null).await;
    wait_for(&mut socket, |message| message["controls"][JURA].as_array().is_some_and(|all| all[1]["name"] == "Kim"))
        .await;
    adjust(&mut socket, "pour-1", Value::Null).await;
    shown(&url, &cookie, "state", "Place une tasse pour : Ristretto").await;
    assert_eq!(z8.lock().unwrap().orders.len(), 1);
    adjust(&mut socket, "resume", Value::Null).await;
    shown(&url, &cookie, "line", "Aucun café en attente").await;
    let codes: Vec<_> = z8.lock().unwrap().orders.iter().map(|order| order[0]).collect();
    assert_eq!((codes, z8.lock().unwrap().ignored), (vec![0x2e, 0x01], 0));

    // Une machine retirée n'est plus dans la maison.
    assert_eq!(http(&url, "DELETE", &format!("{peers}/1"), &cookie, &Value::Null).await.0, 204);
    let gone = |message: &Value| {
        message["home"]["devices"].as_array().is_some_and(|all| all.iter().all(|one| one["id"] != JURA))
    };
    wait_longer_for(&mut socket, Duration::from_secs(10), gone).await;
}
