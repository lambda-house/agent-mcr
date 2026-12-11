// OpenCode's sessions in the index. OpenCode writes no transcript file: its
// conversations, token counts and tool calls are rows of its own SQLite
// store (`~/.local/share/opencode/opencode.db`, OpenCode 2.4.5). Each of its
// sessions is one `Indexed` entry like a transcript's, so History, the Live
// list's pick and the Usage pane read the same `Session` for every agent.
// The entry's key (its `source`) is the store's path and the session's id,
// `<store>#<id>`: a row of a database, not a file. Nothing reads it as one:
// the walk never lists it and `events_before` refuses it.
//
// The store is opened read-only and is never written. A session is read
// again only when its fingerprint (its own and its messages' last update,
// their count and last sequence number) changed, and then only from the
// first message not yet read: an assistant message that is not complete yet
// ends the read, as a partial line ends a transcript's.
use super::{Indexed, ToolFact, Usage, PARSER_VERSION};
use crate::session_db::Database;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const PROVIDER: &str = "opencode";

/// Where OpenCode keeps its store, below the home folder on every system
/// (its data folder, `~/.local/share/opencode`). `XDG_DATA_HOME` and
/// `OPENCODE_DB` move it for OpenCode; the index does not follow them
pub fn store_path(home: &Path) -> PathBuf {
    home.join(".local/share/opencode/opencode.db")
}

/// The index key of one of the store's sessions
pub fn key(store: &Path, id: &str) -> PathBuf {
    PathBuf::from(format!("{}#{id}", store.display()))
}

/// Whether an index key is an OpenCode session's (`key`), not a transcript's
pub fn is_key(path: &Path) -> bool {
    path.to_string_lossy().rsplit_once('#').is_some_and(|(store, id)| store.ends_with("opencode.db") && id.starts_with("ses_") && !id.contains(['/', '\\']))
}

/// One row of `session_v2`, with what tells a change in its messages
pub struct Row {
    pub id: String,
    pub parent: String,
    pub fork: String,
    pub directory: String,
    pub title: String,
    pub model: String,
    pub created: u64,
    pub updated: u64,
    /// Changes whenever the session or one of its messages does
    pub fingerprint: String,
}

/// A message OpenCode is still writing: a response without `time.completed`
/// and `finish`, a compaction whose `status` is not `completed` yet (its
/// summary and tokens come with that update)
fn open(kind: &str, data: &Value) -> bool {
    match kind {
        "assistant" => data["time"]["completed"].as_u64().is_none() && data["finish"].as_str().is_none(),
        "compaction" => data["status"].as_str().is_some_and(|s| s != "completed"),
        _ => false,
    }
}

/// An integer column as text (`Database::rows` gives every value as text)
fn int(s: &str) -> u64 {
    s.parse::<i64>().map(|n| n.max(0) as u64).unwrap_or(0)
}

/// The store's sessions. Every column the query gives is text or an integer,
/// never NULL: `Database::rows` reads no other
pub fn list(db: &mut Database) -> Result<Vec<Row>, String> {
    // A store without the tables this reader knows (an OpenCode before 2.x
    // keeps `session`, `message` and `part`) has no sessions for it: not an
    // error, which would keep every scan from pruning and from being reused
    let known = db.rows(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('session_v2','session_message','session_part')",
        &[],
    )?;
    if known.first().and_then(|r| r.first()).map(|n| int(n)) != Some(3) {
        return Ok(Vec::new());
    }
    let rows = db.rows(
        "SELECT s.id, COALESCE(s.parent_id,''), COALESCE(s.fork_session_id,''), s.directory, COALESCE(s.title,''),
            CASE WHEN json_valid(s.model) THEN COALESCE(json_extract(s.model,'$.id'),'') ELSE '' END,
            s.time_created, s.time_updated,
            (SELECT COUNT(*) FROM session_message m WHERE m.session_id=s.id),
            COALESCE((SELECT MAX(seq) FROM session_message m WHERE m.session_id=s.id),-1),
            COALESCE((SELECT MAX(time_updated) FROM session_message m WHERE m.session_id=s.id),0)
         FROM session_v2 s",
        &[],
    )?;
    Ok(rows
        .into_iter()
        .filter(|r| r.len() == 11 && !r[0].is_empty())
        .map(|r| Row {
            fingerprint: format!("{}:{}:{}:{}", r[7], r[8], r[9], r[10]),
            id: r[0].clone(),
            parent: r[1].clone(),
            fork: r[2].clone(),
            directory: r[3].clone(),
            title: r[4].clone(),
            model: r[5].clone(),
            created: int(&r[6]),
            updated: int(&r[7]),
        })
        .collect())
}

