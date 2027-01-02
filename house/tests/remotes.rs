//! Le programme réel et un émetteur ESPHome simulé : l'ajout d'un ventilateur, deux touches
//! apprises, et leur envoi par une commande ordinaire.
#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use futures_util::SinkExt;
use genkano_link::wire::{Writer, varint};
use genkano_remotes::simulated::{
    Asked, INFRARED_IN, INFRARED_OUT, Message as Sent, RADIO_IN, RADIO_OUT, asked, framed, heard, held, listed, nec,
};
use serde_json::{Value, json};
use support::{Folder, Socket, built, http, install, open, shipped, start_server_with, wait_for};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

const STATION: &str = "remotes:board-7c9ebd001122";
const FAN: &str = "remotes:1";
const LIGHT: &str = "remotes:1-light";

/// Un émetteur simulé : ce qu'il entend, et ce qu'on lui demande.
struct Station {
    port: u16,
    ears: broadcast::Sender<Sent>,
    asked: mpsc::UnboundedReceiver<Asked>,
}

impl Station {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (ears, _) = broadcast::channel(16);
        let (told, asked) = mpsc::unbounded_channel();
        let all = ears.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { return };
                tokio::spawn(serve(stream, all.subscribe(), told.clone()));
            }
        });
        Self { port, ears, asked }
    }

    async fn next(&mut self) -> Asked {
        timeout(Duration::from_secs(10), self.asked.recv()).await.unwrap().unwrap()
    }
}

async fn serve(mut stream: TcpStream, mut ears: broadcast::Receiver<Sent>, told: mpsc::UnboundedSender<Asked>) {
    let mut received = Vec::new();
    loop {
        while let Some((length, (kind, rest))) =
            received.get(1..).and_then(varint).and_then(|(length, rest)| Some((length as usize, varint(rest)?)))
            && let Some(payload) = rest.get(..length)
        {
            let (kind, payload) = (kind as u32, payload.to_vec());
            let used = received.len() - rest.len() + length;
            received.drain(..used);
            let about = Writer::default().text(2, "salon").text(3, "7C:9E:BD:00:11:22").text(13, "Salon");
            let answers = match kind {
                1 => vec![(2, Writer::default().number(1, 1_u32).done())],
                7 => vec![(8, Vec::new())],
                9 => vec![(10, about.done())],
                11 => listed().into_iter().chain([(19, Vec::new())]).collect(),
                _ => {
                    asked(kind, &payload).into_iter().for_each(|asked| told.send(asked).unwrap());
                    Vec::new()
                }
            };
            for answer in answers {
                stream.write_all(&framed(&answer)).await.unwrap();
            }
        }
        tokio::select! {
            read = stream.read_buf(&mut received) => if !matches!(read, Ok(1..)) { return },
            Ok(heard) = ears.recv() => if stream.write_all(&framed(&heard)).await.is_err() { return },
        }
    }
}

/// Change un réglage ou commande un appareil, et rend la fin.
async fn ask(socket: &mut Socket, asked: Value) -> Value {
    socket.send(Message::text(asked.to_string())).await.unwrap();
    let ended = |message: &Value| {
        let status = &message["event"]["data"]["status"]["status"];
        status == "confirmed" || status == "failed" || message["type"] == "rejected"
    };
    wait_for(socket, ended).await
}

async fn adjust(socket: &mut Socket, device: &str, control: &str, value: Value) {
    let end = ask(socket, json!({"device": device, "control": control, "value": value})).await;
    assert_eq!(end["event"]["data"]["status"]["status"], "confirmed", "{control} : {end}");
}

/// Attend cette valeur, lue de nouveau à chaque essai.
async fn shown(url: &str, cookie: &str, control: &str, wanted: &str) {
    let mut last = Value::Null;
    for _ in 0..40 {
        let mut socket = open(url, cookie).await.unwrap();
        let snapshot = wait_for(&mut socket, |message| message["type"] == "snapshot").await;
        let all = snapshot["controls"][FAN].as_array().cloned().unwrap_or_default();
        last = all.iter().find(|one| one["id"] == control).map_or(Value::Null, |one| one["value"].clone());
        if last.as_str().is_some_and(|last| last.starts_with(wanted)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("{control} : {last}");
}

#[tokio::test]
#[ignore = "demande la cible wasm32-wasip2"]
async fn a_ceiling_fan_is_learned_then_commanded() {
    let mut station = Station::start().await;
    let folder = Folder::new("remotes");
    let shipped = shipped();
    let sources = ["--esphome", "--extensions", shipped.to_str().unwrap()];
    let (_server, url, code) = start_server_with(&sources, &folder, true);
    let person = json!({"code": code, "name": "Alice", "password": "mot de passe"});
    let (_, cookie) = http(&url, "POST", "setup", "", &person).await;
    install(&url, &cookie, &built("extensions/remotes", "remotes")).await;
    let mut socket = open(&url, &cookie).await.unwrap();
    let board = json!({"host": "127.0.0.1", "port": station.port});
    assert_eq!(http(&url, "POST", "esphome", &cookie, &board).await.0, 201);
    wait_for(&mut socket, |message| message["controls"][STATION].is_array()).await;

    adjust(&mut socket, STATION, "kind", json!("fan")).await;
    adjust(&mut socket, STATION, "name", json!("Ventilateur")).await;
    adjust(&mut socket, STATION, "add", Value::Null).await;

    // La lumière, par radio, sur la deuxième fréquence essayée.
    adjust(&mut socket, FAN, "key", json!("light")).await;
    adjust(&mut socket, FAN, "learn", Value::Null).await;
    assert_eq!(station.next().await, Asked::Listen(433_920_000, 4));
    assert_eq!(station.next().await, Asked::Listen(303_875_000, 4));
    tokio::time::sleep(Duration::from_millis(200)).await;
    station.ears.send(heard(RADIO_IN, &held(0xa5c, 4, 1))).unwrap();
    shown(&url, &cookie, "learning", "Entendue").await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    station.ears.send(heard(RADIO_IN, &held(0xa5c, 4, 2))).unwrap();
    shown(&url, &cookie, "learning", "Touche apprise").await;
    while station.next().await != Asked::Listen(433_920_000, 0) {}

    let on = json!({"device": LIGHT, "command": "set_power", "value": true});
    let mut socket = open(&url, &cookie).await.unwrap();
    let end = ask(&mut socket, on).await;
    assert_eq!(end["event"]["data"]["status"]["status"], "confirmed", "{end}");
    let Asked::Send { key: RADIO_OUT, hz: 303_875_000, repeat: 10, edges } = station.next().await else { panic!() };
    assert_eq!(edges.len(), 26);

    // L'arrêt, par infrarouge.
    adjust(&mut socket, FAN, "band", json!("infrared")).await;
    adjust(&mut socket, FAN, "key", json!("off")).await;
    adjust(&mut socket, FAN, "learn", Value::Null).await;
    // L'émetteur n'écoute pas l'écho de son propre signal.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    station.ears.send(heard(INFRARED_IN, &nec(0x20df_10ef, 1))).unwrap();
    shown(&url, &cookie, "key-off", "Infrarouge").await;
    adjust(&mut socket, FAN, "key-off", json!("try")).await;
    let Asked::Send { key: INFRARED_OUT, hz: 38_000, repeat: 1, edges } = station.next().await else { panic!() };
    assert_eq!(edges.len(), 68);
}
