//! Screen text per session, kept so that a look at a screen that has not
//! changed asks the runner nothing and parses nothing (MCR-334, lane D of
//! MCR-329).
//!
//! The rule: a cached read is reused only when the runner's list still
//! gives the session the same start, process, last output time, rows and
//! columns as at the read, and the read began at least `SETTLED_MS` after
//! that last output; anything else is a miss, which reads the screen as
//! before. The runner stamps `lastOutput` (whole milliseconds, wall clock)
//! after it appends a chunk to the scrollback, so output stamped `t` was in
//! the scrollback before `t + 1`; a read that began at `t + 2` or later holds
//! all of it, and any later output gets a later stamp. A read that began
//! sooner (the same-millisecond case) is never reused. A clock set back
//! since the read is also a miss.
//!
//! What a hit returns is what a fresh read would have returned at some
//! moment after the last stamped output. The one difference from a fresh
//! read is output the runner has appended but not yet stamped, a window of
//! one lock release: the same window a fresh read has against output that
//! arrives just after it. The decisions (MCR-85's empty input box in
//! `check_drafts`, a prompt for `pump` and `nudge`) are taken from the whole
//! screen as before: only the last `CACHED_LINES` lines are kept, and every
//! reader asks for that many or fewer; a longer `terminal_read` always reads.
//!
//! Screen text can hold anything the terminal showed, a command line too:
//! it stays in memory, never in the store, a message, a report or a log.

use crate::runner::lock;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The most lines a cached read keeps: the tallest look of the service
/// (`new_conversation_on_screen`). A read for more lines is never cached.
pub const CACHED_LINES: usize = 200;

/// How long after a session's last output a read must have begun to be
/// reused: the stamp is taken after the append, in whole milliseconds.
pub const SETTLED_MS: u64 = 2;

/// What a read of a session's screen depends on, as the runner's list gives
/// it. A session's end and restart under the same id (another start,
/// another process) and a runner that came back (its sessions start anew)
/// all give another key.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenKey {
    pub started: u64,
    pub pid: Option<u64>,
    /// `None` when the list did not say: such a read is never reused
    pub last_output: Option<u64>,
    pub rows: u16,
    pub cols: u16,
}

struct Entry {
    key: ScreenKey,
    /// Wall clock in ms when the snapshot was asked for
    read: u64,
    /// The last `CACHED_LINES` lines of the screen, each trimmed at its end
    lines: Vec<String>,
}

/// The cache. A leaf lock: nothing else is locked while it is held, and it
/// is never taken with the store locked.
#[derive(Default)]
pub struct Screens {
    map: Mutex<BTreeMap<String, Entry>>,
}

impl Screens {
    /// The last `lines` lines of the session's screen, when a read with this
    /// key can be reused at `now`.
    pub fn get(&self, id: &str, key: &ScreenKey, lines: usize, now: u64) -> Option<String> {
        if lines > CACHED_LINES {
            return None;
        }
        let map = lock(&self.map);
        let entry = map.get(id).filter(|e| reusable(e, key, now))?;
        Some(tail(&entry.lines, lines))
    }

    /// Keeps a read that began at `read` (ms), from the screen's lines.
    pub fn put(&self, id: &str, key: ScreenKey, read: u64, text: &[String]) {
        let from = text.len().saturating_sub(CACHED_LINES);
        let lines = text[from..].iter().map(|l| l.trim_end().to_string()).collect();
        lock(&self.map).insert(id.to_string(), Entry { key, read, lines });
    }

    /// Keeps only the sessions for which `live` holds (the runner's running ones).
    pub fn retain(&self, live: impl Fn(&str) -> bool) {
        lock(&self.map).retain(|id, _| live(id));
    }

    #[cfg(test)]
    pub fn kept(&self) -> usize {
        lock(&self.map).len()
    }
}

fn reusable(entry: &Entry, key: &ScreenKey, now: u64) -> bool {
    let Some(last) = key.last_output else { return false };
    entry.key == *key && entry.read >= last.saturating_add(SETTLED_MS) && now >= entry.read
}

/// The last `lines` lines (at least one) of a screen's text, trimmed at
/// their ends and joined: what `screen_text` answers.
pub fn tail(text: &[String], lines: usize) -> String {
    let from = text.len().saturating_sub(lines.max(1));
    text[from..].iter().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(last_output: u64) -> ScreenKey {
        ScreenKey { started: 10, pid: Some(7), last_output: Some(last_output), rows: 30, cols: 100 }
    }

    fn text(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("line {i}   ")).collect()
    }

    #[test]
    fn a_read_is_reused_only_for_the_same_key_after_the_output_settled() {
        let screens = Screens::default();
        screens.put("s", key(1_000), 1_002, &text(5));
        assert_eq!(screens.get("s", &key(1_000), 2, 5_000).as_deref(), Some("line 3\nline 4"));
        // New output, a resize, another start or process: a miss
        assert!(screens.get("s", &key(1_001), 2, 5_000).is_none());
        assert!(screens.get("s", &ScreenKey { rows: 31, ..key(1_000) }, 2, 5_000).is_none());
        assert!(screens.get("s", &ScreenKey { cols: 99, ..key(1_000) }, 2, 5_000).is_none());
        assert!(screens.get("s", &ScreenKey { started: 11, ..key(1_000) }, 2, 5_000).is_none());
        assert!(screens.get("s", &ScreenKey { pid: Some(8), ..key(1_000) }, 2, 5_000).is_none());
        assert!(screens.get("s", &ScreenKey { last_output: None, ..key(1_000) }, 2, 5_000).is_none());
        assert!(screens.get("other", &key(1_000), 2, 5_000).is_none());
        // A clock set back since the read: a miss
        assert!(screens.get("s", &key(1_000), 2, 1_001).is_none());
    }

    #[test]
    fn a_read_in_the_millisecond_of_the_last_output_is_never_reused() {
        let screens = Screens::default();
        for read in [1_000, 1_001] {
            screens.put("s", key(1_000), read, &text(5));
            assert!(screens.get("s", &key(1_000), 2, 5_000).is_none(), "read at {read}");
        }
        screens.put("s", key(1_000), 1_002, &text(5));
        assert!(screens.get("s", &key(1_000), 2, 5_000).is_some());
    }

    #[test]
    fn the_cache_answers_as_the_whole_screen_does_up_to_its_lines() {
        let screens = Screens::default();
        let all = text(500);
        screens.put("s", key(1), 100, &all);
        for lines in [1, 14, 40, 200] {
            assert_eq!(screens.get("s", &key(1), lines, 200).unwrap(), tail(&all, lines));
        }
        assert!(screens.get("s", &key(1), CACHED_LINES + 1, 200).is_none(), "a longer read always goes to the runner");
        screens.retain(|id| id != "s");
        assert_eq!(screens.kept(), 0);
    }
}