/// Milliseconds as the RFC 3339 time the index keeps
fn at(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_default()
}

/// The text of a tool's returned content: its text parts, joined
fn content_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// A message's token counts as the index keeps them (`Usage`): OpenCode's
/// `input` leaves out what the cache served and what it wrote, and its
/// `output` leaves out the reasoning (a response with more reasoning than
/// output is recorded); the index counts both inside, as for Claude
fn usage(tokens: &Value) -> Usage {
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let cached = n(&tokens["cache"]["read"]);
    let cache_write = n(&tokens["cache"]["write"]);
    let reasoning = n(&tokens["reasoning"]);
    Usage {
        input: n(&tokens["input"]) + cached + cache_write,
        cached,
        cache_write,
        output: n(&tokens["output"]) + reasoning,
        reasoning,
    }
}

impl Indexed {
    /// A new entry for one of the store's sessions
    pub(super) fn opencode(key: &Path, id: &str) -> Self {
        let mut item = Self::new(key, PROVIDER);
        item.session.id = id.into();
        item
    }

    /// Reads what is new of the session `row` names. `cache` is the index's
    /// own database, which holds a parked entry's checkpoint. True when
    /// anything changed.
    pub(super) fn read_opencode(&mut self, key: &Path, store: &mut Database, row: &Row, cache: Option<&mut Database>, reloads: &mut u64) -> Result<bool, String> {
        if self.parser_version != PARSER_VERSION {
            *self = Self::opencode(key, &row.id);
            self.reset = true;
        }
        if self.caught_up && self.identity == row.fingerprint {
            return Ok(false);
        }
        // Fewer messages before the next one to read than were read (a
        // revert deleted some): the session is read again from its start.
        // A message changed in place is not seen; none is read before it is
        // complete (`open`)
        let before = store.rows(
            "SELECT COUNT(*) FROM session_message WHERE session_id=?1 AND seq<?2",
            &[&row.id, &self.offset.to_string()],
        )?;
        let counted = before.first().and_then(|r| r.first()).map(|n| int(n)).unwrap_or(0);
        if counted != self.observed_size {
            *self = Self::opencode(key, &row.id);
            self.reset = true;
        } else if self.parked {
            let db = cache.ok_or("Missing session database")?;
            let rows = db.rows("SELECT checkpoint FROM files WHERE path=?1", &[key.to_string_lossy().as_ref()])?;
            let checkpoint = rows.first().ok_or("Missing checkpoint")?;
            *self = serde_json::from_str(&checkpoint[0]).map_err(|e| format!("Read index checkpoint: {e}"))?;
            *reloads += 1;
        }
        self.describe(row);
        let messages = store.rows(
            "SELECT id, seq, type, time_created, data FROM session_message WHERE session_id=?1 AND seq>=?2 ORDER BY seq",
            &[&row.id, &self.offset.to_string()],
        )?;
        let parts = store.rows(
            "SELECT p.message_id, p.type, COALESCE(p.call_id,''), p.data FROM session_part p JOIN session_message m ON m.id=p.message_id
             WHERE p.session_id=?1 AND m.seq>=?2 ORDER BY m.seq, p.ordinal",
            &[&row.id, &self.offset.to_string()],
        )?;
        let messages = messages
            .into_iter()
            .map(|m| <[String; 5]>::try_from(m).map_err(|_| "Unexpected message row"))
            .collect::<Result<Vec<_>, _>>()?;
        let values: Vec<Value> = messages.iter().map(|m| serde_json::from_str(&m[4]).unwrap_or(Value::Null)).collect();
        // The last complete response: a message still open before it was
        // left so (OpenCode stopped during it) and is read as it stands
        let answered = messages.iter().zip(&values).rposition(|(m, d)| m[2] == "assistant" && !open(&m[2], d));
        for (i, [id, seq, kind, created, _]) in messages.iter().enumerate() {
            let data = &values[i];
            // A response or compaction still being written is read once it is complete
            if open(kind, data) && answered.is_none_or(|last| last < i) {
                break;
            }
            let when = at(data["time"]["created"].as_u64().unwrap_or_else(|| int(created)));
            let own: Vec<_> = parts.iter().filter(|p| p.first() == Some(id)).collect();
            self.message(id, kind, &when, data, &own);
            self.offset = int(seq) + 1;
            self.observed_size += 1;
            self.session.updated = when;
        }
        self.identity = row.fingerprint.clone();
        self.caught_up = true;
        Ok(true)
    }

