//! Runs the tests inside `units/skills.rs`, which no part of the app uses yet
//! (MCR-577). Remove this file when the app declares the module.

#[path = "../src/secret_shape.rs"]
mod secret_shape;
#[allow(dead_code)] // the roles check, which `unit_definition.rs` covers
#[path = "../src/units/definition.rs"]
mod definition;
#[path = "../src/units/skills.rs"]
mod skills;
