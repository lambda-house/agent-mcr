//! Runs the tests inside `units/run.rs`, and those of the gate it asks, which
//! no part of the app uses yet (MCR-579). Remove this file when the app
//! declares the modules.

#[path = "../src/units/delivery.rs"]
mod delivery;
#[path = "../src/units/run.rs"]
mod run;