    /// What `session_v2` says of the session
    fn describe(&mut self, row: &Row) {
        let s = &mut self.session;
        s.id = row.id.clone();
        s.parent_id = Some(row.parent.clone()).filter(|p| !p.is_empty());
        s.forked_from = Some(row.fork.clone()).filter(|p| !p.is_empty());
        s.origin = if s.parent_id.is_some() { "subagent" } else { "human" }.into();
        if !row.directory.is_empty() {
            s.cwd = row.directory.clone();
            s.directories.insert(row.directory.clone());
        }
        // OpenCode's own title, once it wrote one; until then the person's first words
        if !row.title.is_empty() {
            s.title = row.title.chars().take(220).collect();
        }
        if s.model.is_empty() {
            s.model = row.model.clone();
        }
        s.started = at(row.created);
        if s.updated.is_empty() {
            s.updated = at(row.updated);
        }
        s.modified = row.updated;
        self.modified = row.updated;
    }

    fn message(&mut self, id: &str, kind: &str, when: &str, data: &Value, parts: &[&Vec<String>]) {
        match kind {
            "user" => {
                let text = data["text"].as_str().unwrap_or("").to_string();
                self.session.title_from(&text);
                self.session.event(when, "user", text, None);
                self.session.status = "working".into();
            }
            "assistant" => {
                let model = data["model"]["id"].as_str().unwrap_or("").to_string();
                if !model.is_empty() {
                    self.session.model = model.clone();
                }
                self.session.turn_id = id.into();
                let used = usage(&data["tokens"]);
                // The input side of a response is the context it was sent
                let input = used.input;
                self.session.context.response(input);
                // A row read again while it streams counts once
                if self.usage(id.into(), used, model) {
                    self.session.context.counted(input);
                }
                for part in parts {
                    let [_, kind, call, part] = [&part[0], &part[1], &part[2], &part[3]];
                    let part: Value = serde_json::from_str(part).unwrap_or(Value::Null);
                    match kind.as_str() {
                        "text" => self.session.event(when, "assistant", part["text"].as_str().unwrap_or("").into(), None),
                        "tool" => self.tool(when, call, &part),
                        _ => {}
                    }
                }
                self.session.status = if data["finish"] == "tool-calls" { "working" } else { "idle" }.into();
            }
            // OpenCode summed up the conversation and goes on from the
            // summary. Writing it was a model call of its own: its tokens
            // count, but its input is not the conversation's context
            "compaction" => {
                let model = data["model"]["id"].as_str().unwrap_or("").to_string();
                if data["tokens"].is_object() {
                    self.usage(id.into(), usage(&data["tokens"]), model);
                }
                let ctx = &mut self.session.context;
                ctx.compacted();
                ctx.after_compaction = true;
                self.session.event(when, "memory", data["summary"].as_str().unwrap_or("").into(), None);
            }
            "idle" => self.session.status = "idle".into(),
            _ => {}
        }
    }

