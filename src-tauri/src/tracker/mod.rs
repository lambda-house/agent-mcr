//! The session tracker (D20, MCR-721): one event-sourced journal per top-level
//! session, kept by the harness service only. `track.rs` decides, `tally.rs`
//! counts and `watchdog.rs` judges, all three pure; `host.rs` runs the engine,
//! and `harness_tracks.rs` finds the facts in the store. See `docs/architecture/tracker.md`.
mod host;
mod items;
mod tally;
mod track;
pub mod watchdog;

pub use host::{Page, Sweep, Tracker};
pub use items::{Change, End, Items, REPLACED};
use tally::summary;
pub use track::{Evidence, Fact, Leaving, Prompt, Seen, State};

/// A fact of the store with its number in its track.
#[derive(Clone, Debug, PartialEq)]
pub struct Numbered {
    pub track: String,
    /// The member the track belongs to
    pub root: String,
    pub number: u64,
    pub at: u64,
    pub fact: Fact,
}
