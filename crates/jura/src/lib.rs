//! Suit et commande une machine à café Jura par Bluetooth, et tient sa file de cafés.
//!
//! Jura ne décrit pas son Bluetooth. Les messages viennent des projets libres
//! Jutta-Proto et `jura-connect`, et la carte des boissons, de la fiche de la Z8.
//! Rien ici ne touche au réseau : l'extension transmet, le contrôleur comprend.

mod barista;
mod care;
mod coffee;
mod controller;
mod machine;
mod menu;
mod queue;
mod radio;
mod seal;
#[cfg(any(test, feature = "simulated"))]
pub mod simulated;
mod view;

pub use controller::{Controller, Output};
pub use view::Dial;

/// Le fabricant du module Bluetooth, selon qu'un code le protège (172) ou non.
pub const COMPANIES: [u16; 2] = [171, 172];
