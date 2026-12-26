use super::*;

// Codex v2 inferred exits from stdout and v3 lost pending namespaces.
// Rebuild only the selected transcript, including cached events and parser tail.
pub(super) fn revision_prefix(provider: &str) -> &'static str {
    if provider == "codex" {
        "4-"
    } else {
        "2-"
    }
}

#[derive(Default)]
pub struct Cursor {
    pub before: Option<u64>,
    pub after: Option<u64>,
    pub revision: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    revision: String,
    reset: bool,
    has_older: bool,
    has_newer: bool,
    events: Vec<Preview>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Preview {
    seq: u64,
    at: String,
    kind: String,
    text: String,
    tool: Option<String>,
    truncated: bool,
    fact: Option<Fact>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Fact {
    #[serde(skip_serializing_if = "String::is_empty")]
    namespace: String,
    call_id: String,
    turn_id: String,
    explicit_error: Option<bool>,
    exit_code: Option<i64>,
}

impl From<Event> for Preview {
    fn from(e: Event) -> Self {
        Self {
            seq: e.seq,
            at: e.at,
            kind: e.kind,
            text: e.text,
            tool: e.tool,
            truncated: e.truncated,
            fact: e.fact.map(|f| Fact {
                namespace: f.namespace,
                call_id: f.call_id,
                turn_id: f.turn_id,
                explicit_error: f.explicit_error,
                exit_code: f.exit_code,
            }),
        }
    }
}

impl Index {
    fn unique_source(&self, provider: &str, id: &str) -> Result<Option<PathBuf>, String> {
        let mut matches = self
            .files
            .iter()
            .filter(|(_, i)| i.session.provider == provider && i.session.id == id);
        let path = matches.next().map(|(p, _)| p.clone());
        if matches.next().is_some() {
            return Err("Ambiguous conversation".into());
        }
        Ok(path)
    }

    pub fn live_page(
        &mut self,
        home: &Path,
        provider: &str,
        id: &str,
        cursor: Cursor,
    ) -> Result<Page, String> {
        if cursor.before.is_some() && cursor.after.is_some() {
            return Err("Choose one paging direction".into());
        }
        let root = home.join(match provider {
            "claude" => ".claude/projects",
            "codex" => ".codex/sessions",
            _ => return Err("Unsupported provider".into()),
        });
        if self.unique_source(provider, id)?.is_none() {
            self.scan_where(home, None, |_| false);
        }
        let path = self
            .unique_source(provider, id)?
            .ok_or("Conversation unavailable")?;
        // A parked path may outlive a folder replaced with a symlink.
        let relative = path
            .strip_prefix(&root)
            .map_err(|_| "Outside transcript root")?;
        let mut checked = root;
        for component in relative.components() {
            if !matches!(component, std::path::Component::Normal(_))
                || !fs::symlink_metadata(&checked).is_ok_and(|m| m.is_dir())
            {
                return Err("Transcript directory unavailable".into());
            }
            checked.push(component);
        }
        let item = self.files.get_mut(&path).ok_or("Missing transcript")?;
        // Earlier checkpoints did not validate later Codex metadata.
        if !item
            .session
            .live_revision
            .starts_with(revision_prefix(provider))
        {
            *item = Indexed::new(&path, provider);
            item.reset = true;
        }
        self.counters.bytes_read += item.refresh(
            &path,
            self.database.as_mut(),
            &mut self.counters,
            RefreshSource::Live,
        )?;
        if item.dirty {
            self.checkpoint(&path)?;
            self.counters.checkpoints += 1;
        }
        let item = &self.files[&path];
        if item.session.mixed_ids
            || item.session.id != id
            || item.session.conversation_id.as_deref() != Some(id)
            || item.session.origin == "subagent"
        {
            return Err("Unverified conversation".into());
        }
        let pending = !item.caught_up;
        let revision = item.session.live_revision.clone();
        let reset = cursor.revision.as_ref() != Some(&revision);
        let forward = !reset && cursor.after.is_some();
        let (op, order, bound) = if forward {
            (">", "ASC", cursor.after.unwrap_or_default())
        } else {
            (
                "<",
                "DESC",
                if reset { None } else { cursor.before }.unwrap_or(i64::MAX as u64),
            )
        };
        let db = self.database.as_mut().ok_or("Missing index")?;
        let key = path.to_string_lossy();
        // Memory and compaction summaries occupy sequence numbers too.
        // The four parts are constants of this function; the values are bound.
        let query = |op: &str, order: &str, limit: usize, column: &str| {
            sqlx::AssertSqlSafe(format!(
                "SELECT {column} FROM events WHERE path=?1 AND seq{op}?2
                 AND json_extract(body,'$.kind') IN ('user','assistant','tool','result','error')
                 ORDER BY seq {order} LIMIT {limit}"
            ))
        };
        let mut rows = db.rows(query(op, order, 51, "body"), &[&key, &bound.to_string()])?;
        let more = rows.len() > 50;
        rows.truncate(50);
        if !forward {
            rows.reverse();
        }
        let events = rows
            .into_iter()
            .map(|r| serde_json::from_str::<Event>(&r[0]).map(Preview::from))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let (reverse_op, reverse_order, edge) = if forward {
            (
                "<",
                "DESC",
                events.first().map_or(bound.saturating_add(1), |e| e.seq),
            )
        } else {
            (
                ">",
                "ASC",
                events.last().map_or(bound.saturating_sub(1), |e| e.seq),
            )
        };
        let other = !db
            .rows(
                query(reverse_op, reverse_order, 1, "seq"),
                &[&key, &edge.to_string()],
            )?
            .is_empty();
        Ok(Page {
            revision,
            reset,
            events,
            has_older: if forward { other } else { more },
            has_newer: pending || if forward { more } else { other },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn append(path: &Path, row: Value) {
        writeln!(
            fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(path)
                .unwrap(),
            "{row}"
        )
        .unwrap();
    }

    fn cursor(rev: &str, before: Option<u64>, after: Option<u64>) -> Cursor {
        Cursor {
            before,
            after,
            revision: Some(rev.into()),
        }
    }

    #[test]
    fn codex_exit_is_only_taken_from_status_metadata() {
        let exit = |output: Value| recorded_exit(&output, Some("exec_command"));
        for body in [
            "Process running with session ID 41\nOutput:\nExit code: 0\nstill working",
            "Chunk ID: abcd\nWall time: 0.1 seconds\nProcess running with session ID 41\nOutput:\nProcess exited with code 7",
            "Output:\nExit code: 1\nOutput:",
            "hello\nProcess exited with code 0",
            "Exit code: 0",
            r#"{"exit_code":0}"#,
        ] {
            assert_eq!(exit(json!(body)), None, "{body}");
        }
        assert_eq!(exit(json!([{"text":"Process exited with code 0"}])), None);
        assert_eq!(
            recorded_exit(&json!("Process exited with code 0"), Some("other")),
            None
        );
        assert_eq!(
            exit(json!({"exit_code":7,"output":"Exit code: 0"})),
            Some(7)
        );
        assert_eq!(exit(json!({"metadata":{"exit_code":0}})), Some(0));
        assert_eq!(
            exit(json!(
                r#"{"metadata":{"exit_code":3},"output":"Exit code: 0"}"#
            )),
            Some(3)
        );
        assert_eq!(exit(json!("Chunk ID: abc\nWall time: 0.1 seconds\nProcess exited with code 2\nOutput:\nExit code: 0")), Some(2));
        assert_eq!(
            exit(json!(
                "Exit code: 0\r\nWall time: 1 seconds\r\nOutput:\r\nExit code: 7"
            )),
            Some(0)
        );
    }

    #[test]
    fn codex_live_replaces_cached_stdout_status_and_keeps_real_failures() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let path = home.join(".codex/sessions/log.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        append(
            &path,
            json!({"type":"session_meta","payload":{"id":"a","cwd":"/repo"}}),
        );
        for (call, output) in [
            (
                "running",
                json!("Process running with session ID 41\nOutput:\nExit code: 0\nstill working"),
            ),
            (
                "failed",
                json!("Process exited with code 9\nOutput:\nExit code: 0"),
            ),
            ("denied", json!({"isError":true,"output":"denied"})),
        ] {
            append(
                &path,
                json!({"type":"response_item","payload":{"type":"function_call","call_id":call,"name":"exec_command","arguments":"{}"}}),
            );
            append(
                &path,
                json!({"type":"response_item","payload":{"type":"function_call_output","call_id":call,"output":output}}),
            );
        }
        let cache = home.join("index.sqlite");
        let open = || {
            let mut index = Index::default();
            index.open_cache(&cache).unwrap();
            index
        };
        let mut i = open();
        i.scan(home, None);
        i.database.as_mut().unwrap().batch(
            "UPDATE files SET checkpoint=json_set(checkpoint,'$.session.liveRevision','2-old');
             UPDATE events SET body=json_set(body,'$.fact.exitCode',0,'$.fact.explicitError',json('false')) WHERE seq=2;"
        ).unwrap();
        drop(i);
        let mut i = open();
        assert_eq!(
            i.analysis_events("codex", "a", 0, 6).unwrap()[1]
                .fact
                .as_ref()
                .unwrap()
                .exit_code,
            Some(0)
        );
        let page = i
            .live_page(home, "codex", "a", cursor("2-old", None, Some(6)))
            .unwrap();
        assert!(page.reset);
        let running = page.events[1].fact.as_ref().unwrap();
        assert_eq!((running.exit_code, running.explicit_error), (None, None));
        let failed = page.events[3].fact.as_ref().unwrap();
        assert_eq!(
            (failed.exit_code, failed.explicit_error),
            (Some(9), Some(true))
        );
        assert_eq!(
            page.events[5].fact.as_ref().unwrap().explicit_error,
            Some(true)
        );
        drop(i);
        let mut i = open();
        let next = i
            .live_page(home, "codex", "a", cursor(&page.revision, None, Some(0)))
            .unwrap();
        assert!(!next.reset);
        assert_eq!(next.events[1].fact.as_ref().unwrap().exit_code, None);
        assert_eq!(i.counters.bytes_read, 0);
    }

    #[test]
    fn codex_parallel_namespaces_survive_reopen_and_replace_v3_failures() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let path = home.join(".codex/sessions/log.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        append(
            &path,
            json!({"type":"session_meta","payload":{"id":"a","cwd":"/repo"}}),
        );
        let call = |id: &str, namespace: &str, name: &str| {
            append(
                &path,
                json!({"type":"response_item","payload":{
                    "type":"function_call","call_id":id,"namespace":namespace,
                    "name":name,"arguments":r#"{"cmd":"sample"}"#
                }}),
            );
        };
        let reply = |id: &str, output: Value| {
            append(
                &path,
                json!({"type":"response_item","payload":{
                    "type":"function_call_output","call_id":id,"output":output
                }}),
            );
        };
        let document = json!("Process exited with code 7\nOutput:\nexample status from a document");
        call("old", "other", "exec_command");
        reply("old", document.clone());
        call("native", "functions", "exec_command");
        call("foreign", "other", "exec_command");
        call("shell", "", "shell_command");
        call("denied", "other", "exec_command");
        call("structured", "other", "exec_command");
        call("serialized", "other", "exec_command");
        call("ambiguous", "other", "exec_command");
        call("ambiguous", "functions", "exec_command");
        let open = || {
            let mut index = Index::default();
            index.open_cache(&home.join("index.sqlite")).unwrap();
            index
        };
        let mut i = open();
        i.scan(home, None);
        // v3 stored only the bare name in calls and misclassified the first reply.
        i.database.as_mut().unwrap().batch(
            "UPDATE files SET checkpoint=json_set(json_remove(checkpoint,'$.codex_status_calls'),'$.session.liveRevision','3-old');
             UPDATE events SET body=json_set(body,'$.fact.exitCode',7,'$.fact.explicitError',json('true')) WHERE seq=2;"
        ).unwrap();
        drop(i);
        let mut i = open();
        let repaired = i
            .live_page(home, "codex", "a", cursor("3-old", None, Some(10)))
            .unwrap();
        assert!(repaired.reset);
        let old = repaired.events[1].fact.as_ref().unwrap();
        assert_eq!((old.exit_code, old.explicit_error), (None, None));
        drop(i);

        reply("ambiguous", document.clone());
        reply(
            "serialized",
            json!(r#"{"output":"example","metadata":{"exit_code":9}}"#),
        );
        reply("structured", json!({"exit_code":8,"output":"failure"}));
        reply("denied", json!({"isError":true,"output":"denied"}));
        reply(
            "shell",
            json!("Exit code: 0\nWall time: 1 seconds\nOutput:\nok"),
        );
        reply("foreign", document.clone());
        reply("native", document);
        let revision = &repaired.revision;
        for _ in 0..2 {
            let mut i = open();
            let page = i
                .live_page(home, "codex", "a", cursor(revision, None, Some(10)))
                .unwrap();
            assert!(!page.reset);
            let facts: Vec<_> = page
                .events
                .iter()
                .map(|event| {
                    let f = event.fact.as_ref().unwrap();
                    (f.call_id.as_str(), f.exit_code, f.explicit_error)
                })
                .collect();
            assert_eq!(
                facts,
                [
                    ("ambiguous", None, None),
                    ("serialized", None, None),
                    ("structured", Some(8), Some(true)),
                    ("denied", None, Some(true)),
                    ("shell", Some(0), Some(false)),
                    ("foreign", None, None),
                    ("native", Some(7), Some(true)),
                ]
            );
        }
    }

    #[test]
    fn activity_previews_keep_provider_inputs_and_results_as_data() {
        for provider in ["claude", "codex"] {
            let tmp = tempfile::tempdir().unwrap();
            let home = tmp.path();
            let path = home.join(if provider == "claude" {
                ".claude/projects/project/a.jsonl"
            } else {
                ".codex/sessions/log.jsonl"
            });
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let hostile = "<img src=file:///secret>\r\x1b[31mfailed";
            let patch = "*** Begin Patch\n*** Add File: ../file\n+<script>\n*** End Patch";
            if provider == "claude" {
                append(
                    &path,
                    json!({"sessionId":"a","type":"assistant","message":{"id":"m","content":[
                        {"type":"tool_use","id":"cmd","name":"Bash","input":{"command":"ls"}},
                        {"type":"tool_use","id":"edit","name":"Edit","input":{"file_path":"../file","old_string":"a","new_string":"<script>"}}
                    ]}}),
                );
                append(
                    &path,
                    json!({"sessionId":"a","type":"user","message":{"content":[
                        {"type":"tool_result","tool_use_id":"cmd","is_error":true,"content":[{"type":"text","text":hostile}]}
                    ]}}),
                );
            } else {
                append(
                    &path,
                    json!({"type":"session_meta","payload":{"id":"a","cwd":"/repo"}}),
                );
                for payload in [
                    json!({"type":"function_call","call_id":"cmd","name":"exec_command","namespace":"functions","arguments":r#"{"cmd":"ls"}"#}),
                    json!({"type":"custom_tool_call","call_id":"edit","name":"apply_patch","input":patch}),
                    json!({"type":"function_call_output","call_id":"cmd","output":hostile}),
                ] {
                    append(&path, json!({"type":"response_item","payload":payload}));
                }
            }
            let mut index = Index::default();
            index.open_cache(&home.join("index.sqlite")).unwrap();
            let page = index
                .live_page(home, provider, "a", Cursor::default())
                .unwrap();
            let events = &serde_json::to_value(page).unwrap()["events"];
            assert_eq!(events[0]["fact"]["callId"], "cmd");
            assert_eq!(events[1]["fact"]["callId"], "edit");
            assert_eq!(events[2]["fact"]["callId"], "cmd");
            assert_eq!(events[2]["text"], hostile);
            if provider == "codex" {
                assert_eq!(events[0]["fact"]["namespace"], "functions");
                assert_eq!(events[1]["text"], patch);
            } else {
                assert_eq!(events[2]["fact"]["explicitError"], true);
                let edit: Value =
                    serde_json::from_str(events[1]["text"].as_str().unwrap()).unwrap();
                assert_eq!(edit["new_string"], "<script>");
            }
        }
    }

    #[test]
    fn codex_accepts_declared_parent_but_never_an_unrelated_transcript() {
        for parent in [None, Some("parent")] {
            let tmp = tempfile::tempdir().unwrap();
            let home = tmp.path();
            let path = home.join(".codex/sessions/log.jsonl");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let meta = |id| json!({"type":"session_meta","payload":{"id":id,"cwd":"/repo"}});
            let mut first = meta("a");
            first["payload"]["forked_from_id"] = json!(parent);
            append(&path, first);
            if let Some(id) = parent {
                append(&path, meta(id));
            }
            append(
                &path,
                json!({"type":"event_msg","payload":{"type":"user_message","message":"ours"}}),
            );
            let mut i = Index::default();
            let cache = home.join("index.sqlite");
            i.open_cache(&cache).unwrap();
            let read = |i: &mut Index, c| i.live_page(home, "codex", "a", c);
            let page = read(&mut i, Cursor::default()).unwrap();
            assert_eq!(page.events[0].text, "ours");
            append(
                &path,
                json!({"type":"compacted","payload":{"message":"hidden"}}),
            );
            let next = read(&mut i, cursor(&page.revision, None, Some(1))).unwrap();
            assert!(!next.has_newer && next.events.is_empty());
            append(&path, meta("b"));
            append(
                &path,
                json!({"type":"event_msg","payload":{"type":"user_message","message":"other"}}),
            );
            assert!(read(&mut i, cursor(&page.revision, None, Some(1))).is_err());
            drop(i);
            let mut restored = Index::default();
            restored.open_cache(&cache).unwrap();
            assert!(read(&mut restored, Cursor::default()).is_err());
        }
    }

    #[test]
    fn legacy_checkpoint_upgrades_only_once_and_counts_unicode_scalars() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let path = home.join(".claude/projects/p/a.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for n in [11999, 12000, 12001] {
            append(
                &path,
                json!({"sessionId":"a","type":"assistant","message":{"content":"界".repeat(n)}}),
            );
        }
        append(
            &path,
            json!({"sessionId":"a","type":"assistant","message":{"id":"m","content":[
                {"type":"tool_use","id":"c","name":"Read","input":{}}
            ]}}),
        );
        append(
            &path,
            json!({"sessionId":"a","type":"user","message":{"content":[
                {"type":"tool_result","tool_use_id":"c","is_error":true,"content":"failed"}
            ]}}),
        );
        let mut i = Index::default();
        i.open_cache(&home.join("index.sqlite")).unwrap();
        i.scan(home, None);
        i.files
            .get_mut(&path)
            .unwrap()
            .session
            .live_revision
            .clear();
        let page = i.live_page(home, "claude", "a", Cursor::default()).unwrap();
        assert_eq!(page.events.len(), 5);
        for (e, n) in page.events.iter().zip([11999, 12000, 12001]) {
            assert_eq!(e.truncated, n > 12000);
            assert_eq!(e.text.chars().count(), n.min(12000));
        }
        assert_eq!(page.events[3].fact.as_ref().unwrap().turn_id, "m");
        let failure = page.events[4].fact.as_ref().unwrap();
        assert_eq!(failure.call_id, "c");
        assert_eq!(failure.explicit_error, Some(true));
        let again = i
            .live_page(home, "claude", "a", cursor(&page.revision, None, Some(5)))
            .unwrap();
        assert!(!again.reset && again.events.is_empty());
    }

    #[test]
    fn oversized_record_keeps_the_indexed_prefix_across_retries() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.jsonl");
        for text in ["first", "second"] {
            append(
                &path,
                json!({"type":"user","sessionId":"a","message":{"content":text}}),
            );
        }
        let offset = fs::metadata(&path).unwrap().len();
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(offset + MAX_LINE + 1)
            .unwrap();
        let mut item = Indexed::new(&path, "claude");
        let revision = item.session.live_revision.clone();
        for source in [
            RefreshSource::Discovery,
            RefreshSource::Discovery,
            RefreshSource::Live,
        ] {
            let error = loop {
                match item.refresh(&path, None, &mut ScanCounters::default(), source) {
                    // A scan can yield after a complete record.
                    Ok(bytes) => assert!(bytes > 0),
                    Err(error) => break error,
                }
            };
            assert!(error.contains("16 MiB"));
            assert_eq!(item.offset, offset);
            assert_eq!(item.session.live_revision, revision);
        }
    }

    #[test]
    fn codex_live_detects_same_time_tail_rewrite_beyond_the_prefix() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let path = home.join(".codex/sessions/log.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        append(
            &path,
            json!({"type":"session_meta","payload":{"id":"a","cwd":"/repo","pad":"x".repeat(5000)}}),
        );
        append(
            &path,
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c","output":"before"}}),
        );
        let cache = home.join("index.sqlite");
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        let first = index
            .live_page(home, "codex", "a", Cursor::default())
            .unwrap();
        assert_eq!(first.events[0].text, "before");
        let stamp = fs::metadata(&path).unwrap().modified().unwrap();
        let updated = fs::read_to_string(&path)
            .unwrap()
            .replace("before", "second");
        fs::write(&path, updated).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        let next = index
            .live_page(home, "codex", "a", cursor(&first.revision, None, Some(1)))
            .unwrap();
        assert!(next.reset);
        assert_eq!(next.events.len(), 1);
        assert_eq!(next.events[0].text, "second");
        drop(index);
        let mut reopened = Index::default();
        reopened.open_cache(&cache).unwrap();
        let again = reopened
            .live_page(home, "codex", "a", cursor(&next.revision, None, Some(1)))
            .unwrap();
        assert!(!again.reset && again.events.is_empty());
    }

    #[test]
    fn claude_pages_follow_only_the_selected_file_and_reset_on_replacement() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let path = home.join(".claude/projects/project/a.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let user =
            |n: u64| json!({"type":"user","sessionId":"a","message":{"content":format!("u{n}")}});
        for n in 1..=101 {
            append(&path, user(n));
        }
        let cache = home.join("index.sqlite");
        let read = |i: &mut Index, c| i.live_page(home, "claude", "a", c).unwrap();
        let mut i = Index::default();
        i.open_cache(&cache).unwrap();
        let page = read(&mut i, Cursor::default());
        let rev = page.revision;
        assert!(page.reset && page.has_older && !page.has_newer);
        assert_eq!((page.events.len(), page.events[0].seq), (50, 52));
        drop(i);
        let mut i = Index::default();
        i.open_cache(&cache).unwrap();
        let older = read(&mut i, cursor(&rev, Some(52), None));
        assert!(older.has_older && older.has_newer && !older.reset);
        assert_eq!((older.events[0].seq, older.events[49].seq), (2, 51));
        let oldest = read(&mut i, cursor(&rev, Some(2), None));
        assert_eq!(oldest.events.len(), 1);
        assert!(!oldest.has_older);
        assert!(i
            .live_page(home, "claude", "a", cursor(&rev, Some(1), Some(2)))
            .is_err());
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "{}", user(102)).unwrap();
        assert!(read(&mut i, cursor(&rev, None, Some(101)))
            .events
            .is_empty());
        writeln!(file).unwrap();
        for n in 103..=402 {
            append(&path, user(n));
        }
        let mut last = 101;
        loop {
            let page = read(&mut i, cursor(&rev, None, Some(last)));
            assert!(!page.reset);
            for e in page.events {
                last += 1;
                assert_eq!(e.seq, last);
            }
            if !page.has_newer {
                break;
            }
        }
        assert_eq!(last, 402);
        let reloads = i.counters.reloads;
        assert!(read(&mut i, cursor(&rev, None, Some(last)))
            .events
            .is_empty());
        assert_eq!((i.counters.reloads, i.counters.walks), (reloads, 0));
        drop(file);
        fs::write(&path, format!("{}\n", user(999))).unwrap();
        let fresh = read(&mut i, cursor(&rev, None, Some(last)));
        assert!(fresh.reset && !fresh.has_older);
        assert_eq!(fresh.events[0].text, "u999");
        let stamp = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, format!("{}\n", user(888))).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), stamp);
        // An unchanged metadata scan skips even a mismatched anchor.
        i.scan(home, None);
        assert_eq!(i.files[&path].session.live_revision, fresh.revision);
        let next = read(&mut i, cursor(&fresh.revision, None, Some(1)));
        assert!(next.reset);
        assert_eq!(next.events[0].text, "u888");