    /// A tool's call and, once it finished, what it returned
    fn tool(&mut self, when: &str, call: &str, part: &Value) {
        let name = part["name"].as_str().unwrap_or("").to_string();
        if name.is_empty() {
            return;
        }
        let call = if call.is_empty() { part["id"].as_str().unwrap_or("") } else { call };
        let state = &part["state"];
        *self.session.tools.entry(name.clone()).or_default() += 1;
        let input = &state["input"];
        let skill = (name == "skill").then(|| input["name"].as_str().or(input["skill"].as_str())).flatten().map(str::to_owned);
        let fact = ToolFact {
            call_id: call.into(),
            skill_observation: skill.as_ref().map(|_| "explicit_invocation".into()),
            skill,
            ..ToolFact::default()
        };
        self.called(call, &name, &fact);
        self.session.tool_event(when, "tool", input.to_string(), Some(name), fact);
        let (text, error) = match state["status"].as_str() {
            Some("completed") => (content_text(&state["content"]), false),
            Some("error") => (state["error"]["message"].as_str().unwrap_or("").to_string(), true),
            // Interrupted before it returned anything the index can tell
            _ => return,
        };
        self.returned(call, text.len());
        let fact = ToolFact {
            call_id: call.into(),
            explicit_error: Some(error),
            exit_code: state["metadata"]["exit"].as_i64(),
            ..ToolFact::default()
        };
        self.session.tool_event(when, "result", text, None, fact);
    }
}

/// A test store with OpenCode's tables as 2.4.5 makes them (the columns the
/// reader asks for)
#[cfg(test)]
pub fn test_store(path: &Path) -> Database {
    let mut db = Database::open(path, false, false).unwrap();
    db.batch(
        "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, parent_id TEXT, fork_session_id TEXT,
            slug TEXT NOT NULL, directory TEXT NOT NULL, title TEXT, version TEXT NOT NULL, model TEXT, agent TEXT,
            time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL);
         CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL,
            time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
         CREATE TABLE session_part (message_id TEXT NOT NULL, session_id TEXT NOT NULL, ordinal INTEGER NOT NULL, type TEXT NOT NULL,
            call_id TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL,
            PRIMARY KEY(message_id, ordinal));",
    )
    .unwrap();
    db
}

#[cfg(test)]
mod tests {
    use super::super::Index;
    use super::*;
    use serde_json::json;

    const S: &str = "ses_dad6d8579ffegCfNJF1f66m2SO";

    fn session(db: &mut Database, id: &str, parent: Option<&str>, dir: &str, updated: u64) {
        db.execute(
            "INSERT OR REPLACE INTO session_v2 VALUES(?1,'p',?2,NULL,'slug',?3,'',?4,'{\"id\":\"big-pickle\",\"providerID\":\"opencode\"}','build',1796681661064,?5)",
            &[id, parent.unwrap_or(""), dir, "2.4.5", &updated.to_string()],
        )
        .unwrap();
        if parent.is_none() {
            db.execute("UPDATE session_v2 SET parent_id=NULL WHERE id=?1", &[id]).unwrap();
        }
    }

    fn message(db: &mut Database, session: &str, id: &str, seq: u64, kind: &str, data: Value) {
        db.execute(
            "INSERT OR REPLACE INTO session_message VALUES(?1,?2,?3,?4,?5,?5,?6)",
            &[id, session, kind, &seq.to_string(), &(1796681661064 + seq).to_string(), &data.to_string()],
        )
        .unwrap();
    }

    fn part(db: &mut Database, session: &str, message: &str, ordinal: u64, kind: &str, call: &str, data: Value) {
        db.execute(
            "INSERT OR REPLACE INTO session_part VALUES(?1,?2,?3,?4,NULLIF(?5,''),0,0,?6)",
            &[message, session, &ordinal.to_string(), kind, call, &data.to_string()],
        )
        .unwrap();
    }

