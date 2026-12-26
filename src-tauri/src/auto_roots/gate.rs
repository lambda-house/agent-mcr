//! When the app may ask about a root (MCR-703 part 2). Built where the add
//! button is, and for the tests

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// One picker or dialog at a time, and a pause after a cancel that doubles
/// each time: a page that keeps asking cannot wear the person down. Held here
/// and not by the page
pub struct Gate(Mutex<Turn>);

struct Turn {
    busy: bool,
    cancels: u32,
    until: Option<Instant>,
}

const FIRST_PAUSE: Duration = Duration::from_secs(2);
const LONGEST_PAUSE: Duration = Duration::from_secs(600);

fn pause(cancels: u32) -> Duration {
    FIRST_PAUSE.saturating_mul(2u32.saturating_pow(cancels.saturating_sub(1))).min(LONGEST_PAUSE)
}

/// The one turn; it ends when this is dropped, also by a panic
pub struct Pass<'a>(&'a Gate);

impl Gate {
    pub const fn new() -> Self {
        Self(Mutex::new(Turn { busy: false, cancels: 0, until: None }))
    }

    fn turn(&self) -> std::sync::MutexGuard<'_, Turn> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Refused while another is open, never queued
    pub fn enter(&self, now: Instant) -> Result<Pass<'_>, String> {
        let mut turn = self.turn();
        if turn.busy {
            return Err("A question about an auto-mode root is open already".into());
        }
        if let Some(left) = turn.until.and_then(|t| t.checked_duration_since(now)).filter(|d| !d.is_zero()) {
            return Err(format!("You cancelled just now. Try again in {} s.", left.as_secs() + 1));
        }
        turn.busy = true;
        Ok(Pass(self))
    }
}

impl Pass<'_> {
    pub fn cancelled(&self, now: Instant) {
        let mut turn = self.0.turn();
        turn.cancels = turn.cancels.saturating_add(1);
        turn.until = Some(now + pause(turn.cancels));
    }

    pub fn added(&self) {
        let mut turn = self.0.turn();
        turn.cancels = 0;
        turn.until = None;
    }
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        self.0.turn().busy = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_question_at_a_time_and_a_growing_pause_after_a_cancel() {
        let gate = Gate::new();
        let now = Instant::now();
        let first = gate.enter(now).unwrap();
        assert!(gate.enter(now).err().unwrap().contains("open already"));
        first.cancelled(now);
        drop(first);
        assert!(gate.enter(now).err().unwrap().contains("Try again in"));
        assert!(gate.enter(now + Duration::from_millis(1999)).is_err());
        let later = now + Duration::from_secs(2);
        let second = gate.enter(later).unwrap();
        second.cancelled(later);
        drop(second);
        assert!(gate.enter(later + Duration::from_millis(3999)).is_err());
        let third = gate.enter(later + Duration::from_secs(4)).unwrap();
        // A folder that was added ends the row of cancels
        third.added();
        drop(third);
        assert!(gate.enter(later + Duration::from_secs(4)).is_ok());
        assert!((1..40).all(|n| pause(n + 1) >= pause(n)) && pause(u32::MAX) == LONGEST_PAUSE);
        // A panic in the middle leaves nothing open
        let gate = std::sync::Arc::new(Gate::new());
        let g = gate.clone();
        assert!(std::thread::spawn(move || { let _pass = g.enter(Instant::now()).unwrap(); panic!("on purpose") }).join().is_err());
        assert!(gate.enter(Instant::now()).is_ok());
    }
}