        // Discovery must verify the old prefix before indexing an apparent append.
        fs::write(&path, format!("{}\n{}\n", user(777), user(666))).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        i.scan(home, None);
        let grown = read(&mut i, cursor(&next.revision, None, Some(1)));
        assert!(grown.reset);
        assert_eq!(
            grown
                .events
                .iter()
                .map(|e| e.text.as_str())
                .collect::<Vec<_>>(),
            ["u777", "u666"]
        );
        append(
            &path,
            json!({"type":"user","sessionId":"b","message":{"content":"other"}}),
        );
        assert!(i.live_page(home, "claude", "a", Cursor::default()).is_err());
        assert!(i.live_page(home, "claude", "b", Cursor::default()).is_err());
    }

    #[test]
    fn codex_parallel_calls_and_errors_are_scoped_by_provider_and_unique_source() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let path = home.join(".codex/sessions/log.jsonl");
        let other = home.join(".claude/projects/p/a.jsonl");
        for p in [&path, &other] {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
        }
        append(
            &other,
            json!({"type":"user","sessionId":"a","message":{"content":"unrelated"}}),
        );
        append(
            &path,
            json!({"type":"session_meta","payload":{"id":"a","cwd":"/repo"}}),
        );
        let mut i = Index::default();
        i.open_cache(&home.join("index.sqlite")).unwrap();
        let read = |i: &mut Index, c| i.live_page(home, "codex", "a", c);
        let empty = read(&mut i, Cursor::default()).unwrap();
        assert!(empty.events.is_empty());
        append(
            &path,
            json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"turn"}}),
        );
        for call in ["x", "y"] {
            append(
                &path,
                json!({"type":"response_item","payload":{"type":"function_call","call_id":call,"name":"exec_command","arguments":"{}"}}),
            );
        }
        for (call, code) in [("y", 1), ("x", 0)] {
            append(
                &path,
                json!({"type":"response_item","payload":{"type":"function_call_output","call_id":call,"output":format!("Process exited with code {code}\n{}","界".repeat(12001))}}),
            );
        }
        append(
            &path,
            json!({"type":"event_msg","payload":{"type":"error","message":"failed"}}),
        );
        let page = read(&mut i, cursor(&empty.revision, None, Some(0))).unwrap();
        assert_eq!(page.events.len(), 5);
        let wire = serde_json::to_value(page).unwrap();
        let events = &wire["events"];
        assert_eq!(events[0]["fact"]["turnId"], "turn");
        assert_eq!(
            events[2]["fact"],
            json!({"callId":"y","turnId":"turn","explicitError":true,"exitCode":1})
        );
        assert_eq!(events[2]["truncated"], true);
        assert_eq!(events[3]["fact"]["explicitError"], false);
        assert_eq!(events[4]["kind"], "error");
        fs::copy(&path, path.with_file_name("duplicate.jsonl")).unwrap();
        i.scan(home, None);
        assert!(read(&mut i, Cursor::default()).is_err());
    }
}