    fn reply(input: u64, cached: u64, output: u64, reasoning: u64, finish: &str) -> Value {
        json!({"time": {"created": 1796681661100u64, "completed": 1796681661200u64}, "model": {"id": "big-pickle", "providerID": "opencode"},
            "finish": finish, "cost": 0, "tokens": {"input": input, "output": output, "reasoning": reasoning, "cache": {"read": cached, "write": 0}}})
    }

    fn conversation(db: &mut Database) {
        session(db, S, None, "/work/project", 10);
        message(db, S, "msg_1", 0, "user", json!({"time": {"created": 1796681661064u64}, "text": "Make the usage pane work for OpenCode"}));
        message(db, S, "msg_2", 1, "assistant", reply(10_699, 640, 128, 0, "tool-calls"));
        part(db, S, "msg_2", 0, "text", "", json!({"type": "text", "text": "Reading the pane first."}));
        part(db, S, "msg_2", 1, "tool", "call_1", json!({"type": "tool", "id": "call_1", "name": "read",
            "state": {"status": "completed", "input": {"path": "src/a.ts"}, "content": [{"type": "text", "text": "0123456789"}]}}));
        part(db, S, "msg_2", 2, "tool", "call_2", json!({"type": "tool", "id": "call_2", "name": "shell",
            "state": {"status": "completed", "input": {"command": "ls"}, "content": [{"type": "text", "text": "abc"}], "metadata": {"exit": 2}}}));
        part(db, S, "msg_2", 3, "reasoning", "", json!({"type": "reasoning", "text": "thinking"}));
        message(db, S, "msg_3", 2, "assistant", reply(321, 19_968, 384, 34, "stop"));
    }

    fn scan(index: &mut Index, home: &Path) -> super::super::Snapshot {
        index.scan(home, None)
    }

