//! Runs the tests inside `units/delivery.rs`, which no part of the app uses
//! yet (MCR-482). Remove this file when the app declares the module.

#[path = "../src/units/delivery.rs"]
mod delivery;
