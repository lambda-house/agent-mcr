//! MCR-566. A local, best-effort app log. No dependency on the service, no
//! free text from the page, and no disk work on the command or terminal path.
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const WEEK: u64 = 7 * 86400;
const LIMIT: usize = 256;
const CAP: u64 = 96 * 1024;
const NAME: &str = "incidents-v1.json";
const VERSION: &str = env!("CARGO_PKG_VERSION");

// The page imports this same closed vocabulary. A site is area.operation.kind.
fn known(site: &str) -> bool {
    static SITES: OnceLock<Vec<String>> = OnceLock::new();
    SITES
        .get_or_init(|| {
            serde_json::from_str(include_str!("../../src/utils/incidentSites.json")).unwrap()
        })
        .iter()
        .any(|key| key == site)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Event {
    site: String,
    session: Option<String>,
    count: u32,
}

fn session_ok(session: &Option<String>) -> bool {
    session.as_ref().is_none_or(|id| {
        id.len() == 12
            && id
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
    })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    site: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<String>,
    version: String,
    first: u64,
    last: u64,
    count: u64,
}

fn read(dir: &Path) -> Vec<Entry> {
    let path = dir.join(NAME);
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= CAP)
    {
        return vec![];
    }
    let Ok(file) = std::fs::File::open(path) else {
        return vec![];
    };
    serde_json::from_reader(file.take(CAP)).unwrap_or_default()
}

fn merge(rows: &mut Vec<Entry>, events: impl IntoIterator<Item = Event>, now: u64) {
    // Expire inactive groups. A backward clock adjustment must not discard
    // every group or leave future timestamps that prevent expiry.
    rows.retain_mut(|r| {
        r.last = r.last.min(now);
        r.first = r.first.min(r.last);
        now - r.last < WEEK
            && known(&r.site)
            && session_ok(&r.session)
            && r.version.len() <= 32
            && r.version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    });
    for e in events {
        if e.count == 0 || !known(&e.site) || !session_ok(&e.session) {
            continue;
        }
        let mut row = match rows
            .iter()
            .position(|r| r.site == e.site && r.session == e.session && r.version == VERSION)
        {
            Some(i) => rows.remove(i),
            None => Entry {
                site: e.site,
                session: e.session,
                version: VERSION.into(),
                first: now,
                last: now,
                count: 0,
            },
        };
        row.count = row.count.saturating_add(u64::from(e.count));
        row.last = now;
        rows.push(row);
        if rows.len() > LIMIT {
            rows.drain(..rows.len() - LIMIT);
        }
    }
}

fn save(dir: &Path, rows: &[Entry]) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(rows)?;
    if bytes.len() as u64 > CAP {
        return Err(std::io::Error::other("incident log size limit"));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&bytes)?;
    tmp.persist(dir.join(NAME))?;
    Ok(())
}

fn writer(rx: mpsc::Receiver<Vec<Event>>) {
    let Ok(dir) = crate::get_config_dir() else {
        return;
    };
    let mut rows = read(&dir);
    // Expire old snapshots on startup and hourly, even on quiet machines.
    let mut timeout = Duration::ZERO;
    loop {
        let batch = match rx.recv_timeout(timeout) {
            Ok(batch) => batch,
            Err(mpsc::RecvTimeoutError::Timeout) => Vec::new(),
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        timeout = Duration::from_secs(3600);
        let before = rows.len();
        let maintenance = batch.is_empty();
        // At most four snapshots per second. Overflow drops events, and
        // a failed write leaves the previous snapshot intact.
        if !maintenance {
            std::thread::sleep(Duration::from_millis(250));
        }
        let Ok(at) = SystemTime::now().duration_since(UNIX_EPOCH) else {
            continue;
        };
        merge(
            &mut rows,
            batch.into_iter().chain(
                rx.try_iter()
                    .take(if maintenance { 0 } else { 16 })
                    .flatten(),
            ),
            at.as_secs(),
        );
        if !maintenance || before != rows.len() {
            let _ = save(&dir, &rows);
        }
    }
}

#[tauri::command]
pub(crate) fn record_incidents(events: Vec<Event>) {
    if events.is_empty()
        || events.len() > LIMIT
        || !events
            .iter()
            .all(|e| known(&e.site) && session_ok(&e.session))
    {
        return;
    }
    let _ = start().try_send(events);
}

pub(crate) fn start() -> &'static mpsc::SyncSender<Vec<Event>> {
    static QUEUE: OnceLock<mpsc::SyncSender<Vec<Event>>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(16);
        let _ = std::thread::Builder::new()
            .name("incident-log".into())
            .spawn(move || writer(rx));
        tx
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event() -> Event {
        Event {
            site: "live.list.service".into(),
            session: None,
            count: 1,
        }
    }
    #[test]
    fn active_groups_survive_clock_corrections_and_expire_after_inactivity() {
        let mut rows = vec![];
        for now in [2, 1, WEEK, WEEK + 2] {
            merge(&mut rows, [event()], now);
        }
        assert_eq!(
            (rows[0].first, rows[0].last, rows[0].count),
            (1, WEEK + 2, 4)
        );
        merge(&mut rows, [], 2 * WEEK + 2);
        assert!(rows.is_empty());
    }
    #[test]
    fn offline_repeats_are_bounded_and_expire() {
        let temp = tempfile::tempdir().unwrap();
        let mut rows = vec![];
        merge(&mut rows, (0..100).map(|_| event()), 1);
        save(temp.path(), &rows).unwrap();
        let mut rows = read(temp.path());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].count, 100);
        merge(
            &mut rows,
            (0..300).map(|n| Event {
                session: Some(format!("{n:012x}")),
                ..event()
            }),
            2,
        );
        assert_eq!(rows.len(), LIMIT);
        save(temp.path(), &rows).unwrap();
        merge(&mut rows, [event()], WEEK + 2);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].count, 1);
    }
    #[test]
    fn no_free_text_or_invalid_session_survives() {
        let mut rows = vec![];
        merge(
            &mut rows,
            [
                Event {
                    site: "curl -H token=secret".into(),
                    ..event()
                },
                Event {
                    session: Some("/home/private".into()),
                    ..event()
                },
            ],
            1,
        );
        assert!(rows.is_empty());
        assert!(serde_json::from_str::<Event>(
            r#"{"site":"live.list.service","count":1,"text":"secret"}"#
        )
        .is_err());
        let temp = tempfile::tempdir().unwrap();
        assert!(save(&temp.path().join("missing"), &rows).is_err());
    }
}