    #[test]
    fn a_session_of_the_store_is_indexed_with_its_usage_context_and_tools() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        let mut db = test_store(&store_path(home.path()));
        conversation(&mut db);
        let mut index = Index::default();
        let snapshot = scan(&mut index, home.path());
        assert!(snapshot.errors.is_empty(), "{:?}", snapshot.errors);
        let s = index.summary_of(PROVIDER, S).expect("indexed");
        assert_eq!(s.provider, "opencode");
        assert_eq!(s.cwd, "/work/project");
        assert_eq!(s.title, "Make the usage pane work for OpenCode");
        assert_eq!(s.model, "big-pickle");
        assert_eq!(s.origin, "human");
        assert_eq!(s.parent_id, None);
        assert_eq!(s.status, "idle");
        assert!(s.usage_known);
        // Input holds what the cache served; output holds the reasoning
        assert_eq!(s.usage, Usage { input: 10_699 + 640 + 321 + 19_968, cached: 640 + 19_968, cache_write: 0, output: 128 + 384 + 34, reasoning: 34 });
        assert_eq!(s.models["big-pickle"], s.usage);
        assert_eq!((s.context.first, s.context.now, s.context.peak), (11_339, 20_289, 20_289));
        assert_eq!(s.tools.get("read"), Some(&1));
        assert_eq!(s.tools.get("shell"), Some(&1));
        assert_eq!(s.context.tool_bytes.get("read"), Some(&10));
        assert_eq!(s.context.tool_bytes.get("shell"), Some(&3));
        assert_eq!(s.source, key(&store_path(home.path()), S).to_string_lossy());
        let detail = index.detail(PROVIDER, S).unwrap().unwrap();
        let kinds: Vec<_> = detail.events.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["user", "assistant", "tool", "result", "tool", "result"]);
        assert_eq!(detail.events[5].fact.as_ref().unwrap().exit_code, Some(2));
        // The History snapshot and the Live list's pick have it too
        assert!(snapshot.sessions.iter().any(|s| s.provider == "opencode" && s.id == S));
    }

    #[test]
    fn a_response_still_written_waits_and_a_later_read_adds_only_what_is_new() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        let mut db = test_store(&store_path(home.path()));
        conversation(&mut db);
        message(&mut db, S, "msg_4", 3, "user", json!({"text": "And History too"}));
        message(&mut db, S, "msg_5", 4, "assistant", json!({"time": {"created": 1796681661300u64}, "tokens": {"input": 5, "output": 0}}));
        let mut index = Index::default();
        scan(&mut index, home.path());
        let s = index.summary_of(PROVIDER, S).unwrap();
        assert_eq!(s.usage.output, 128 + 384 + 34, "the open response is not counted yet");
        assert_eq!(s.status, "working");
        message(&mut db, S, "msg_5", 4, "assistant", reply(100, 20_000, 7, 0, "stop"));
        session(&mut db, S, None, "/work/project", 11);
        scan(&mut index, home.path());
        let s = index.summary_of(PROVIDER, S).unwrap();
        assert_eq!(s.usage.output, 128 + 384 + 34 + 7);
        assert_eq!(s.usage.input, 10_699 + 640 + 321 + 19_968 + 100 + 20_000);
        assert_eq!(s.status, "idle");
        // A scan that finds nothing new changes nothing
        let again = index.generation;
        scan(&mut index, home.path());
        assert_eq!(index.generation, again);
    }

    #[test]
    fn a_revert_reads_the_session_again_and_compactions_count() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        let mut db = test_store(&store_path(home.path()));
        conversation(&mut db);
        let mut index = Index::default();
        scan(&mut index, home.path());
        db.execute("DELETE FROM session_message WHERE id='msg_3'", &[]).unwrap();
        // A compaction being written waits for its summary and tokens
        message(&mut db, S, "msg_6", 3, "compaction", json!({"model": {"id": "big-pickle"}}));
        db.execute("UPDATE session_message SET data=json_set(data,'$.status','running') WHERE id='msg_6'", &[]).unwrap();
        session(&mut db, S, None, "/work/project", 12);
        scan(&mut index, home.path());
        let s = index.summary_of(PROVIDER, S).unwrap();
        assert_eq!(s.usage.output, 128, "the reverted reply is gone");
        assert_eq!(s.context.compactions, 0, "not done yet");
        message(&mut db, S, "msg_6", 3, "compaction", json!({"summary": "## Objective", "status": "completed", "model": {"id": "big-pickle"},
            "tokens": {"input": 21_418, "output": 1_006, "reasoning": 0, "cache": {"read": 0, "write": 0}}}));
        session(&mut db, S, None, "/work/project", 13);
        scan(&mut index, home.path());
        let s = index.summary_of(PROVIDER, S).unwrap();
        assert_eq!(s.context.compactions, 1);
        // Its tokens count; its input is not the conversation's context
        assert_eq!(s.usage.output, 128 + 1_006);
        assert_eq!(s.context.now, 11_339);
        let detail = index.detail(PROVIDER, S).unwrap().unwrap();
        assert_eq!(detail.events.back().map(|e| (e.kind.as_str(), e.text.as_str())), Some(("memory", "## Objective")));
    }

    #[test]
    fn a_response_left_unfinished_does_not_stop_the_session_for_good() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        let mut db = test_store(&store_path(home.path()));
        conversation(&mut db);
        // OpenCode stopped during a reply; a later reply completed
        message(&mut db, S, "msg_4", 3, "assistant", json!({"time": {"created": 1796681661300u64}, "tokens": {"input": 5, "output": 1}}));
        message(&mut db, S, "msg_5", 4, "user", json!({"text": "Go on"}));
        message(&mut db, S, "msg_6", 5, "assistant", reply(100, 0, 7, 0, "stop"));
        let mut index = Index::default();
        scan(&mut index, home.path());
        let s = index.summary_of(PROVIDER, S).unwrap();
        assert_eq!(s.usage.output, 128 + 384 + 34 + 1 + 7);
    }

    #[test]
    fn a_store_of_another_layout_has_no_sessions_and_is_no_error() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        let mut db = Database::open(&store_path(home.path()), false, false).unwrap();
        db.batch("CREATE TABLE session (id TEXT PRIMARY KEY); CREATE TABLE message (id TEXT PRIMARY KEY);").unwrap();
        let mut index = Index::default();
        let snapshot = scan(&mut index, home.path());
        assert!(snapshot.errors.is_empty(), "{:?}", snapshot.errors);
        assert!(snapshot.sessions.is_empty());
    }

    #[test]
    fn a_child_session_is_a_subagent_and_a_gone_store_prunes_its_sessions() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        let path = store_path(home.path());
        let mut db = test_store(&path);
        conversation(&mut db);
        session(&mut db, "ses_child", Some(S), "/work/project", 5);
        let mut index = Index::default();
        scan(&mut index, home.path());
        let child = index.summary_of(PROVIDER, "ses_child").unwrap();
        assert_eq!((child.origin.as_str(), child.parent_id.as_deref()), ("subagent", Some(S)));
        drop(db);
        std::fs::remove_file(&path).unwrap();
        scan(&mut index, home.path());
        assert!(index.summary_of(PROVIDER, S).is_none());
    }

    #[test]
    fn a_store_that_cannot_be_read_keeps_its_sessions_and_no_transcript() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        let path = store_path(home.path());
        let mut db = test_store(&path);
        conversation(&mut db);
        let mut index = Index::default();
        scan(&mut index, home.path());
        // A transcript beside it, deleted while the store cannot be read
        let transcript = home.path().join(".claude/projects/-work-project/0d9c8a52-6f0e-4d27-9c57-2a1b3c4d5e6f.jsonl");
        std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        std::fs::write(&transcript, format!("{}\n", json!({"type": "user", "cwd": "/work/project", "sessionId": "0d9c8a52-6f0e-4d27-9c57-2a1b3c4d5e6f", "message": {"content": "hello there, index"}}))).unwrap();
        scan(&mut index, home.path());
        assert!(index.summary_of("claude", "0d9c8a52-6f0e-4d27-9c57-2a1b3c4d5e6f").is_some());
        drop(db);
        std::fs::write(&path, vec![7u8; 8192]).unwrap();
        std::fs::remove_file(&transcript).unwrap();
        let snapshot = scan(&mut index, home.path());
        assert!(!snapshot.errors.is_empty());
        assert!(index.summary_of(PROVIDER, S).is_some());
        // The store's error keeps its own sessions only
        assert!(index.summary_of("claude", "0d9c8a52-6f0e-4d27-9c57-2a1b3c4d5e6f").is_none());
    }

    #[test]
    fn a_session_survives_the_index_cache_and_reads_on_from_its_checkpoint() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".local/share/opencode")).unwrap();
        let mut db = test_store(&store_path(home.path()));
        conversation(&mut db);
        let cache = home.path().join("cache/index.sqlite");
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        scan(&mut index, home.path());
        let events = index.analysis_events(PROVIDER, S, 0, 100).unwrap();
        assert_eq!(events.len(), 6);
        drop(index);
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        message(&mut db, S, "msg_4", 3, "user", json!({"text": "One more thing"}));
        session(&mut db, S, None, "/work/project", 13);
        scan(&mut index, home.path());
        let s = index.summary_of(PROVIDER, S).unwrap();
        assert_eq!(s.usage.output, 128 + 384 + 34, "nothing counted twice after the reload");
        assert_eq!(s.event_count, 7);
    }

    #[test]
    fn keys_name_the_store_and_the_session() {
        let k = key(Path::new("/h/.local/share/opencode/opencode.db"), S);
        assert_eq!(k, PathBuf::from(format!("/h/.local/share/opencode/opencode.db#{S}")));
        assert!(is_key(&k));
        assert!(!is_key(Path::new("/h/.claude/projects/p/x.jsonl")));
        assert!(!is_key(Path::new("/h/.claude/projects/a-opencode.db#ses_1/x.jsonl")));
    }
}
