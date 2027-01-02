//! Apprend les touches des télécommandes infrarouges et radio, et les rejoue par un
//! émetteur ESPHome.
//!
//! L'émetteur est un appareil ESPHome ordinaire, avec `infrared` ou `radio_frequency`. Il
//! ne connaît aucune marque : il rend les durées qu'il entend, et rejoue celles qu'on lui
//! donne. Rien ici ne touche au réseau.

mod appliance;
mod board;
mod controller;
mod learning;
mod signal;
#[cfg(any(test, feature = "simulated"))]
pub mod simulated;
mod view;

pub use controller::{Controller, Output};
pub use view::Dial;
