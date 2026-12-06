//! Local transcript index. No credential/config files, symlinks, or transcript writes.
use crate::session_db::Database;
use crate::transcripts::{qwen_chat_id, qwen_person, Records};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
/// Stays 8 through MCR-287: Qwen Code chats are first indexed by this
/// branch, so no stored index holds a Qwen session whose figures a re-read
/// would fix; Claude Code's and Codex's parsing is unchanged. Raising it
/// would re-read every user's whole history once for no gain
pub const PARSER_VERSION: u32 = 8;
pub fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

const MAX_LINE: u64 = 16 * 1024 * 1024;
const MAX_EVENTS: usize = 300;
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input: u64,
    pub cached: u64,
    pub cache_write: u64,
    pub output: u64,
    pub reasoning: u64,
}
impl Usage {
    fn from(v: &Value, records: Records) -> Self {
        let n = |k: &str| v[k].as_u64().unwrap_or(0);
        // Qwen Code (MCR-287): the prompt count is the whole input side (the
        // cached count is part of it), the candidates count the whole output
        // side (the thoughts count is part of it): neither part is added again
        if records == Records::Qwen {
            return Self {
                input: n("promptTokenCount"),
                cached: n("cachedContentTokenCount"),
                cache_write: 0,
                output: n("candidatesTokenCount"),
                reasoning: n("thoughtsTokenCount"),
            };
        }
        let claude = records == Records::Claude;
        let cached = n(if claude {
            "cache_read_input_tokens"
        } else {
            "cached_input_tokens"
        });
        let cache_write = n(if claude {
            "cache_creation_input_tokens"
        } else {
            "cache_write_input_tokens"
        });
        Self {
            input: n("input_tokens") + if claude { cached + cache_write } else { 0 },
            cached,
            cache_write,
            output: n("output_tokens"),
            reasoning: if claude {
                v["output_tokens_details"]["thinking_tokens"]
                    .as_u64()
                    .unwrap_or(0)
            } else {
                n("reasoning_output_tokens")
            },
        }
    }
    fn add(&mut self, v: &Self) {
        self.input += v.input;
        self.cached += v.cached;
        self.cache_write += v.cache_write;
        self.output += v.output;
        self.reasoning += v.reasoning;
    }
    fn delta(&self, old: &Self) -> Self {
        Self {
            input: self.input.saturating_sub(old.input),
            cached: self.cached.saturating_sub(old.cached),
            cache_write: self.cache_write.saturating_sub(old.cache_write),
            output: self.output.saturating_sub(old.output),
            reasoning: self.reasoning.saturating_sub(old.reasoning),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub seq: u64,
    pub at: String,
    pub kind: String,
    pub text: String,
    pub tool: Option<String>,
    #[serde(default)]
    pub fact: Option<ToolFact>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolFact {
    pub call_id: String,
    pub turn_id: String,
    pub model: String,
    pub namespace: String,
    pub content_hash: String,
    pub bytes: usize,
    pub explicit_error: Option<bool>,
    pub exit_code: Option<i64>,
    pub source_offset: u64,
    pub skill: Option<String>,
    pub skill_observation: Option<String>,
    pub wrapper_references: Vec<String>,
}
/// What a session's context holds, as far as the transcript records it.
/// Token counts are the model's own; `tool_bytes` is the size of what tools
/// returned, which is not a token count.
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Context {
    /// Input side of the latest model response: the context as it stands
    pub now: u64,
    /// Input side of the first response: prompt, tool definitions and skills before any work
    pub first: u64,
    pub peak: u64,
    /// The model's context window, when the agent records it (Codex)
    pub window: u64,
    pub compactions: u64,
    /// Bytes returned per tool
    pub tool_bytes: BTreeMap<String, u64>,
    /// Explicit skill invocations
    pub skills: BTreeMap<String, u64>,
    /// Lifetime in seconds of the prompt cache the agent last wrote (Claude
    /// records 5 minutes or 1 hour per response); 0 when the transcript does not say
    pub cache_ttl: u64,
    /// When the latest response of the main conversation was recorded (ms):
    /// every request refreshes the cache, so it lives until this plus the lifetime
    pub cache_at: u64,
    /// When the latest request of the main conversation was sent (ms): a prompt or a tool result
    pub request_at: u64,
    /// Requests sent after the cache had expired
    pub cold_wakeups: u64,
    /// Input of those requests that was not served from the cache
    pub cold_tokens: u64,
    /// A compaction came after the latest response: the next request has a
    /// new prompt, so the cache not serving it says nothing about a pause
    pub after_compaction: bool,
}
/// Codex records no cache lifetime: a response this long after the one before
/// that the cache did not serve is taken for a cold wakeup. Shorter gaps are
/// not, a miss there has other causes.
const CODEX_PAUSE_MS: u64 = 5 * 60 * 1000;
/// An RFC3339 timestamp in milliseconds; 0 when it is missing or malformed.
fn millis(at: &str) -> u64 {
    chrono::DateTime::parse_from_rfc3339(at).map(|d| d.timestamp_millis().max(0) as u64).unwrap_or(0)
}
impl Context {
    /// A response of the main conversation, recorded at `at`, whose request
    /// wrote a cache living `ttl` seconds (0: none written), read `cached`
    /// input tokens from the cache and `uncached` at more than the cached
    /// price. A late request counts as a cold wakeup only when the response
    /// confirms it: recorded times can be a little off, and a request just
    /// past the lifetime is sometimes still served. Rows repeating a response
    /// change nothing: their request is not newer than the response before.
    fn cache_response(&mut self, at: u64, ttl: u64, cached: u64, uncached: u64) {
        if at == 0 {
            return;
        }
        let sent = if self.request_at > self.cache_at { self.request_at } else { at };
        let late = self.cache_at > 0 && self.cache_ttl > 0 && sent.saturating_sub(self.cache_at) > self.cache_ttl * 1000;
        if late && uncached > cached {
            self.cold_wakeups += 1;
            self.cold_tokens += uncached;
        }
        if ttl > 0 {
            self.cache_ttl = ttl;
        }
        self.cache_at = self.cache_at.max(at);
    }
    /// A Codex response recorded at `at`: the transcript has no cache lifetime
    /// and no request time, so a cold wakeup is a response after a pause (or a
    /// long tool run) whose input mostly missed the cache.
    fn paused_response(&mut self, at: u64, cached: u64, uncached: u64) {
        if at == 0 {
            return;
        }
        let late = self.cache_at > 0 && at.saturating_sub(self.cache_at) > CODEX_PAUSE_MS;
        if late && uncached > cached && !self.after_compaction {
            self.cold_wakeups += 1;
            self.cold_tokens += uncached;
        }
        self.after_compaction = false;
        self.cache_at = self.cache_at.max(at);
    }
    fn response(&mut self, input: u64) {
        if input == 0 {
            return;
        }
        self.now = input;
        self.peak = self.peak.max(input);
        if self.first == 0 {
            self.first = input;
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub provider: String,
    pub parent_id: Option<String>,
    pub forked_from: Option<String>,
    pub origin: String,
    pub directories: BTreeSet<String>,
    pub name: String,
    pub cwd: String,
    pub title: String,
    pub model: String,
    pub effort: String,
    pub started: String,
    pub updated: String,
    pub modified: u64,
    pub status: String,
    pub usage: Usage,
    pub usage_known: bool,
    pub models: BTreeMap<String, Usage>,
    pub tools: BTreeMap<String, u64>,
    pub tickets: BTreeSet<String>,
    pub memory_refs: BTreeSet<String>,
    #[serde(default)]
    pub skill_observations: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    pub context: Context,
    #[serde(default)]
    pub events: VecDeque<Event>,
    #[serde(skip)]
    pending_events: Vec<Event>,
    pub event_count: u64,
    pub malformed_lines: u64,
    pub source: String,
    pub turn_id: String,
}
impl Session {
    fn summary(&self) -> Self {
        Self {
            id: self.id.clone(),
            provider: self.provider.clone(),
            parent_id: self.parent_id.clone(),
            forked_from: self.forked_from.clone(),
            origin: self.origin.clone(),
            directories: self.directories.clone(),
            name: self.name.clone(),
            cwd: self.cwd.clone(),
            title: self.title.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            started: self.started.clone(),
            updated: self.updated.clone(),
            modified: self.modified,
            status: self.status.clone(),
            usage: self.usage.clone(),
            usage_known: self.usage_known,
            models: self.models.clone(),
            tools: self.tools.clone(),
            tickets: self.tickets.clone(),
            memory_refs: self.memory_refs.clone(),
            skill_observations: self.skill_observations.clone(),
            context: self.context.clone(),
            events: VecDeque::new(),
            pending_events: Vec::new(),
            event_count: self.event_count,
            malformed_lines: self.malformed_lines,
            source: self.source.clone(),
            turn_id: self.turn_id.clone(),
        }
    }

    fn title_from(&mut self, text: &str) {
        let text = text.trim();
        if self.title.is_empty()
            && text.len() >= 12
            && !text.starts_with('<')
            && !text.starts_with("[SYSTEM")
            // A notice the harness typed is not what the session is about
            && !text.starts_with("[Agent MCR]")
            && !text.starts_with("Another Claude session")
            && !text.starts_with("The coordinator sent")
        {
            self.title = text.chars().take(220).collect();
        }
    }
    fn event(&mut self, at: &str, kind: &str, text: String, tool: Option<String>) {
        if text.is_empty()
            || self
                .events
                .back()
                .is_some_and(|e| e.kind == kind && e.text == text && e.tool == tool)
        {
            return;
        }
        self.references(&text, &tool);
        self.event_count += 1;
        if self.events.len() == MAX_EVENTS {
            self.events.pop_front();
        }
        let event = Event {
            seq: self.event_count,
            at: at.into(),
            kind: kind.into(),
            text: text.chars().take(12000).collect(),
            tool,
            fact: None,
        };
        self.pending_events.push(event.clone());
        self.events.push_back(event);
    }
    fn references(&mut self, text: &str, tool: &Option<String>) {
        for word in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
            if let Some((project, number)) = word.split_once('-') {
                if ![
                    "UTF", "SHA", "HTTP", "DNS", "ISO", "GPT", "RFC", "TLS", "SSL",
                ]
                .contains(&project)
                    && (2..=12).contains(&project.len())
                    && project.bytes().all(|b| b.is_ascii_uppercase())
                    && !number.is_empty()
                    && number.len() <= 8
                    && number.bytes().all(|b| b.is_ascii_digit())
                {
                    self.tickets.insert(word.to_string());
                }
            }
        }
        if tool
            .as_ref()
            .is_some_and(|s| s.contains("memory") || s.contains("teob"))
        {
            self.memory_refs.insert(tool.clone().unwrap());
        }
    }
    fn tool_event(
        &mut self,
        at: &str,
        kind: &str,
        text: String,
        tool: Option<String>,
        mut fact: ToolFact,
    ) {
        if let (Some(skill), Some(observation)) = (&fact.skill, &fact.skill_observation) {
            self.skill_observations
                .entry(skill.clone())
                .or_default()
                .insert(observation.clone());
        }
        self.references(&text, &tool);
        fact.bytes = text.len();
        fact.content_hash = digest(&text);
        fact.model = self.model.clone();
        if fact.turn_id.is_empty() {
            fact.turn_id = self.turn_id.clone();
        }
        self.event_count += 1;
        let e = Event {
            seq: self.event_count,
            at: at.into(),
            kind: kind.into(),
            text: text.chars().take(12000).collect(),
            tool: tool.clone(),
            fact: Some(fact),
        };
        if let Some(name) = &tool {
            if name.contains("memory") || name.contains("teob") {
                self.memory_refs.insert(name.clone());
            }
        }
        if self.events.len() == MAX_EVENTS {
            self.events.pop_front();
        }
        self.pending_events.push(e.clone());
        self.events.push_back(e);
    }
}
#[derive(Serialize, Deserialize)]
struct Indexed {
    #[serde(default)]
    parser_version: u32,
    offset: u64,
    modified: u64,
    session: Session,
    #[serde(default)]
    records: HashMap<String, Usage>,
    /// Tool calls whose result hasn't been seen yet: call id → tool name
    #[serde(default)]
    calls: HashMap<String, String>,
    cumulative: Usage,
    has_records: bool,
    identity: String,
    observed_size: u64,
    caught_up: bool,
    prefix_hash: u64,
    tail_hash: u64,
    /// SQLite still holds the rows of the file before a reset: the next save
    /// replaces them. It stays set until a save succeeds.
    #[serde(skip)]
    reset: bool,
    /// `read` reset the item since the scan last asked: a reset seen now,
    /// not one seen before whose save failed (MCR-332 review 18361, 3).
    #[serde(skip)]
    reset_seen: bool,
    /// Read, and its save not made yet: only after a save that failed, as
    /// the walk that reads a transcript saves it.
    #[serde(skip)]
    dirty: bool,
    /// The last walk found the file changed and did not read it (past the
    /// walk's time): it counts as pending, a file that shrank or was
    /// replaced too (MCR-332 review 18418, 1).
    #[serde(skip)]
    behind: bool,
    /// The event tail and parser maps are in the persisted checkpoint.
    #[serde(skip)]
    parked: bool,
    /// Changes whenever a scan changed this file's row, never otherwise: the
    /// Journal's stamps compare it instead of hashing the summary (MCR-332).
    #[serde(skip)]
    revision: u64,
}
/// What one `lstat` says of a transcript (MCR-332). The same figures are
/// taken to mean the same content, as `read` took them before: a rewrite in
/// place that keeps the inode, the length and the modification time is not
/// seen (MCR-340).
struct Seen {
    len: u64,
    modified: u64,
    identity: String,
}
impl Seen {
    fn of(meta: &fs::Metadata) -> Self {
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            format!("{}:{}", meta.dev(), meta.ino())
        };
        #[cfg(not(unix))]
        let identity = format!("{:?}", meta.created().ok());
        Self { len: meta.len(), modified, identity }
    }
}
impl Indexed {
    fn new(path: &Path, provider: &str) -> Self {
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let parent = if provider == "claude"
            && path
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|s| s == "subagents")
        {
            path.parent()
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .map(|s| s.to_string_lossy().to_string())
        } else {
            None
        };
        Self {
            parser_version: PARSER_VERSION,
            offset: 0,
            modified: 0,
            session: Session {
                id: stem,
                provider: provider.into(),
                origin: if parent.is_some() {
                    "subagent"
                } else if provider == "claude" || provider == "qwen" {
                    // A Qwen Code chat under `chats` is the session's own
                    // conversation (MCR-287); only those files are indexed
                    "human"
                } else {
                    "unknown"
                }
                .into(),
                parent_id: parent,
                source: path.to_string_lossy().into(),
                status: "unknown".into(),
                ..Session::default()
            },
            records: HashMap::new(),
            calls: HashMap::new(),
            cumulative: Usage::default(),
            has_records: false,
            identity: String::new(),
            observed_size: 0,
            caught_up: false,
            prefix_hash: 0,
            tail_hash: 0,
            reset: false,
            reset_seen: false,
            dirty: false,
            behind: false,
            parked: false,
            revision: 0,
        }
    }
    /// Adds the positive increments of a response's usage over what was
    /// already counted for its id; true when the id was not seen before
    fn usage(&mut self, key: String, usage: Usage, model: String) -> bool {
        let new = !self.records.contains_key(&key);
        let previous = self.records.entry(key).or_default();
        let delta = usage.delta(previous);
        previous.add(&delta);
        self.session.usage.add(&delta);
        self.session.models.entry(model).or_default().add(&delta);
        self.session.usage_known = true;
        new
    }
    fn called(&mut self, call: &str, name: &str, fact: &ToolFact) {
        if !call.is_empty() && self.calls.len() < 4096 {
            self.calls.insert(call.into(), name.into());
        }
        if let (Some(skill), Some("explicit_invocation")) = (&fact.skill, fact.skill_observation.as_deref()) {
            *self.session.context.skills.entry(skill.clone()).or_default() += 1;
        }
    }
    fn returned(&mut self, call: &str, bytes: usize) {
        if let Some(name) = self.calls.remove(call) {
            *self.session.context.tool_bytes.entry(name).or_default() += bytes as u64;
        }
    }
    fn row(&mut self, r: Value) {
        let at = r["timestamp"].as_str().unwrap_or("");
        let kind = r["type"].as_str().unwrap_or("");
        let p = &r["payload"];
        if !at.is_empty() {
            self.session.updated = at.into();
            if self.session.started.is_empty() {
                self.session.started = at.into();
            }
        }
        if self.session.provider == "codex" {
            if kind == "event_msg" && p["type"] == "token_count" {
                let info = &p["info"];
                if let Some(window) = info["model_context_window"].as_u64() {
                    self.session.context.window = window;
                }
                let last = &info["last_token_usage"];
                let input = last["input_tokens"].as_u64().unwrap_or(0);
                self.session.context.response(input);
                if input > 0 {
                    let cached = last["cached_input_tokens"].as_u64().unwrap_or(0);
                    self.session.context.paused_response(millis(at), cached, input.saturating_sub(cached));
                }
            }
            match kind {
                "session_meta" => {
                    // Forks embed their parent's metadata later: the FIRST metadata is authoritative.
                    if self.session.cwd.is_empty() {
                        self.session.id = strv(p, "id");
                        self.session.cwd = strv(p, "cwd");
                        self.session.name = strv(p, "agent_path");
                        self.session.parent_id = p["parent_thread_id"]
                            .as_str()
                            .or(p["source"]["subagent"]["thread_spawn"]["parent_thread_id"]
                                .as_str())
                            .map(str::to_owned);
                        self.session.forked_from = p["forked_from_id"].as_str().map(str::to_owned);
                        self.session.origin = if self.session.parent_id.is_some()
                            || p["thread_source"] == "subagent"
                            || p["source"].get("subagent").is_some()
                        {
                            "subagent"
                        } else if p["source"] == "exec" {
                            "automation"
                        } else if p["thread_source"] == "user"
                            || matches!(p["source"].as_str(), Some("cli" | "vscode" | "desktop"))
                        {
                            "human"
                        } else {
                            "unknown"
                        }
                        .into();
                        if !self.session.cwd.is_empty() {
                            self.session.directories.insert(self.session.cwd.clone());
                        }
                    }
                }
                "compacted" => {
                    self.session.context.compactions += 1;
                    self.session.context.after_compaction = true;
                    self.session.event(at, "memory", strv(p, "message"), None)
                }
                "turn_context" => {
                    if let Some(cwd) = p["cwd"].as_str() {
                        self.session.cwd = cwd.into();
                        self.session.directories.insert(cwd.into());
                    }
                    self.session.model = strv(p, "model");
                    self.session.effort = strv(p, "effort");
                }
                "token_usage_record" => {
                    if p["thread_id"]
                        .as_str()
                        .is_some_and(|id| id != self.session.id)
                    {
                        return;
                    }
                    if !self.has_records {
                        self.session.usage = Usage::default();
                        self.session.models.clear();
                        self.has_records = true;
                    }
                    self.usage(
                        strv(p, "response_id"),
                        Usage::from(&p["usage"], Records::Codex),
                        self.session.model.clone(),
                    );
                }
                "event_msg" => match p["type"].as_str().unwrap_or("") {
                    "token_count" if !self.has_records && self.session.parent_id.is_none() => {
                        if p["info"]["total_token_usage"].is_object() {
                            let usage = Usage::from(&p["info"]["total_token_usage"], Records::Codex);
                            let delta = if usage.input < self.cumulative.input {
                                usage.clone()
                            } else {
                                usage.delta(&self.cumulative)
                            };
                            self.cumulative = usage;
                            self.session.usage.add(&delta);
                            self.session
                                .models
                                .entry(self.session.model.clone())
                                .or_default()
                                .add(&delta);
                            self.session.usage_known = true;
                        }
                    }
                    "task_started" => {
                        self.session.status = "working".into();
                        self.session.turn_id = strv(p, "turn_id");
                    }
                    "task_complete" | "task_completed" => self.session.status = "idle".into(),
                    "turn_aborted" => self.session.status = "interrupted".into(),
                    "user_message" => {
                        let msg = strv(p, "message");
                        self.session.title_from(&msg);
                        self.session.event(at, "user", msg, None);
                    }
                    "agent_message" => {
                        self.session
                            .event(at, "assistant", strv(p, "message"), None)
                    }
                    "error" => self.session.event(at, "error", strv(p, "message"), None),
                    _ => {}
                },
                "response_item" => match p["type"].as_str().unwrap_or("") {
                    "message" => {
                        let role = p["role"].as_str().unwrap_or("");
                        if role == "user" || role == "assistant" {
                            if let Some(parts) = p["content"].as_array() {
                                for part in parts {
                                    if let Some(text) = part["text"].as_str() {
                                        if role == "user" {
                                            self.session.title_from(text);
                                        }
                                        self.session.event(at, role, text.into(), None);
                                    }
                                }
                            }
                        }
                    }
                    "function_call" | "custom_tool_call" => {
                        let name = strv(p, "name");
                        *self.session.tools.entry(name.clone()).or_default() += 1;
                        let args = p["arguments"]
                            .as_str()
                            .or(p["input"].as_str())
                            .unwrap_or("")
                            .to_string();
                        let fact = tool_fact(p, &args, &name, self.offset);
                        self.called(p["call_id"].as_str().unwrap_or(""), &name, &fact);
                        self.session.tool_event(at, "tool", args, Some(name), fact);
                    }
                    "function_call_output" | "custom_tool_call_output" => {
                        let text = value_text(&p["output"]);
                        self.returned(p["call_id"].as_str().unwrap_or(""), text.len());
                        let mut fact = tool_fact(p, &text, "", self.offset);
                        fact.exit_code = p["output"]["exit_code"]
                            .as_i64()
                            .or_else(|| recorded_exit(&text));
                        fact.explicit_error = p["output"]["isError"]
                            .as_bool()
                            .or_else(|| fact.exit_code.map(|v| v != 0));
                        self.session.tool_event(at, "result", text, None, fact);
                    }
                    _ => {}
                },
                _ => {}
            }
        } else if self.session.provider == "qwen" {
            self.qwen_row(&r);
        } else {
            if let Some(cwd) = r["cwd"].as_str() {
                self.session.cwd = cwd.into();
                self.session.directories.insert(cwd.into());
            }
            if self.session.parent_id.is_none() {
                if let Some(id) = r["sessionId"].as_str() {
                    self.session.id = id.into();
                }
            }
            if let Some(name) = r["agentId"].as_str() {
                self.session.name = name.into();
            }
            if kind == "summary" {
                self.session.event(at, "memory", strv(&r, "summary"), None);
            }
            let m = &r["message"];
            if kind == "user" && r["isSidechain"] != true && millis(at) > 0 {
                self.session.context.request_at = millis(at);
            }
            if kind == "assistant" {
                let model = strv(m, "model");
                if model != "<synthetic>" && !model.is_empty() {
                    self.session.model = model.clone();
                    if m["usage"].is_object() {
                        let usage = Usage::from(&m["usage"], Records::Claude);
                        if r["isSidechain"] != true {
                            self.session.context.response(usage.input);
                            let written = &m["usage"]["cache_creation"];
                            let ttl = if written["ephemeral_1h_input_tokens"].as_u64().unwrap_or(0) > 0 {
                                3600
                            } else if written["ephemeral_5m_input_tokens"].as_u64().unwrap_or(0) > 0 {
                                300
                            } else {
                                0
                            };
                            self.session.context.cache_response(millis(at), ttl, usage.cached, usage.input.saturating_sub(usage.cached));
                        }
                        self.usage(strv(m, "id"), usage, model);
                    }
                }
                self.session.status = if m["stop_reason"].as_str() == Some("end_turn") {
                    "idle"
                } else {
                    "working"
                }
                .into();
            }
            // No response follows a compaction until the next prompt, so the
            // context it left is taken from the boundary: the recorded size,
            // else an estimate from the summary's length (4 characters a token).
            if r["subtype"] == "compact_boundary" && r["isSidechain"] != true {
                self.session.context.now = r["compactMetadata"]["postTokens"].as_u64().unwrap_or(0);
            }
            if r["isCompactSummary"] == true {
                self.session.context.compactions += 1;
                if self.session.context.now == 0 {
                    self.session.context.now = value_text(&m["content"]).len() as u64 / 4;
                }
            }
            if kind == "user" || kind == "assistant" {
                if let Some(text) = m["content"].as_str() {
                    if kind == "user" {
                        self.session.title_from(text);
                    }
                    self.session.event(
                        at,
                        if r["isCompactSummary"] == true {
                            "memory"
                        } else {
                            kind
                        },
                        text.into(),
                        None,
                    );
                }
                if let Some(parts) = m["content"].as_array() {
                    for part in parts {
                        match part["type"].as_str().unwrap_or("") {
                            "text" => {
                                let text = strv(part, "text");
                                if kind == "user" {
                                    self.session.title_from(&text);
                                }
                                self.session.event(at, kind, text, None);
                            }
                            "tool_use" => {
                                let name = strv(part, "name");
                                *self.session.tools.entry(name.clone()).or_default() += 1;
                                let text = part["input"].to_string();
                                let mut fact = tool_fact(part, &text, &name, self.offset);
                                self.called(part["id"].as_str().unwrap_or(""), &name, &fact);
                                fact.turn_id = strv(m, "id");
                                self.session.tool_event(at, "tool", text, Some(name), fact);
                            }
                            "tool_result" => {
                                let text = value_text(&part["content"]);
                                self.returned(part["tool_use_id"].as_str().unwrap_or(""), text.len());
                                let mut fact = tool_fact(part, &text, "", self.offset);
                                fact.explicit_error = part["is_error"].as_bool();
                                self.session.tool_event(at, "result", text, None, fact);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    /// Qwen Code records (0.29, MCR-287): Gemini-style `message.parts`,
    /// `usageMetadata` on the assistant record, tool results as their own
    /// record. One record per response, deduplicated by its uuid; subagent
    /// responses are not written to the chat file (only to its telemetry),
    /// so every response here is the main conversation's. No compaction
    /// record is known, so none is counted; the cache lifetime is not
    /// recorded, so a cold wakeup is a response after a pause (as Codex's)
    fn qwen_row(&mut self, r: &Value) {
        let at = r["timestamp"].as_str().unwrap_or("");
        if let Some(cwd) = r["cwd"].as_str().filter(|c| !c.is_empty()) {
            self.session.cwd = cwd.into();
            self.session.directories.insert(cwd.into());
        }
        if self.session.parent_id.is_none() {
            if let Some(id) = r["sessionId"].as_str() {
                self.session.id = id.into();
            }
        }
        match r["type"].as_str().unwrap_or("") {
            // Only the person's words: a notification recorded as `user`
            // with `provenance: system` is neither a title nor a user event
            // (MCR-285 review 18019, 8)
            "user" if qwen_person(r) => {
                let text = qwen_text(&r["message"]["parts"]);
                self.session.title_from(&text);
                self.session.event(at, "user", text, None);
            }
            "assistant" => {
                let model = strv(r, "model");
                if !model.is_empty() {
                    self.session.model = model.clone();
                }
                // A record is new by its uuid, whether or not it carries usage:
                // Qwen's writer leaves `usageMetadata` out when it has no
                // counts, and a record seen again must add no events or calls
                // (MCR-285 review 18019, 6). A later record of the same uuid
                // that does carry counts adds them once, and its response
                // counts once for the context
                let key = strv(r, "uuid");
                let new = !self.records.contains_key(&key);
                if r["usageMetadata"].is_object() {
                    let responded = format!("qwen-response:{key}");
                    let counted = self.records.contains_key(&responded);
                    let usage = Usage::from(&r["usageMetadata"], Records::Qwen);
                    self.usage(key, usage.clone(), model);
                    if !counted {
                        self.records.insert(responded, Usage::default());
                        self.session.context.response(usage.input);
                        self.session.context.paused_response(millis(at), usage.cached, usage.input.saturating_sub(usage.cached));
                    }
                    if let Some(window) = r["contextWindowSize"].as_u64() {
                        self.session.context.window = window;
                    }
                } else if new {
                    self.records.insert(key, Usage::default());
                }
                // A record seen again says nothing new: no events, no calls
                if new {
                    let mut calls = false;
                    for part in r["message"]["parts"].as_array().into_iter().flatten() {
                        if let Some(call) = part.get("functionCall") {
                            calls = true;
                            let name = strv(call, "name");
                            *self.session.tools.entry(name.clone()).or_default() += 1;
                            let text = call["args"].to_string();
                            let fact = tool_fact(call, &text, &name, self.offset);
                            self.called(call["id"].as_str().unwrap_or(""), &name, &fact);
                            self.session.tool_event(at, "tool", text, Some(name), fact);
                        } else if part.get("thought").and_then(Value::as_bool) != Some(true) {
                            if let Some(text) = part["text"].as_str() {
                                self.session.event(at, "assistant", text.into(), None);
                            }
                        }
                    }
                    // A response that calls no tool ends the turn; one that
                    // does is followed by more work (inferred from the records)
                    self.session.status = if calls { "working" } else { "idle" }.into();
                }
            }
            "tool_result" => {
                let result = &r["toolCallResult"];
                let error = match result["status"].as_str() {
                    Some("success") => Some(false),
                    Some("error") => Some(true),
                    _ => None,
                };
                for part in r["message"]["parts"].as_array().into_iter().flatten() {
                    let Some(response) = part.get("functionResponse") else { continue };
                    let text = value_text(&response["response"]["output"]);
                    let id = response["id"].as_str().or_else(|| result["callId"].as_str()).unwrap_or("");
                    self.returned(id, text.len());
                    let mut fact = tool_fact(response, &text, "", self.offset);
                    fact.explicit_error = error;
                    self.session.tool_event(at, "result", text, None, fact);
                }
            }
            "system" => {
                // A compression is a chat_compression record in the same file
                // (MCR-287 slice 3, from the 0.29.2 writer): counted once per
                // uuid; the context it left is its recorded newTokenCount,
                // else an estimate from the summary's length (4 characters a
                // token), as Claude's boundary; the next response's cache miss
                // says nothing of a pause (after_compaction, as Codex's)
                if r["subtype"].as_str() == Some("chat_compression") {
                    let key = format!("compression:{}", strv(r, "uuid"));
                    if self.records.contains_key(&key) {
                        return;
                    }
                    self.records.insert(key, Usage::default());
                    let payload = &r["systemPayload"];
                    let post = payload["info"]["newTokenCount"].as_u64().unwrap_or(0);
                    let now = if post > 0 {
                        post
                    } else {
                        let prefix = payload["summaryPrefixLength"].as_u64().unwrap_or(0) as usize;
                        let len: usize = payload["compressedHistory"].as_array().map(|h| h.iter().take(prefix).map(|c| value_text(&c["parts"]).len()).sum()).unwrap_or(0);
                        len as u64 / 4
                    };
                    let ctx = &mut self.session.context;
                    ctx.compactions += 1;
                    ctx.after_compaction = true;
                    ctx.now = now;
                    return;
                }
                // A subagent's model response is written only as telemetry
                // (MCR-287 review): its usage belongs to the session's totals
                // and per-model totals, never to its context, turns, events or
                // status. The counts hold the same parts rule as usageMetadata
                // (verified on real records: cached ≤ input, thoughts ≤ output,
                // total = input + output). A response without subagent_id is
                // the main chain's, already counted from its assistant record
                if r["subtype"].as_str() != Some("ui_telemetry") {
                    return;
                }
                let event = &r["systemPayload"]["uiEvent"];
                if event["event.name"].as_str() != Some("qwen-code.api_response")
                    || !event["subagent_id"].as_str().is_some_and(|s| !s.is_empty())
                {
                    return;
                }
                let n = |k: &str| event[k].as_u64().unwrap_or(0);
                let usage = Usage {
                    input: n("input_token_count"),
                    cached: n("cached_content_token_count"),
                    cache_write: 0,
                    output: n("output_token_count"),
                    reasoning: n("thoughts_token_count"),
                };
                // One response once: by its response id, else (a provider
                // that gives none, MCR-285 review 18019, 5) by the id Qwen
                // makes for each call (`execution_id`, a fresh UUID), scoped
                // to the subagent; a response with neither cannot be told
                // from a replay of itself and is not counted
                let key = match (strv(event, "response_id"), strv(event, "execution_id")) {
                    (id, _) if !id.is_empty() => id,
                    (_, execution) if !execution.is_empty() => format!("subagent-execution:{}:{execution}", strv(event, "subagent_id")),
                    _ => return,
                };
                self.usage(key, usage, strv(event, "model"));
            }
            _ => {}
        }
    }
    /// What the item's row shows (its session without the event tail),
    /// to tell whether a read changed it (MCR-332 review 18395, 3).
    fn shown(&mut self) -> Vec<u8> {
        let events = std::mem::take(&mut self.session.events);
        let shown = serde_json::to_vec(&self.session).unwrap_or_default();
        self.session.events = events;
        shown
    }
    fn park(&mut self) {
        self.session.events = VecDeque::new();
        self.session.pending_events = Vec::new();
        self.records = HashMap::new();
        self.calls = HashMap::new();
        self.parked = true;
    }

    /// Reads what the transcript added; `counted` gets the metadata calls
    /// made and the file opened, if it opened (MCR-332 review 18435, 5).
    fn read(&mut self, path: &Path, db: Option<&mut Database>, counted: &mut ScanCounters) -> Result<u64, String> {
        if self.parser_version != PARSER_VERSION {
            *self = Self::new(path, &self.session.provider);
            self.reset = true;
            self.reset_seen = true;
        }
        let (mut file, meta) = open_checked(path, counted)?;
        let Seen { modified, identity, .. } = Seen::of(&meta);
        let replaced = !self.identity.is_empty() && self.identity != identity;
        if !replaced
            && modified == self.modified
            && meta.len() == self.observed_size
            && self.caught_up
        {
            return Ok(0);
        }
        let anchors_changed =
            if self.offset > 0 && self.offset <= meta.len() && modified != self.modified {
                let (prefix, tail) = anchors(&mut file, self.offset)?;
                prefix != self.prefix_hash || tail != self.tail_hash
            } else {
                false
            };
        if replaced
            || meta.len() < self.offset
            || anchors_changed
            || (meta.len() == self.offset && self.modified != modified)
        {
            *self = Self::new(path, &self.session.provider);
            self.reset = true;
            self.reset_seen = true;
        } else if self.parked {
            // An unchanged transcript returned above. An append needs its exact
            // deduplication state and event tail, so reload just this checkpoint.
            let db = db.ok_or("Missing session database")?;
            let rows = db.rows("SELECT checkpoint FROM files WHERE path=?1", &[path.to_string_lossy().as_ref()])?;
            let checkpoint = rows.first().ok_or("Missing checkpoint")?;
            *self = serde_json::from_str(&checkpoint[0]).map_err(|e| format!("Read index checkpoint: {e}"))?;
        }
        self.identity = identity;
        self.modified = modified;
        self.observed_size = meta.len();
        self.caught_up = false;
        self.session.modified = modified / 1_000_000;
        let initial_offset = self.offset;
        let mut reader = BufReader::new(file);
        reader
            .seek(SeekFrom::Start(self.offset))
            .map_err(|e| e.to_string())?;
        let mut line = Vec::new();
        let began = std::time::Instant::now();
        loop {
            line.clear();
            let n = std::io::Read::by_ref(&mut reader)
                .take(MAX_LINE + 1)
                .read_until(b'\n', &mut line)
                .map_err(|e| e.to_string())?;
            if n == 0 {
                self.caught_up = true;
                break;
            }
            if line.last() != Some(&b'\n') {
                if n as u64 > MAX_LINE {
                    return Err(
                        "Transcript record exceeds 16 MiB; index stopped at this record".into(),
                    );
                }
                self.caught_up = true;
                break; // a writer has not finished this record yet
            }
            self.offset += n as u64;
            #[derive(Deserialize)]
            struct RecordType {
                #[serde(rename = "type")]
                kind: String,
                #[serde(default)]
                subtype: String,
            }
            let relevant = match self.session.provider.as_str() {
                "claude" => serde_json::from_slice::<RecordType>(&line)
                    .map(|r| r.kind == "assistant" || r.kind == "user" || r.kind == "summary")
                    .unwrap_or(true),
                // Qwen Code's other system records (snapshots) carry no
                // figures; its telemetry holds the subagents' usage and its
                // chat_compression record the compactions (MCR-287)
                "qwen" => serde_json::from_slice::<RecordType>(&line)
                    .map(|r| {
                        r.kind == "assistant"
                            || r.kind == "user"
                            || r.kind == "tool_result"
                            || (r.kind == "system" && (r.subtype == "ui_telemetry" || r.subtype == "chat_compression"))
                    })
                    .unwrap_or(true),
                _ => true,
            };
            if relevant {
                match serde_json::from_slice(&line) {
                    Ok(r) => self.row(r),
                    Err(_) => self.session.malformed_lines += 1,
                }
            }
            if began.elapsed() > std::time::Duration::from_millis(100) {
                break;
            }
        }
        let (prefix, tail) = anchors(reader.get_mut(), self.offset)?;
        self.prefix_hash = prefix;
        self.tail_hash = tail;
        Ok(self.offset - initial_offset)
    }
}
fn recorded_exit(text: &str) -> Option<i64> {
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        if let Some(n) = v["exit_code"]
            .as_i64()
            .or(v["metadata"]["exit_code"].as_i64())
        {
            return Some(n);
        }
    }
    text.lines().find_map(|l| {
        l.strip_prefix("Process exited with code ")
            .or_else(|| l.strip_prefix("Exit code: "))
            .and_then(|v| v.trim().parse().ok())
    })
}
fn tool_fact(v: &Value, text: &str, name: &str, offset: u64) -> ToolFact {
    let args = serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
    let skill = if name.eq_ignore_ascii_case("skill") {
        args["skill"].as_str().map(str::to_owned)
    } else {
        args["file_path"]
            .as_str()
            .or(args["path"].as_str())
            .filter(|p| p.ends_with("/SKILL.md"))
            .map(str::to_owned)
    };
    let skill = skill.or_else(|| {
        text.split(|c: char| {
            c.is_whitespace() || ['\'', '"', '`', '{', '}', '(', ')', ';'].contains(&c)
        })
        .find(|word| word.ends_with("/SKILL.md") && word.len() < 1024)
        .map(str::to_owned)
    });
    let skill = if name.is_empty() { None } else { skill };
    let observation = skill.as_ref().map(|_| {
        if name.eq_ignore_ascii_case("skill") {
            "explicit_invocation"
        } else if name.eq_ignore_ascii_case("read") || name == "read_file" {
            "definition_requested"
        } else {
            "reference"
        }
        .to_string()
    });
    let refs = if name == "exec" {
        text.split("tools.")
            .skip(1)
            .filter_map(|s| {
                let n: String = s
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                (!n.is_empty()).then_some(n)
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .take(100)
            .collect()
    } else {
        vec![]
    };
    ToolFact {
        call_id: v["call_id"]
            .as_str()
            .or(v["tool_use_id"].as_str())
            .or(v["id"].as_str())
            .unwrap_or("")
            .into(),
        namespace: strv(v, "namespace"),
        source_offset: offset,
        skill,
        skill_observation: observation,
        wrapper_references: refs,
        ..ToolFact::default()
    }
}
fn anchors(file: &mut File, offset: u64) -> Result<(u64, u64), String> {
    fn hash(file: &mut File, start: u64, length: usize) -> Result<u64, String> {
        file.seek(SeekFrom::Start(start))
            .map_err(|e| e.to_string())?;
        let mut bytes = vec![0; length];
        file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes.iter().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        }))
    }
    Ok((
        hash(file, 0, offset.min(4096) as usize)?,
        hash(file, offset.saturating_sub(256), offset.min(256) as usize)?,
    ))
}
fn strv(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").into()
}
/// The text parts of a Qwen Code message, joined; a part marked `thought`
/// is the model's reasoning, never the person's words (MCR-287)
fn qwen_text(parts: &Value) -> String {
    parts
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| p.get("thought").and_then(Value::as_bool) != Some(true))
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}
fn value_text(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        s.into()
    } else if let Some(a) = v.as_array() {
        a.iter()
            .filter_map(|v| v["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        v.to_string()
    }
}
/// How long one walk of the transcript folders answers the scans after it
/// (MCR-332): the Journal, the Live list, the stats pane and the analysis
/// scanner each asked for a walk of every transcript on their own timers.
pub const SCAN_REUSE: Duration = Duration::from_millis(1500);
/// How long into a walk transcripts are read, as on main: a transcript
/// whose read began within it is saved after the read, in the same walk.
const BUDGET: Duration = Duration::from_millis(750);
#[derive(Default)]
pub struct Index {
    files: HashMap<PathBuf, Indexed>,
    database: Option<Database>,
    database_path: Option<PathBuf>,
    restored_files: usize,
    pub generation: u64,
    pub last_scan: u64,
    pub scan_errors: usize,
    /// How long a walk answers later scans; zero walks at every scan. The
    /// app's index uses `SCAN_REUSE` (`Index::shared`).
    pub reuse: Duration,
    walked: Option<Walked>,
    revisions: u64,
    counters: ScanCounters,
    /// Tells this opening of the index from any other, in this process or
    /// another: the generation saved lags the one in memory, so a reopened
    /// index can reach a generation again (MCR-332 review 18361, 5).
    opening: String,
    /// Tests: reading this transcript takes this long more.
    #[cfg(test)]
    pub(crate) slow: Option<(PathBuf, Duration)>,
}
/// What the last walk found, for the scans that reuse it.
/// Only a complete walk (no error, nothing pending) is kept, so a scan
/// while ingestion is pending always walks (MCR-332 review 18446, 3).
struct Walked {
    at: Instant,
    /// The home it walked: another home walks (review 18446, 5).
    home: PathBuf,
    scanned: usize,
}
/// The index's own work since the app started (MCR-332), counted where the
/// index does it: walks and the scans that reused one, metadata calls
/// (`lstat`/`fstat`) and transcripts opened, checkpoints reloaded from and
/// saved to SQLite. Read with `Index::counters`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanCounters {
    pub scans: u64,
    pub walks: u64,
    pub reused: u64,
    pub stats: u64,
    pub opens: u64,
    pub reloads: u64,
    pub checkpoints: u64,
    pub bytes_read: u64,
    pub walk_micros: u64,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub sessions: Vec<Session>,
    pub errors: Vec<String>,
    pub scanned_files: usize,
    pub indexed_at: u64,
    pub pending_files: usize,
    pub cache_path: Option<String>,
    pub restored_files: usize,
    pub bytes_read: u64,
    pub current_directory: String,
    /// Each session's row revision, in the order of `sessions` (MCR-332).
    /// Empty when the snapshot was not made by a scan.
    #[serde(skip)]
    pub revisions: Vec<u64>,
}
/// Lists the transcripts below `root`. Whatever could not be listed (a
/// folder, an entry, an entry's type) is an error, so the scan prunes
/// nothing (MCR-332 review 18324, 1). A subfolder gone since its parent was
/// listed is empty, not an error.
fn walk(root: &Path, depth: usize, out: &mut Vec<PathBuf>, errors: &mut Vec<String>) {
    if depth == 0 {
        return;
    }
    let entries = match fs::read_dir(root) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            errors.push(format!("{}: {e}", root.display()));
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                errors.push(format!("{}: {e}", root.display()));
                continue;
            }
        };
        let p = entry.path();
        let t = match entry.file_type() {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!("{}: {e}", p.display()));
                continue;
            }
        };
        if t.is_symlink() {
            continue;
        }
        if t.is_dir() {
            walk(&p, depth - 1, out, errors);
        } else if t.is_file() && p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}
impl Index {
    pub fn open_cache(&mut self, path: &Path) -> Result<(), String> {
        if self.database.is_some() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            let created = !parent.exists();
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            if created {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
                    .map_err(|e| e.to_string())?;
            }
            #[cfg(not(unix))]
            let _ = created;
        }
        let mut db = Database::open(path, false, false)?;
        let version = db.rows("PRAGMA user_version", &[])?[0][0]
            .parse::<u32>()
            .map_err(|e| e.to_string())?;
        if version != 0 && version != 1 {
            return Err(format!("Unsupported session index version {version}"));
        }
        db.batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS files(path TEXT PRIMARY KEY, checkpoint TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS events(path TEXT NOT NULL REFERENCES files(path) ON DELETE CASCADE, seq INTEGER NOT NULL, body TEXT NOT NULL, PRIMARY KEY(path,seq));
            CREATE TABLE IF NOT EXISTS analysis_meta(id INTEGER PRIMARY KEY, generation INTEGER NOT NULL);
            INSERT OR IGNORE INTO analysis_meta VALUES(1,0);
            PRAGMA user_version=1;")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))
                .map_err(|e| e.to_string())?;
            // SQLite gave its sidecars the mode the database had when they were made
            for suffix in ["-wal", "-shm"] {
                let mut side = path.as_os_str().to_owned();
                side.push(suffix);
                let _ = fs::set_permissions(Path::new(&side), fs::Permissions::from_mode(0o600));
            }
        }
        let mut restored = HashMap::new();
        // Project out the large parts in SQLite so fetching the rows also
        // avoids a temporary copy of all event tails and parser maps.
        for row in db.rows(
            "SELECT path,json_remove(checkpoint,'$.session.events','$.records','$.calls') FROM files",
            &[],
        )? {
            let mut indexed: Indexed =
                serde_json::from_str(&row[1]).map_err(|e| format!("Read index checkpoint: {e}"))?;
            indexed.parked = true;
            self.revisions += 1;
            indexed.revision = self.revisions;
            restored.insert(PathBuf::from(&row[0]), indexed);
        }
        self.walked = None;
        self.generation = db.rows("SELECT generation FROM analysis_meta WHERE id=1", &[])?[0][0]
            .parse()
            .map_err(|e: std::num::ParseIntError| e.to_string())?;
        self.restored_files = restored.len();
        self.files = restored;
        static OPENINGS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        self.opening = format!("{}:{now}:{}", std::process::id(), OPENINGS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        self.database_path = Some(path.into());
        self.database = Some(db);
        Ok(())
    }
    pub fn clear_cache(&mut self) -> Result<(), String> {
        if let Some(db) = &mut self.database {
            db.batch(&format!("DELETE FROM files; UPDATE analysis_meta SET generation={} WHERE id=1; PRAGMA wal_checkpoint(TRUNCATE); VACUUM;", self.generation + 1))?;
        }
        self.generation += 1;
        self.files.clear();
        self.walked = None;
        self.restored_files = 0;
        Ok(())
    }
    /// The app's index: scans within `SCAN_REUSE` of a walk reuse it.
    pub fn shared() -> Self {
        Self { reuse: SCAN_REUSE, ..Self::default() }
    }
    /// The index's own work so far (MCR-332).
    // Read by the app-side counters command (MCR-155)
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn counters(&self) -> ScanCounters {
        self.counters
    }
    /// This opening of the index; analysis cursors are bound to it.
    pub fn opening(&self) -> &str {
        &self.opening
    }
    /// Saves one transcript's checkpoint, its new events and the generation
    /// in one transaction, and parks it: the walk that read it saves it, so
    /// nothing stays loaded across walks (MCR-332).
    fn checkpoint(&mut self, path: &Path) -> Result<(), String> {
        // A save that replaces the file's stored history (a reset) moves the
        // generation with it, so no cursor over the old rows holds for the
        // new ones, even when the scan that saw the reset moved it before a
        // save that failed (MCR-332 review 18435, 2). An appending save adds
        // rows after those a cursor pages and keeps the generation.
        let replacing = self.files.get(path).is_some_and(|i| i.reset);
        let generation = self.generation + u64::from(replacing);
        let item = self.files.get_mut(path).ok_or("Missing checkpoint")?;
        if let Some(db) = self.database.as_mut() {
            db.transaction(|db| {
                let key=path.to_string_lossy();
                if item.reset {db.execute("DELETE FROM files WHERE path=?1",&[key.as_ref()])?;}
                let json=serde_json::to_string(item).map_err(|e|e.to_string())?;
                db.execute("INSERT INTO files(path,checkpoint) VALUES(?1,?2) ON CONFLICT(path) DO UPDATE SET checkpoint=excluded.checkpoint",&[key.as_ref(),&json])?;
                for event in &item.session.pending_events {db.execute("INSERT OR REPLACE INTO events(path,seq,body) VALUES(?1,?2,?3)",&[key.as_ref(),&event.seq.to_string(),&serde_json::to_string(event).map_err(|e|e.to_string())?])?;}
                db.execute("UPDATE analysis_meta SET generation=?1 WHERE id=1",&[&generation.to_string()])?;
                Ok(())
            })?;
            item.park();
            self.counters.checkpoints += 1;
        } else {
            item.session.pending_events.clear();
        }
        self.generation = generation;
        item.reset = false;
        item.dirty = false;
        Ok(())
    }
    /// Whether any indexed session worked in `dir` (hosted terminals may start there).
    pub fn knows_directory(&self, dir: &Path) -> bool {
        self.files.values().any(|i| {
            Path::new(&i.session.cwd) == dir || i.session.directories.iter().any(|d| Path::new(d) == dir)
        })
    }
    pub fn summaries(&self) -> Vec<Session> {
        self.files.values().map(|i| i.session.summary()).collect()
    }
    pub fn analysis_coverage(&self) -> Value {
        serde_json::json!({"files":self.files.len(),"pendingFiles":self.files.values().filter(|i| !i.caught_up || i.dirty || i.behind || i.parser_version != PARSER_VERSION).count(),"legacyParserFiles":self.files.values().filter(|i|i.parser_version != PARSER_VERSION).count(),"parserVersion":PARSER_VERSION,"scanErrors":self.scan_errors,"malformedLines":self.files.values().map(|i|i.session.malformed_lines).sum::<u64>()})
    }
    pub fn analysis_events(
        &mut self,
        provider: &str,
        id: &str,
        after: u64,
        limit: usize,
    ) -> Result<Vec<Event>, String> {
        let path = self.source(provider, id)?;
        let db = self
            .database
            .as_mut()
            .ok_or("Analysis requires the persistent SQLite index")?;
        db.rows(
            "SELECT body FROM events WHERE path=?1 AND seq>?2 ORDER BY seq LIMIT ?3",
            &[
                path.to_string_lossy().as_ref(),
                &after.to_string(),
                &limit.min(20001).to_string(),
            ],
        )?
        .into_iter()
        .map(|r| serde_json::from_str(&r[0]).map_err(|e| e.to_string()))
        .collect()
    }
    pub fn cached_events(
        &mut self,
        provider: &str,
        id: &str,
        before: u64,
    ) -> Result<Option<Vec<Event>>, String> {
        let path = self.source(provider, id)?;
        let Some(db) = &mut self.database else {
            return Ok(None);
        };
        Self::recent_events(db, &path, before).map(Some)
    }

    fn recent_events(db: &mut Database, path: &Path, before: u64) -> Result<Vec<Event>, String> {
        let rows = db.rows(
            "SELECT body FROM events WHERE path=?1 AND seq<=?2 ORDER BY seq DESC LIMIT 300",
            &[path.to_string_lossy().as_ref(), &before.to_string()],
        )?;
        let mut events = vec![];
        for row in rows {
            events.push(serde_json::from_str(&row[0]).map_err(|e| e.to_string())?);
        }
        events.reverse();
        Ok(events)
    }
    pub fn memory_events(&mut self, provider: &str, id: &str) -> Result<Vec<Event>, String> {
        let path = self.source(provider, id)?;
        let Some(db) = &mut self.database else {
            return Ok(self
                .detail(provider, id)?
                .map(|s| {
                    s.events
                        .into_iter()
                        .filter(|e| {
                            e.kind == "memory"
                                || e.tool.as_ref().is_some_and(|t| t.contains("memory"))
                        })
                        .collect()
                })
                .unwrap_or_default());
        };
        let rows=db.rows("SELECT body FROM events WHERE path=?1 AND (json_extract(body,'$.kind')='memory' OR json_extract(body,'$.tool') LIKE '%memory%') ORDER BY seq DESC LIMIT 200",&[path.to_string_lossy().as_ref()])?;
        rows.into_iter()
            .map(|r| serde_json::from_str(&r[0]).map_err(|e| e.to_string()))
            .collect()
    }
    pub fn detail(&mut self, provider: &str, id: &str) -> Result<Option<Session>, String> {
        let Some((path, item)) = self.files.iter().find(|(_, i)| i.session.provider == provider && i.session.id == id) else {
            return Ok(None);
        };
        let mut session = item.session.clone();
        if item.parked {
            let db = self.database.as_mut().ok_or("Missing session database")?;
            session.events = Self::recent_events(db, path, session.event_count)?.into();
        }
        Ok(Some(session))
    }

    /// One session without its events: usage, tools and context figures.
    pub fn summary_of(&self, provider: &str, id: &str) -> Option<Session> {
        self.files.values().find(|i| i.session.provider == provider && i.session.id == id).map(|i| i.session.summary())
    }

    pub fn source(&self, provider: &str, id: &str) -> Result<PathBuf, String> {
        self.files
            .iter()
            .find(|(_, i)| i.session.provider == provider && i.session.id == id)
            .map(|(p, _)| p.clone())
            .ok_or_else(|| "Session not indexed".into())
    }
    pub fn scan(&mut self, home: &Path, workspace: Option<&Path>) -> Snapshot {
        self.scan_where(home, workspace, |_| true)
    }

    /// `scan`, with only the sessions `keep` takes summarised into the
    /// snapshot: the index is brought up to date all the same (MCR-139).
    ///
    /// Within `self.reuse` of the last walk the scan opens and asks nothing:
    /// it summarises what that walk left (MCR-332). It never prunes then.
    pub fn scan_where(&mut self, home: &Path, workspace: Option<&Path>, keep: impl Fn(&Session) -> bool) -> Snapshot {
        self.counters.scans += 1;
        if let Some(walked) = self.walked.as_ref().filter(|w| w.at.elapsed() < self.reuse && w.home == home) {
            let scanned = walked.scanned;
            self.counters.reused += 1;
            return self.summarise(home, workspace, keep, Vec::new(), scanned, 0, 0);
        }
        let mut errors = vec![];
        let mut paths = vec![];
        let began = Instant::now();
        let mut discovered = vec![];
        let roots = [(".codex/sessions", "codex"), (".claude/projects", "claude"), (".qwen/projects", "qwen")];
        for (relative, provider) in roots {
            let root = home.join(relative);
            let mut found = vec![];
            // Only a root that is not there is empty: a lookup that failed
            // (an ancestor without search permission) is an error, and an
            // error keeps the history (MCR-332 review 18324, 1)
            match fs::symlink_metadata(&root) {
                Ok(m) if m.file_type().is_symlink() => {
                    errors.push(format!("{} is a symlink; skipped", root.display()));
                    continue;
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => continue,
                Err(e) => {
                    errors.push(format!("{}: {e}", root.display()));
                    continue;
                }
                Ok(_) => {}
            }
            walk(&root, 8, &mut found, &mut errors);
            for path in found {
                // Qwen Code: only the person's conversations, the same rule
                // its adapter resumes by (MCR-287)
                // exactly <project>/chats/<uuid>.jsonl below the root (MCR-285 review 18019, 7)
                if provider == "qwen" && path.strip_prefix(&root).ok().and_then(qwen_chat_id).is_none() {
                    continue;
                }
                // The one metadata call for a transcript that did not change
                // (MCR-332): it orders the walk and tells whether to open it
                let meta = fs::symlink_metadata(&path).ok();
                self.counters.stats += 1;
                discovered.push((path, provider, meta));
            }
        }
        discovered.sort_by_key(|(_, _, m)| std::cmp::Reverse(m.as_ref().and_then(|m| m.modified().ok())));
        let mut pending_files = 0;
        let mut bytes_read = 0;
        // Not opened: unchanged since their last read
        let mut skipped = vec![];
        for (path, provider, meta) in discovered {
            let seen = meta.as_ref().filter(|m| m.file_type().is_file()).map(Seen::of);
            if !self.files.contains_key(&path) {
                self.revisions += 1;
                let mut item = Indexed::new(&path, provider);
                item.revision = self.revisions;
                self.files.insert(path.clone(), item);
                // Queries see the new row before it is read (the walk's
                // time may be spent, the file unreadable): its pages are
                // others than before (MCR-332 review 18361, 1)
                self.generation += 1;
            }
            let item = &self.files[&path];
            // What `read` would find without opening it: the same length,
            // modification time and file (dev:ino; off unix, the creation
            // time) as when it was last read to its end. Like `read` before
            // MCR-332, this takes those to mean the same content: a rewrite
            // in place that keeps the inode, the length and the modification
            // time is not seen (MCR-332 review 18324, 5; MCR-340). One whose
            // save failed is read again, so the walk saves it
            let unchanged = !item.dirty
                && seen.as_ref().is_some_and(|s| {
                    item.parser_version == PARSER_VERSION
                        && item.caught_up
                        && !item.reset
                        && s.len == item.observed_size
                        && s.modified == item.modified
                        && s.identity == item.identity
                });
            let read = !unchanged && began.elapsed() < BUDGET;
            let item = self.files.get_mut(&path).expect("inserted above");
            item.behind = !unchanged && !read;
            if unchanged {
                skipped.push(path.clone());
            }
            if read {
                let was_parked = item.parked;
                let old = (
                    item.offset,
                    item.modified,
                    item.observed_size,
                    item.caught_up,
                );
                // The row as it is shown; `read` may replace the item by its
                // saved checkpoint, which holds no revision
                let shown = item.shown();
                let revision = item.revision;
                #[cfg(test)]
                if let Some((slow, by)) = &self.slow {
                    if *slow == path {
                        std::thread::sleep(*by);
                    }
                }
                match item.read(&path, self.database.as_mut(), &mut self.counters) {
                    Ok(bytes) => bytes_read += bytes,
                    Err(e) => errors.push(format!("{}: {e}", path.display())),
                }
                if was_parked && !item.parked && !item.reset {
                    self.counters.reloads += 1;
                }
                let changed =
                    old != (
                        item.offset,
                        item.modified,
                        item.observed_size,
                        item.caught_up,
                    ) || item.reset;
                if changed {
                    item.dirty = true;
                }
                // A new revision, and a new generation, for what the row
                // shows: not for bytes of an unfinished record (review 18324,
                // 6), a record the parser skips or one that changes nothing
                // (review 18395, 3), nor a replacement with the same content
                // (review 18435, 4). A reset seen now moves the generation
                // (its events are others); one seen before whose save failed
                // does not (review 18361, 3): its save does (`checkpoint`)
                let reset_now = std::mem::take(&mut item.reset_seen);
                if item.shown() != shown {
                    self.revisions += 1;
                    item.revision = self.revisions;
                    self.generation += 1;
                } else {
                    item.revision = revision;
                    if reset_now {
                        self.generation += 1;
                    }
                }
                if item.dirty {
                    if let Err(e) = self.checkpoint(&path) {
                        errors.push(format!("Persist {}: {e}", path.display()));
                    }
                }
            }
            let item = &self.files[&path];
            // As on main: after its read (or failed read) and save, a fresh
            // metadata sample; a transcript grown past what was read is
            // pending (MCR-332 review 18453, 3). An unchanged one is not
            // asked again; one not read is pending already
            let grown = read && {
                let now = path.metadata();
                self.counters.stats += 1;
                now.is_ok_and(|m| m.len() > item.observed_size)
            };
            if !unchanged
                && (item.behind || item.parser_version != PARSER_VERSION || !item.caught_up || grown)
            {
                pending_files += 1;
            }
            paths.push(path);
        }
        let present: std::collections::HashSet<_> = paths.iter().cloned().collect();
        let mut deleted: Vec<_> = self
            .files
            .keys()
            .filter(|p| !present.contains(*p))
            .cloned()
            .collect();
        // A walk with rows to delete checks as main's walk did, and only
        // then: it opens every transcript it skipped as unchanged, and any
        // error is an error of the walk, so it prunes nothing (MCR-332
        // review 18453, 1)
        if errors.is_empty() && !deleted.is_empty() {
            for path in &skipped {
                if let Err(e) = open_checked(path, &mut self.counters) {
                    errors.push(format!("{}: {e}", path.display()));
                }
            }
        }
        // A failed directory enumeration must not purge previously indexed
        // history; as on main, nor does a walk with any other error
        if errors.is_empty() {
            // In path order. A deletion waits up to SQLite's busy timeout
            // (3 s) for another writer, with the grant and index locks held:
            // none starts once the prune has run past `BUDGET`, so the
            // deletions of a walk wait at most that and one busy timeout;
            // the rest go in a later walk. One refused at once stops none
            // (MCR-332 reviews 18361, 2, 18446, 2 and 18453, 2)
            deleted.sort();
            let pruning = Instant::now();
            for path in deleted {
                if pruning.elapsed() >= BUDGET {
                    break;
                }
                // One that is there again as the walk would list it, a
                // regular file below this walk's roots with no symlink on
                // the way (a folder put back during the walk), is not
                // deleted (review 18453, 1); another home's rows are, and
                // one below a folder now a symlink, as on main
                let there = fs::symlink_metadata(&path);
                self.counters.stats += 1;
                let root = roots.iter().map(|(r, _)| home.join(r)).find(|r| path.starts_with(r));
                let counters = &mut self.counters;
                let listed = |root: PathBuf| {
                    path.ancestors().skip(1).take_while(|a| *a != root).all(|a| {
                        counters.stats += 1;
                        fs::symlink_metadata(a).is_ok_and(|m| m.is_dir())
                    })
                };
                match there {
                    Ok(m) if m.is_file() && root.is_some_and(listed) => continue,
                    Ok(_) => {}
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {}
                    Err(e) => {
                        errors.push(format!("{}: {e}", path.display()));
                        continue;
                    }
                }
                let generation = self.generation + 1;
                if let Some(db) = &mut self.database {
                    let deleted = db.transaction(|db| {
                        db.execute("DELETE FROM files WHERE path=?1", &[path.to_string_lossy().as_ref()])?;
                        db.execute("UPDATE analysis_meta SET generation=?1 WHERE id=1", &[&generation.to_string()])
                    });
                    if let Err(e) = deleted {
                        errors.push(e);
                        continue;
                    }
                }
                self.files.remove(&path);
                self.generation = generation;
            }
        }
        self.last_scan = chrono::Utc::now().timestamp_millis().max(0) as u64;
        self.scan_errors = errors.len();
        self.counters.walks += 1;
        self.counters.bytes_read += bytes_read;
        self.counters.walk_micros += began.elapsed().as_micros() as u64;
        self.walked = (errors.is_empty() && pending_files == 0).then(|| Walked { at: began, home: home.to_path_buf(), scanned: paths.len() });
        self.summarise(home, workspace, keep, errors, paths.len(), pending_files, bytes_read)
    }

    /// The snapshot of what the index holds, `keep`'s sessions only.
    #[allow(clippy::too_many_arguments)]
    fn summarise(
        &self,
        home: &Path,
        workspace: Option<&Path>,
        keep: impl Fn(&Session) -> bool,
        errors: Vec<String>,
        scanned_files: usize,
        pending_files: usize,
        bytes_read: u64,
    ) -> Snapshot {
        let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
        let mut rows: Vec<_> = self
            .files
            .values()
            .filter(|i| {
                !i.session.cwd.is_empty()
                    && workspace.is_none_or(|w| Path::new(&i.session.cwd).starts_with(w))
                    && keep(&i.session)
            })
            .map(|i| {
                let mut s = i.session.summary();
                let age = now - s.modified.min(now);
                if s.status == "working" && age > 120_000 {
                    s.status = "stale".into();
                }
                (s, i.revision)
            })
            .collect();
        rows.sort_by(|(a, _), (b, _)| b.modified.cmp(&a.modified)
            .then_with(|| a.provider.cmp(&b.provider))
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.source.cmp(&b.source)));
        let (sessions, revisions) = rows.into_iter().unzip();
        Snapshot {
            sessions,
            revisions,
            errors,
            cache_path: self
                .database_path
                .as_ref()
                .map(|p| p.to_string_lossy().into()),
            restored_files: self.restored_files,
            bytes_read,
            current_directory: std::env::current_dir()
                .ok()
                .filter(|p| p.starts_with(home))
                .unwrap_or_else(|| home.join("work"))
                .to_string_lossy()
                .into(),
            pending_files,
            scanned_files,
            // The walk's time, for a reused answer too (review 18446, 6)
            indexed_at: self.last_scan,
        }
    }
}
/// Opens a transcript only as a regular file: on unix without following a
/// symlink and without waiting (`O_NONBLOCK`), checked again once open, so a
/// named pipe put in an agent's folder never holds the index (MCR-149).
fn open_transcript(path: &Path) -> Result<File, String> {
    open_transcript_with(path, &mut ScanCounters::default()).map(|(file, _)| file)
}
/// What `read` asks of a transcript before reading it, and what main's walk
/// asked of every transcript, changed or not: its lstat (no symlink), the
/// guarded open and its fstat. A walk with rows to delete asks it of every
/// transcript it skipped as unchanged (MCR-332 review 18453, 1).
fn open_checked(path: &Path, counted: &mut ScanCounters) -> Result<(File, fs::Metadata), String> {
    let link = fs::symlink_metadata(path);
    counted.stats += 1;
    if link.map_err(|e| e.to_string())?.file_type().is_symlink() {
        return Err("Transcript replaced by a symlink".into());
    }
    open_transcript_with(path, counted)
}
/// `open_transcript` with the open file's metadata, asked once; `counted`
/// gets the open and the `fstat` that were made.
fn open_transcript_with(path: &Path, counted: &mut ScanCounters) -> Result<(File, fs::Metadata), String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    counted.opens += 1;
    let meta = file.metadata();
    counted.stats += 1;
    let meta = meta.map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Transcript is not a regular file".into());
    }
    Ok((file, meta))
}
pub fn events_before(path: &Path, provider: &str, before: u64) -> Result<Vec<Event>, String> {
    if fs::symlink_metadata(path)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("Transcript was replaced by a symlink".into());
    }
    let mut page = Indexed::new(path, provider);
    let mut reader = BufReader::new(open_transcript(path)?);
    let mut line = Vec::new();
    while page.session.event_count < before {
        line.clear();
        let n = std::io::Read::by_ref(&mut reader)
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if line.last() != Some(&b'\n') {
            if n as u64 > MAX_LINE {
                return Err("Transcript record exceeds 16 MiB".into());
            }
            break;
        }
        if let Ok(r) = serde_json::from_slice(&line) {
            page.row(r);
            page.session.pending_events.clear();
        }
    }
    Ok(page
        .session
        .events
        .into_iter()
        .filter(|e| e.seq <= before)
        .collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn persistent_fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let home =
            std::env::temp_dir().join(format!("mdviewer-sqlite-{name}-{}", std::process::id()));
        let transcript = home.join(".claude/projects/project/session.jsonl");
        fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        let cache = home.join("cache/index.sqlite");
        (home, transcript, cache)
    }
    fn append(path: &Path, row: Value) {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .unwrap();
        writeln!(file, "{row}").unwrap();
    }
    fn drain(index: &mut Index, home: &Path) -> Snapshot {
        for _ in 0..30 {
            let s = index.scan(home, None);
            assert!(s.errors.is_empty(), "{:?}", s.errors);
            if s.pending_files == 0 {
                return s;
            }
        }
        panic!("fixture did not finish indexing");
    }
    fn claude_usage(id: &str, input: u64) -> Value {
        json!({"type":"assistant","message":{"id":id,"model":"opus","usage":{"input_tokens":input,"output_tokens":1},"content":[{"type":"text","text":format!("reply {id}")}]}})
    }
    #[test]
    fn a_second_scan_inside_the_window_opens_no_file() {
        let (home, path, cache) = persistent_fixture("reuse");
        let other = home.join(".claude/projects/other/session-2.jsonl");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        for p in [&path, &other] {
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s","message":{"content":"first"}}));
        }
        let mut index = Index::shared();
        index.open_cache(&cache).unwrap();
        let first = index.scan(&home, None);
        assert_eq!(first.sessions.len(), 2);
        let after_first = index.counters();
        assert_eq!((after_first.walks, after_first.opens, after_first.stats), (1, 2, 8));
        append(&path, json!({"type":"user","message":{"content":"second"}}));
        // Inside the window: no walk, no metadata call, no file opened, and
        // the rows are those of the walk, by every caller, with its time
        std::thread::sleep(Duration::from_millis(5));
        let reused = index.scan(&home, None);
        assert_eq!(reused.indexed_at, first.indexed_at, "the walk's time (review 18446, 6)");
        let picked = index.scan_where(&home, None, |s| s.source == path.to_string_lossy());
        let now = index.counters();
        assert_eq!((now.walks, now.opens, now.stats, now.reused), (1, 2, 8, 2));
        assert_eq!(reused.scanned_files, 2);
        assert_eq!(reused.bytes_read, 0);
        assert_eq!(picked.sessions.len(), 1);
        assert_eq!(reused.revisions, first.revisions);
        assert!(reused.sessions.iter().all(|s| s.event_count == 1));
        // After it: one metadata call for the unchanged file, which is not
        // opened; the grown one is read (lstat, fstat) and sampled after
        index.reuse = Duration::ZERO;
        let next = index.scan(&home, None);
        let now = index.counters();
        assert_eq!((now.walks, now.opens, now.stats), (2, 3, 8 + 2 + 3));
        // Read and saved in the same walk, as on main: reloaded, saved, parked
        assert_eq!((now.reloads, now.checkpoints), (1, 3));
        assert!(index.files[&path].parked);
        let grown = next.sessions.iter().position(|s| s.source == path.to_string_lossy()).unwrap();
        assert_eq!(next.sessions[grown].event_count, 2);
        assert_ne!(next.revisions[grown], first.revisions[first.sessions.iter().position(|s| s.source == path.to_string_lossy()).unwrap()]);
        // Nothing changed: no file opened, two metadata calls, same revisions
        let quiet = index.scan(&home, None);
        let now = index.counters();
        assert_eq!((now.opens, now.stats), (3, 15));
        assert_eq!(quiet.revisions, next.revisions);
        // The reuse path never prunes: a deleted file stays until a walk
        index.reuse = SCAN_REUSE;
        index.scan(&home, None);
        fs::remove_file(&other).unwrap();
        assert_eq!(index.scan(&home, None).sessions.len(), 2);
        index.reuse = Duration::ZERO;
        assert_eq!(index.scan(&home, None).sessions.len(), 1);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn an_enumeration_error_keeps_the_files() {
        use std::os::unix::fs::PermissionsExt;
        let (home, path, cache) = persistent_fixture("enumeration");
        let other = home.join(".claude/projects/other/session-2.jsonl");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        for p in [&path, &other] {
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s","message":{"content":"kept"}}));
        }
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        assert_eq!(drain(&mut index, &home).sessions.len(), 2);
        let folder = other.parent().unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o000)).unwrap();
        let failed = index.scan(&home, None);
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!failed.errors.is_empty(), "the folder could be read");
        assert_eq!(failed.sessions.len(), 2);
        // A scan reusing that walk keeps them too, and so does the database
        index.reuse = SCAN_REUSE;
        assert_eq!(index.scan(&home, None).sessions.len(), 2);
        index.reuse = Duration::ZERO;
        // An ancestor of a root without search permission: the root's lookup
        // fails, which is not a root that is absent (review 18324, 1)
        let ancestor = home.join(".claude");
        fs::set_permissions(&ancestor, fs::Permissions::from_mode(0o000)).unwrap();
        let failed = index.scan(&home, None);
        fs::set_permissions(&ancestor, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(failed.errors.iter().any(|e| e.contains(".claude/projects")), "{:?}", failed.errors);
        assert_eq!(failed.sessions.len(), 2);
        assert_eq!(index.cached_events("claude", "s", 10).unwrap().unwrap().len(), 1);
        drop(index);
        let mut reopened = Index::default();
        reopened.open_cache(&cache).unwrap();
        assert_eq!(reopened.files.len(), 2);
        // A root that is not there is empty, not an error: its files go
        fs::remove_dir_all(&ancestor).unwrap();
        let gone = reopened.scan(&home, None);
        assert!(gone.errors.is_empty(), "{:?}", gone.errors);
        assert!(gone.sessions.is_empty());
        drop(reopened);
        fs::remove_dir_all(home).unwrap();
    }
    /// Event reads only read SQLite, as on main: none waits for another
    /// writer under the grant and index locks, and revocation is not held
    /// up (review 18324, 3).
    #[test]
    fn event_reads_do_not_wait_for_a_writer() {
        use crate::session_analysis::Grant;
        use crate::session_mcp::Service;
        use std::sync::{Arc, Mutex};
        const BOUND: Duration = Duration::from_millis(250);
        let (home, path, cache) = persistent_fixture("writer");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"start"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        append(&path, claude_usage("m1", 1));
        index.scan(&home, None);
        append(&path, json!({"type":"assistant","message":{"id":"m2","model":"opus","content":[{"type":"tool_use","id":"t1","name":"memory","input":{"note":"x"}}]}}));
        append(&path, claude_usage("m3", 1));
        index.scan(&home, None);
        assert!(!index.files[&path].dirty, "saved by the walk that read it");
        let count = index.files[&path].session.event_count;
        let mut other = Database::open(&cache, false, false).unwrap();
        other.batch("BEGIN IMMEDIATE").unwrap();
        let began = Instant::now();
        let events = index.analysis_events("claude", "s1", 0, 100).unwrap();
        let recent = index.cached_events("claude", "s1", count).unwrap().unwrap();
        let memory = index.memory_events("claude", "s1").unwrap();
        assert!(began.elapsed() < BOUND, "{:?}", began.elapsed());
        assert_eq!(events.iter().map(|e| e.seq).collect::<Vec<_>>(), (1..=count).collect::<Vec<_>>());
        assert_eq!(recent.iter().map(|e| e.seq).collect::<Vec<_>>(), (1..=count).collect::<Vec<_>>());
        assert_eq!(events.last().unwrap().text, "reply m3");
        assert_eq!(memory.len(), 1);
        // An MCP client reading that session while the grant is revoked
        let index = Arc::new(Mutex::new(index));
        let service = Arc::new(Service::default());
        *service.grant.lock().unwrap() = Grant { enabled: true, excerpts: true, ..Grant::default() };
        let began = Instant::now();
        service.call(&index, "test", "get_session", json!({"session":"claude:s1"})).unwrap();
        assert!(began.elapsed() < BOUND, "{:?}", began.elapsed());
        let reader = {
            let (service, index) = (service.clone(), index.clone());
            std::thread::spawn(move || {
                let mut answered = 0;
                while service.call(&index, "test", "get_session", json!({"session":"claude:s1"})).is_ok() {
                    answered += 1;
                }
                answered
            })
        };
        std::thread::sleep(Duration::from_millis(20));
        let began = Instant::now();
        service.revoke();
        assert!(began.elapsed() < BOUND, "{:?}", began.elapsed());
        assert!(reader.join().unwrap() > 0);
        other.batch("ROLLBACK").unwrap();
        drop(other);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }

    /// With another connection holding the write lock, a walk waits for
    /// SQLite's busy timeout once. A save that failed is an error, so, as on
    /// main, the walk prunes nothing; a walk with deletions only begins none
    /// after one that waited and failed (main waited for each, and again for
    /// its generation). A later walk saves and deletes (review 18361, 2).
    #[test]
    fn a_walk_waits_for_a_held_write_once() {
        let (home, _, cache) = persistent_fixture("held");
        let paths: Vec<_> = (0..12).map(|n| home.join(format!(".claude/projects/p{n}/s{n}.jsonl"))).collect();
        for (n, p) in paths.iter().enumerate() {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":format!("s{n}"),"message":{"content":"one"}}));
        }
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        let held_walk = |index: &mut Index| {
            let mut other = Database::open(&cache, false, false).unwrap();
            other.batch("BEGIN IMMEDIATE").unwrap();
            let began = Instant::now();
            let scan = index.scan(&home, None);
            let took = began.elapsed();
            other.batch("ROLLBACK").unwrap();
            assert_eq!(scan.errors.len(), 1, "{:?}", scan.errors);
            // One busy timeout (3 s)
            assert!(took < Duration::from_secs(6), "{took:?}");
            scan
        };
        // A transcript grows and four are gone: the save waits and fails
        append(&paths[0], json!({"type":"user","message":{"content":"two"}}));
        for p in &paths[8..] {
            fs::remove_file(p).unwrap();
        }
        let saving = held_walk(&mut index);
        assert!(saving.errors[0].starts_with("Persist"), "{:?}", saving.errors);
        assert!(index.files[&paths[0]].dirty);
        assert_eq!(index.files.len(), 12, "no deletion begun");
        // Released: the next walk saves and deletes
        let saved = index.scan(&home, None);
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        assert!(!index.files[&paths[0]].dirty);
        assert_eq!(index.files.len(), 8);
        // Deletions only: the first waits and fails, no other is begun
        for p in &paths[4..8] {
            fs::remove_file(p).unwrap();
        }
        let deleting = held_walk(&mut index);
        assert!(!deleting.errors[0].starts_with("Persist"), "{:?}", deleting.errors);
        assert_eq!(index.files.len(), 8);
        let released = index.scan(&home, None);
        assert!(released.errors.is_empty(), "{:?}", released.errors);
        assert_eq!(index.files.len(), 4);
        drop(index);
        let mut reopened = Index::default();
        reopened.open_cache(&cache).unwrap();
        assert_eq!(reopened.files.len(), 4);
        assert_eq!(reopened.files[&paths[0]].session.event_count, 2);
        drop(reopened);
        fs::remove_dir_all(home).unwrap();
    }
    /// A save that waited for another writer and failed stops no other
    /// save: the next transcript read in the walk is saved too, as on main
    /// (review 18435, 1).
    #[test]
    fn a_save_that_waited_and_failed_stops_no_other() {
        let (home, first, cache) = persistent_fixture("other");
        let second = home.join(".claude/projects/other/second.jsonl");
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        append(&first, json!({"type":"user","cwd":home.join("repo"),"sessionId":"a","message":{"content":"one"}}));
        append(&second, json!({"type":"user","cwd":home.join("repo"),"sessionId":"b","message":{"content":"one"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        let refused = first.to_string_lossy().to_string();
        index.database.as_mut().unwrap().batch(&format!("CREATE TRIGGER no_update BEFORE UPDATE ON files WHEN NEW.path='{refused}' BEGIN SELECT RAISE(ABORT,'rejected'); END;")).unwrap();
        // The refused one is newer, so it is read and saved first
        append(&second, json!({"type":"user","message":{"content":"two"}}));
        let older = std::time::SystemTime::now() - Duration::from_secs(60);
        fs::File::options().append(true).open(&second).unwrap().set_modified(older).unwrap();
        append(&first, json!({"type":"user","message":{"content":"two"}}));
        // Another writer holds the lock for 200 ms: the first save waits, then is refused
        let (taken, held) = std::sync::mpsc::channel();
        let writer = {
            let cache = cache.clone();
            std::thread::spawn(move || {
                let mut other = Database::open(&cache, false, false).unwrap();
                other.batch("BEGIN IMMEDIATE").unwrap();
                taken.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(200));
                other.batch("ROLLBACK").unwrap();
            })
        };
        held.recv().unwrap();
        let began = Instant::now();
        let scan = index.scan(&home, None);
        assert!(began.elapsed() >= Duration::from_millis(100), "the first save waited");
        writer.join().unwrap();
        assert_eq!(scan.errors.len(), 1, "{:?}", scan.errors);
        assert!(scan.errors[0].contains(&refused), "{:?}", scan.errors);
        assert!(!index.files[&second].dirty, "saved");
        assert_eq!(index.cached_events("claude", "b", 10).unwrap().unwrap().len(), 2);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// Only a complete walk of the same home is reused: one that left a
    /// transcript pending or had an error is not, so the Journal's retry
    /// while ingestion is pending walks and gets the rows, as on main
    /// (review 18446, 3); another home walks (review 18446, 5).
    #[test]
    fn only_a_complete_walk_of_the_same_home_is_reused() {
        let (home, first, _) = persistent_fixture("complete");
        let second = home.join(".claude/projects/other/second.jsonl");
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        append(&second, json!({"type":"user","cwd":home.join("repo"),"sessionId":"b","message":{"content":"one"}}));
        let older = std::time::SystemTime::now() - Duration::from_secs(60);
        fs::File::options().append(true).open(&second).unwrap().set_modified(older).unwrap();
        append(&first, json!({"type":"user","cwd":home.join("repo"),"sessionId":"a","message":{"content":"one"}}));
        let mut index = Index::shared();
        // The first transcript's read spends the walk's time: the second is pending
        index.slow = Some((first.clone(), BUDGET + Duration::from_millis(50)));
        let partial = index.scan(&home, None);
        index.slow = None;
        assert_eq!((partial.pending_files, partial.sessions.len()), (1, 1));
        // The retry, inside the window, walks and gets both rows
        let retry = index.scan(&home, None);
        assert_eq!(index.counters().walks, 2);
        assert_eq!((retry.pending_files, retry.sessions.len()), (0, 2));
        // Complete: reused
        index.scan(&home, None);
        assert_eq!((index.counters().walks, index.counters().reused), (2, 1));
        // Another home walks, and answers with its own sessions
        let (other, transcript, _) = persistent_fixture("complete-other");
        append(&transcript, json!({"type":"user","cwd":other.join("repo"),"sessionId":"c","message":{"content":"one"}}));
        let elsewhere = index.scan(&other, None);
        assert_eq!(index.counters().walks, 3);
        assert_eq!(elsewhere.sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["c"]);
        // A walk with an error is not reused
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            append(&transcript, json!({"type":"user","message":{"content":"two"}}));
            fs::set_permissions(&transcript, fs::Permissions::from_mode(0o000)).unwrap();
            // Past the window of the complete walk before it
            index.reuse = Duration::ZERO;
            let failed = index.scan(&other, None);
            index.reuse = SCAN_REUSE;
            fs::set_permissions(&transcript, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(failed.errors.len(), 1, "{:?}", failed.errors);
            let walks = index.counters().walks;
            let next = index.scan(&other, None);
            assert_eq!(index.counters().walks, walks + 1);
            assert!(next.errors.is_empty(), "{:?}", next.errors);
        }
        fs::remove_dir_all(other).unwrap();
        fs::remove_dir_all(home).unwrap();
    }
    /// A transcript replaced by a shorter one between its lstat and its read
    /// is not pending once read, in the snapshot nor in the coverage: the
    /// fresh sample after the save decides, not the lstat (review 18446, 4).
    #[test]
    fn a_transcript_replaced_before_its_read_is_not_pending() {
        let (home, first, cache) = persistent_fixture("replaced");
        let second = home.join(".claude/projects/other/second.jsonl");
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        let line = |id: &str, text: &str| format!("{}\n", json!({"type":"user","cwd":home.join("repo"),"sessionId":id,"message":{"content":text}}));
        fs::write(&first, line("a", "one")).unwrap();
        fs::write(&second, line("b", "one")).unwrap();
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        // The second grows (seen so at discovery) and is older; the first,
        // newer, is read first and slowly: meanwhile the second is replaced
        // by a shorter transcript
        append(&second, json!({"type":"user","message":{"content":"two"}}));
        let older = std::time::SystemTime::now() - Duration::from_secs(60);
        fs::File::options().append(true).open(&second).unwrap().set_modified(older).unwrap();
        append(&first, json!({"type":"user","message":{"content":"two"}}));
        index.slow = Some((first.clone(), Duration::from_millis(400)));
        let replacing = {
            let (second, text) = (second.clone(), line("b", "x"));
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(150));
                let replacement = second.with_extension("new");
                fs::write(&replacement, text).unwrap();
                fs::rename(&replacement, &second).unwrap();
            })
        };
        let scan = index.scan(&home, None);
        replacing.join().unwrap();
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(index.files[&second].observed_size, fs::metadata(&second).unwrap().len(), "the replacement was read");
        assert_eq!(scan.pending_files, 0);
        assert_eq!(index.analysis_coverage()["pendingFiles"], 0);
        assert_eq!(index.cached_events("claude", "b", 10).unwrap().unwrap().iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["x"]);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A deletion refused for another reason than a busy database stops no
    /// other: with a writer held for 200 ms and the first of three
    /// deletions refused, the walk makes the other two (review 18446, 2).
    #[test]
    fn a_refused_deletion_stops_no_other() {
        let (home, _, cache) = persistent_fixture("refused-deletion");
        let paths: Vec<_> = (0..3).map(|n| home.join(format!(".claude/projects/p{n}/s{n}.jsonl"))).collect();
        for (n, p) in paths.iter().enumerate() {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":format!("s{n}"),"message":{"content":"one"}}));
        }
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        let refused = paths[0].to_string_lossy().to_string();
        index.database.as_mut().unwrap().batch(&format!("CREATE TRIGGER no_delete BEFORE DELETE ON files WHEN OLD.path='{refused}' BEGIN SELECT RAISE(ABORT,'refused'); END;")).unwrap();
        for p in &paths {
            fs::remove_file(p).unwrap();
        }
        let (taken, held) = std::sync::mpsc::channel();
        let writer = {
            let cache = cache.clone();
            std::thread::spawn(move || {
                let mut other = Database::open(&cache, false, false).unwrap();
                other.batch("BEGIN IMMEDIATE").unwrap();
                taken.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(200));
                other.batch("ROLLBACK").unwrap();
            })
        };
        held.recv().unwrap();
        let scan = index.scan(&home, None);
        writer.join().unwrap();
        assert_eq!(scan.errors.len(), 1, "{:?}", scan.errors);
        assert!(scan.errors[0].contains("refused"), "{:?}", scan.errors);
        assert_eq!(index.files.keys().cloned().collect::<Vec<_>>(), [paths[0].clone()]);
        index.database.as_mut().unwrap().batch("DROP TRIGGER no_delete;").unwrap();
        assert!(index.scan(&home, None).errors.is_empty());
        assert!(index.files.is_empty());
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A walk with rows to delete opens every transcript it skipped as
    /// unchanged, as main's walk opened every transcript; an ordinary walk
    /// opens none. A missing transcript with every other one readable is
    /// pruned (review 18453, 1).
    #[test]
    fn only_a_walk_with_rows_to_delete_opens_the_unchanged() {
        let (home, _, cache) = persistent_fixture("prune-check");
        let paths: Vec<_> = (0..3).map(|n| home.join(format!(".claude/projects/p{n}/s{n}.jsonl"))).collect();
        for (n, p) in paths.iter().enumerate() {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":format!("s{n}"),"message":{"content":"one"}}));
        }
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        let before = index.counters();
        index.scan(&home, None);
        let quiet = index.counters();
        assert_eq!((quiet.opens - before.opens, quiet.stats - before.stats), (0, 3), "one lstat each");
        fs::remove_file(&paths[2]).unwrap();
        let pruning = index.scan(&home, None);
        assert!(pruning.errors.is_empty(), "{:?}", pruning.errors);
        assert!(!index.files.contains_key(&paths[2]));
        let after = index.counters();
        // Two lstats in the walk; for the two skipped, lstat, open and fstat;
        // the candidate's lstat
        assert_eq!((after.opens - quiet.opens, after.stats - quiet.stats), (2, 2 + 4 + 1));
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A transcript unchanged but made unreadable stops a prune, as on main:
    /// the walk reports its error and begins no deletion, so under a held
    /// writer it does not wait (review 18446, 1, which 18447 had accepted as
    /// R1; ruling 18454 withdraws it).
    #[cfg(unix)]
    #[test]
    fn an_unreadable_unchanged_transcript_prunes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let (home, path, cache) = persistent_fixture("permission-only");
        let gone = home.join(".claude/projects/other/gone.jsonl");
        fs::create_dir_all(gone.parent().unwrap()).unwrap();
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"one"}}));
        append(&gone, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s2","message":{"content":"one"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        fs::remove_file(&gone).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        let mut other = Database::open(&cache, false, false).unwrap();
        other.batch("BEGIN IMMEDIATE").unwrap();
        let began = Instant::now();
        let scan = index.scan(&home, None);
        let took = began.elapsed();
        other.batch("ROLLBACK").unwrap();
        drop(other);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(scan.errors.len(), 1, "{:?}", scan.errors);
        assert!(scan.errors[0].contains("ermission"), "{:?}", scan.errors);
        assert!(took < Duration::from_secs(1), "{took:?}");
        assert!(index.files.contains_key(&gone), "pruned nothing");
        assert!(index.scan(&home, None).errors.is_empty());
        assert!(!index.files.contains_key(&gone));
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A transcript that is there again when the walk would delete its row
    /// (its folder put back while the walk read another) is not deleted
    /// (review 18453, 1).
    #[test]
    fn a_transcript_back_before_its_deletion_is_kept() {
        let (home, first, cache) = persistent_fixture("back");
        let back = home.join(".claude/projects/other/back.jsonl");
        fs::create_dir_all(back.parent().unwrap()).unwrap();
        append(&back, json!({"type":"user","cwd":home.join("repo"),"sessionId":"c","message":{"content":"one"}}));
        append(&first, json!({"type":"user","cwd":home.join("repo"),"sessionId":"a","message":{"content":"one"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        // The folder is moved aside before the walk and back while it reads
        let aside = home.join("aside");
        fs::rename(back.parent().unwrap(), &aside).unwrap();
        append(&first, json!({"type":"user","message":{"content":"two"}}));
        index.slow = Some((first.clone(), Duration::from_millis(300)));
        let restoring = {
            let (aside, folder) = (aside.clone(), back.parent().unwrap().to_path_buf());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                fs::rename(&aside, &folder).unwrap();
            })
        };
        let scan = index.scan(&home, None);
        restoring.join().unwrap();
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert!(index.files.contains_key(&back), "kept");
        assert_eq!(index.cached_events("claude", "c", 10).unwrap().unwrap().len(), 1);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A transcript below a folder that became a symlink is not listed and
    /// is not there as the walk would list it: its row is deleted, as on
    /// main (review 18453, 1).
    #[cfg(unix)]
    #[test]
    fn a_transcript_below_a_symlinked_folder_is_pruned() {
        let (home, first, cache) = persistent_fixture("symlinked");
        let folder = home.join(".claude/projects/other");
        let linked = folder.join("linked.jsonl");
        fs::create_dir_all(&folder).unwrap();
        for (p, id) in [(&first, "a"), (&linked, "b")] {
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":id,"message":{"content":"one"}}));
        }
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        let elsewhere = home.join("elsewhere");
        fs::rename(&folder, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
        assert!(fs::metadata(&linked).unwrap().is_file());
        let scan = index.scan(&home, None);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert!(!index.files.contains_key(&linked));
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// The review's case: one project folder swapped for a staged one while
    /// the walk reads another transcript. B, skipped as unchanged, is gone
    /// and C, not listed, is back: the walk prunes nothing, as main
    /// (review 18453, 1).
    #[test]
    fn a_folder_restored_during_the_walk_keeps_its_transcripts() {
        let (home, first, cache) = persistent_fixture("restore");
        let project = home.join(".claude/projects/other");
        fs::create_dir_all(&project).unwrap();
        let (b, c) = (project.join("b.jsonl"), project.join("c.jsonl"));
        for (p, id) in [(&b, "b"), (&c, "c")] {
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":id,"message":{"content":"one"}}));
        }
        append(&first, json!({"type":"user","cwd":home.join("repo"),"sessionId":"a","message":{"content":"one"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        // C staged outside the listed project; B stays in it
        let staged = home.join("stage/other");
        fs::create_dir_all(&staged).unwrap();
        fs::rename(&c, staged.join("c.jsonl")).unwrap();
        append(&first, json!({"type":"user","message":{"content":"two"}}));
        index.slow = Some((first.clone(), Duration::from_millis(300)));
        let swapping = {
            let (project, staged, aside) = (project.clone(), staged.clone(), home.join("aside"));
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                fs::rename(&project, &aside).unwrap();
                fs::rename(&staged, &project).unwrap();
            })
        };
        let scan = index.scan(&home, None);
        swapping.join().unwrap();
        assert!(scan.errors.iter().any(|e| e.contains("b.jsonl")), "{:?}", scan.errors);
        assert!(index.files.contains_key(&c), "kept");
        assert_eq!(index.cached_events("claude", "c", 10).unwrap().unwrap().len(), 1);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// Deletions stop once the prune has run past `BUDGET`: a foreign writer
    /// that takes the database for 1 s, then again for 2.1 s, costs the walk
    /// at most the budget and one busy timeout, and later walks delete the
    /// rest (review 18453, 2).
    #[test]
    fn deletions_stop_past_the_budget() {
        let (home, kept, cache) = persistent_fixture("budget");
        append(&kept, json!({"type":"user","cwd":home.join("repo"),"sessionId":"k","message":{"content":"one"}}));
        let paths: Vec<_> = (0..20).map(|n| home.join(format!(".claude/projects/p{n}/s{n}.jsonl"))).collect();
        for (n, p) in paths.iter().enumerate() {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":format!("s{n}"),"message":{"content":"one"}}));
        }
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        for p in &paths {
            fs::remove_file(p).unwrap();
        }
        let (taken, held) = std::sync::mpsc::channel();
        let writer = {
            let cache = cache.clone();
            std::thread::spawn(move || {
                let mut other = Database::open(&cache, false, false).unwrap();
                other.batch("BEGIN IMMEDIATE").unwrap();
                taken.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(1000));
                other.batch("ROLLBACK").unwrap();
                std::thread::sleep(Duration::from_millis(20));
                // Taken again (it may wait for a deletion that got in first)
                other.batch("BEGIN IMMEDIATE").unwrap();
                std::thread::sleep(Duration::from_millis(2100));
                other.batch("ROLLBACK").unwrap();
            })
        };
        held.recv().unwrap();
        let began = Instant::now();
        index.scan(&home, None);
        let took = began.elapsed();
        assert!(took < BUDGET + Duration::from_secs(3) + Duration::from_millis(250), "{took:?}");
        assert!(index.files.len() >= 20, "at most one deletion: {} rows", index.files.len());
        writer.join().unwrap();
        // Later walks delete the rest
        drain(&mut index, &home);
        assert_eq!(index.files.keys().collect::<Vec<_>>(), [&kept]);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A transcript that grows past what was read while its save waits is
    /// pending, as on main (a fresh sample after the save): the walk is not
    /// reused, and the retry gets the new event (review 18453, 3).
    #[test]
    fn growth_during_a_save_is_pending() {
        let (home, path, cache) = persistent_fixture("grows");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"one"}}));
        let mut index = Index::shared();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        // Past the window of the drain's complete walk
        index.walked = None;
        append(&path, json!({"type":"user","message":{"content":"two"}}));
        let (taken, held) = std::sync::mpsc::channel();
        let writer = {
            let (cache, path) = (cache.clone(), path.clone());
            std::thread::spawn(move || {
                let mut other = Database::open(&cache, false, false).unwrap();
                other.batch("BEGIN IMMEDIATE").unwrap();
                taken.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(100));
                append(&path, json!({"type":"user","message":{"content":"three"}}));
                std::thread::sleep(Duration::from_millis(110));
                other.batch("ROLLBACK").unwrap();
            })
        };
        held.recv().unwrap();
        let walks = index.counters().walks;
        let scan = index.scan(&home, None);
        writer.join().unwrap();
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.sessions[0].event_count, 2);
        assert_eq!(scan.pending_files, 1);
        // The retry, inside the window, walks and gets the third event
        let retry = index.scan(&home, None);
        assert_eq!(index.counters().walks, walks + 2);
        assert_eq!((retry.sessions[0].event_count, retry.pending_files), (3, 0));
        assert_eq!(index.cached_events("claude", "s1", 10).unwrap().unwrap().len(), 3);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A walk with a read error prunes nothing, as on main: under a held
    /// writer it begins no deletion, so it does not wait (review 18435, 3).
    #[cfg(unix)]
    #[test]
    fn a_read_error_prunes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let (home, path, cache) = persistent_fixture("unreadable");
        let gone = home.join(".claude/projects/other/gone.jsonl");
        fs::create_dir_all(gone.parent().unwrap()).unwrap();
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"one"}}));
        append(&gone, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s2","message":{"content":"one"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        fs::remove_file(&gone).unwrap();
        append(&path, json!({"type":"user","message":{"content":"two"}}));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        let mut other = Database::open(&cache, false, false).unwrap();
        other.batch("BEGIN IMMEDIATE").unwrap();
        let began = Instant::now();
        let scan = index.scan(&home, None);
        let took = began.elapsed();
        other.batch("ROLLBACK").unwrap();
        drop(other);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(scan.errors.len(), 1, "{:?}", scan.errors);
        assert!(scan.errors[0].contains("ermission"), "{:?}", scan.errors);
        assert!(took < Duration::from_secs(1), "{took:?}");
        assert!(index.files.contains_key(&gone), "pruned nothing");
        let next = index.scan(&home, None);
        assert!(next.errors.is_empty(), "{:?}", next.errors);
        assert!(!index.files.contains_key(&gone));
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A transcript replaced by a copy with the same content and time keeps
    /// its revision (the Journal resends nothing, as main's row hash), while
    /// the generation moves: its stored history is replaced (review 18435, 4).
    #[test]
    fn a_replacement_with_the_same_content_keeps_the_revision() {
        let (home, path, cache) = persistent_fixture("copy");
        append(&path, json!({"type":"user","timestamp":"2026-01-01T00:00:00Z","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"the same"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        let first = drain(&mut index, &home);
        let generation = index.generation;
        let copy = path.with_extension("copy");
        fs::copy(&path, &copy).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        fs::File::options().append(true).open(&copy).unwrap().set_modified(modified).unwrap();
        fs::rename(&copy, &path).unwrap();
        let replaced = index.scan(&home, None);
        assert!(replaced.errors.is_empty(), "{:?}", replaced.errors);
        assert!(!index.files[&path].dirty && !index.files[&path].reset, "read and saved");
        assert_eq!(serde_json::to_value(&replaced.sessions).unwrap(), serde_json::to_value(&first.sessions).unwrap());
        assert_eq!(replaced.revisions, first.revisions);
        assert!(index.generation > generation);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// The counters count what happened: no save without a database, and
    /// no open (nor `fstat`) for a transcript that could not be opened
    /// (review 18435, 5).
    #[cfg(unix)]
    #[test]
    fn counters_count_only_what_happened() {
        use std::os::unix::fs::PermissionsExt;
        let (home, path, _) = persistent_fixture("counted");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"one"}}));
        let mut index = Index::default();
        let first = index.scan(&home, None);
        assert!(first.errors.is_empty(), "{:?}", first.errors);
        let c = index.counters();
        // The walk's lstat; read's lstat, open and fstat; the sample after it
        assert_eq!((c.opens, c.stats, c.checkpoints), (1, 4, 0));
        append(&path, json!({"type":"user","message":{"content":"two"}}));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        let refused = index.scan(&home, None);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(refused.errors.len(), 1, "{:?}", refused.errors);
        let d = index.counters();
        // The walk's lstat, read's lstat and the sample; the open failed
        assert_eq!((d.opens - c.opens, d.stats - c.stats), (0, 3));
        fs::remove_dir_all(home).unwrap();
    }
    /// A transcript whose save failed is read again by the next walk, though
    /// its file did not change, and saved then: the one-lstat skip passes
    /// over no unsaved read (MCR-332 round 5, a).
    #[test]
    fn a_save_that_failed_is_made_by_the_next_walk() {
        let (home, path, cache) = persistent_fixture("retry");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"one"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        index.database.as_mut().unwrap().batch("CREATE TRIGGER no_update BEFORE UPDATE ON files BEGIN SELECT RAISE(ABORT,'rejected'); END;").unwrap();
        append(&path, json!({"type":"user","message":{"content":"two"}}));
        let refused = index.scan(&home, None);
        assert!(refused.errors.iter().any(|e| e.starts_with("Persist")), "{:?}", refused.errors);
        assert!(index.files[&path].dirty);
        assert_eq!(refused.sessions[0].event_count, 2, "shown, not saved");
        index.database.as_mut().unwrap().batch("DROP TRIGGER no_update;").unwrap();
        let before = index.counters();
        let saved = index.scan(&home, None);
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        let after = index.counters();
        assert_eq!((after.opens - before.opens, after.checkpoints - before.checkpoints), (1, 1));
        assert!(!index.files[&path].dirty && index.files[&path].parked);
        assert_eq!(saved.pending_files, 0);
        drop(index);
        let mut reopened = Index::default();
        reopened.open_cache(&cache).unwrap();
        assert_eq!(reopened.files[&path].session.event_count, 2);
        assert_eq!(reopened.cached_events("claude", "s1", 10).unwrap().unwrap().len(), 2);
        drop(reopened);
        fs::remove_dir_all(home).unwrap();
    }
    /// A save writes the generation the scan moved and moves it no further:
    /// a change moves it once, a read that changes no row (an unfinished
    /// record, saved all the same) not at all (MCR-332 round 5, b).
    #[test]
    fn a_save_keeps_the_generation() {
        use std::io::Write;
        let (home, path, cache) = persistent_fixture("generation");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"one"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        let saved = |index: &mut Index| index.database.as_mut().unwrap().rows("SELECT generation FROM analysis_meta WHERE id=1", &[]).unwrap()[0][0].parse::<u64>().unwrap();
        let generation = index.generation;
        assert_eq!(saved(&mut index), generation);
        let checkpoints = index.counters().checkpoints;
        append(&path, json!({"type":"user","message":{"content":"two"}}));
        index.scan(&home, None);
        assert_eq!(index.counters().checkpoints, checkpoints + 1);
        assert_eq!((index.generation, saved(&mut index)), (generation + 1, generation + 1));
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{\"type\":\"user\",").unwrap();
        file.set_modified(modified).unwrap();
        drop(file);
        index.scan(&home, None);
        assert_eq!(index.counters().checkpoints, checkpoints + 2, "read and saved");
        assert_eq!((index.generation, saved(&mut index)), (generation + 1, generation + 1));
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A changed transcript the walk did not read (its time was spent)
    /// counts as pending, in the snapshot and in the analysis coverage: one
    /// that grew, shrank or was replaced (MCR-332 review 18418, 1).
    #[test]
    fn a_changed_file_not_read_counts_as_pending() {
        let (home, slow, cache) = persistent_fixture("behind");
        let target = home.join(".claude/projects/other/target.jsonl");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        let line = |text: &str| format!("{}\n", json!({"type":"user","cwd":home.join("repo"),"sessionId":"t","message":{"content":text}}));
        append(&slow, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s","message":{"content":"one"}}));
        fs::write(&target, line("aaaa") + &line("bbbb")).unwrap();
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        let older = std::time::SystemTime::now() - Duration::from_secs(3600);
        let age = |p: &Path| fs::File::options().append(true).open(p).unwrap().set_modified(older).unwrap();
        // The slow transcript (newer, read first) spends the walk's time
        let behind = |index: &mut Index| {
            append(&slow, json!({"type":"user","message":{"content":"more"}}));
            index.slow = Some((slow.clone(), BUDGET + Duration::from_millis(50)));
            let scan = index.scan(&home, None);
            index.slow = None;
            assert!(scan.errors.is_empty(), "{:?}", scan.errors);
            (scan.pending_files, index.analysis_coverage()["pendingFiles"].as_u64().unwrap())
        };
        let shown = |index: &Index| index.files[&target].session.event_count;
        // Shrank
        fs::write(&target, line("cccc")).unwrap();
        age(&target);
        assert_eq!(behind(&mut index), (1, 1));
        assert_eq!(shown(&index), 2, "not read");
        assert_eq!(drain(&mut index, &home).pending_files, 0);
        assert_eq!(shown(&index), 1);
        assert_eq!(index.analysis_coverage()["pendingFiles"], 0);
        // Replaced by a file of the same length and time
        let replacement = target.with_extension("new");
        fs::write(&replacement, line("dddd")).unwrap();
        age(&replacement);
        age(&target);
        fs::rename(&replacement, &target).unwrap();
        assert_eq!(behind(&mut index), (1, 1));
        drain(&mut index, &home);
        assert_eq!(index.analysis_coverage()["pendingFiles"], 0);
        assert_eq!(index.cached_events("claude", "t", 10).unwrap().unwrap().iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["dddd"]);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A row gets a new revision, and the generation moves, for what it
    /// shows: not for a record the parser skips, and once for a reset, not
    /// again while its save is refused and retried (review 18361, 3). The
    /// save that replaces the stored history at last moves the generation,
    /// not the revision (review 18435, 2).
    #[test]
    fn only_what_a_row_shows_moves_its_revision() {
        use std::io::Write;
        let (home, path, cache) = persistent_fixture("shown");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"first"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        let first = drain(&mut index, &home);
        let generation = index.generation;
        // A record the parser skips, with the time kept
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{}", json!({"type":"progress","data":{"message":"working"}})).unwrap();
        file.set_modified(modified).unwrap();
        drop(file);
        let skipped = index.scan(&home, None);
        assert!(skipped.errors.is_empty(), "{:?}", skipped.errors);
        assert_eq!(index.files[&path].observed_size, fs::metadata(&path).unwrap().len(), "read");
        assert_eq!(serde_json::to_value(&skipped.sessions).unwrap(), serde_json::to_value(&first.sessions).unwrap());
        assert_eq!(skipped.revisions, first.revisions);
        assert_eq!(index.generation, generation);
        // A reset whose save SQLite refuses: one new revision
        index.database.as_mut().unwrap().batch("CREATE TRIGGER no_insert BEFORE INSERT ON files BEGIN SELECT RAISE(ABORT,'rejected'); END;
            CREATE TRIGGER no_update BEFORE UPDATE ON files BEGIN SELECT RAISE(ABORT,'rejected'); END;").unwrap();
        let replacement = path.with_extension("new");
        fs::write(&replacement, format!("{}\n", json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"replaced"}}))).unwrap();
        fs::rename(&replacement, &path).unwrap();
        let reset = index.scan(&home, None);
        assert!(reset.errors.iter().any(|e| e.contains("rejected")), "{:?}", reset.errors);
        assert_ne!(reset.revisions, first.revisions);
        assert!(index.generation > generation);
        let generation = index.generation;
        // Retried and refused again, then saved: the row is the same
        let retried = index.scan(&home, None);
        assert!(retried.errors.iter().any(|e| e.contains("rejected")), "{:?}", retried.errors);
        assert_eq!(retried.revisions, reset.revisions);
        assert_eq!(index.generation, generation);
        index.database.as_mut().unwrap().batch("DROP TRIGGER no_insert; DROP TRIGGER no_update;").unwrap();
        let saved = index.scan(&home, None);
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        assert!(!index.files[&path].dirty && !index.files[&path].reset);
        assert_eq!(saved.revisions, reset.revisions);
        assert_eq!(index.generation, generation + 1, "the replacing save");
        let stored = index.database.as_mut().unwrap().rows("SELECT generation FROM analysis_meta WHERE id=1", &[]).unwrap()[0][0].clone();
        assert_eq!(stored, (generation + 1).to_string());
        assert_eq!(index.cached_events("claude", "s1", 10).unwrap().unwrap().iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["replaced"]);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A record the parser takes that changes nothing the row shows (the
    /// same record again) keeps the revision and the generation (review
    /// 18395, 3).
    #[test]
    fn a_record_that_changes_nothing_keeps_the_revision() {
        let (home, path, cache) = persistent_fixture("same");
        let record = json!({"type":"user","timestamp":"2026-01-01T00:00:00Z","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"the same words"}});
        append(&path, record.clone());
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        let first = drain(&mut index, &home);
        let generation = index.generation;
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        append(&path, record);
        fs::File::options().append(true).open(&path).unwrap().set_modified(modified).unwrap();
        let again = index.scan(&home, None);
        assert_eq!(index.files[&path].observed_size, fs::metadata(&path).unwrap().len(), "read");
        assert_eq!(serde_json::to_value(&again.sessions).unwrap(), serde_json::to_value(&first.sessions).unwrap());
        assert_eq!(again.revisions, first.revisions);
        assert_eq!(index.generation, generation);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// Bytes of an unfinished record with the time kept change no row: the
    /// revision and the generation stay (review 18324, 6).
    #[test]
    fn an_unfinished_append_keeps_the_revision() {
        use std::io::Write;
        let (home, path, cache) = persistent_fixture("unfinished");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"done"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        let first = drain(&mut index, &home);
        let generation = index.generation;
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{\"type\":\"user\",").unwrap();
        file.set_modified(modified).unwrap();
        let partial = index.scan(&home, None);
        assert_eq!(partial.revisions, first.revisions);
        assert_eq!(index.generation, generation);
        file.write_all(b"\"message\":{\"content\":\"more\"}}\n").unwrap();
        drop(file);
        let finished = index.scan(&home, None);
        assert_ne!(finished.revisions, first.revisions);
        assert!(index.generation > generation);
        assert_eq!(finished.sessions[0].event_count, first.sessions[0].event_count + 1, "{:?}", index.detail("claude", "s1").unwrap().unwrap().events.iter().map(|e| (e.seq, e.kind.clone(), e.text.clone())).collect::<Vec<_>>());
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// The index file of 0.2.3 opens, and what this build writes is what
    /// 0.2.3 reads: no schema change, the same checkpoint keys (MCR-332).
    #[test]
    fn an_older_index_file_still_opens() {
        let (home, path, cache) = persistent_fixture("older");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"from 0.2.3"}}));
        let line = fs::metadata(&path).unwrap().len();
        // As 0.2.3 (v0.2.3, sessions.rs:1045-1056) made it, with its checkpoint of that line
        let mut reading = Indexed::new(&path, "claude");
        reading.read(&path, None, &mut ScanCounters::default()).unwrap();
        let mut old = serde_json::to_value(&reading).unwrap();
        old["session"]["events"] = json!([]);
        fs::create_dir_all(cache.parent().unwrap()).unwrap();
        {
            let mut db = Database::open(&cache, false, false).unwrap();
            db.batch("PRAGMA journal_mode=WAL;
                CREATE TABLE files(path TEXT PRIMARY KEY, checkpoint TEXT NOT NULL);
                CREATE TABLE events(path TEXT NOT NULL REFERENCES files(path) ON DELETE CASCADE, seq INTEGER NOT NULL, body TEXT NOT NULL, PRIMARY KEY(path,seq));
                CREATE TABLE analysis_meta(id INTEGER PRIMARY KEY, generation INTEGER NOT NULL);
                INSERT INTO analysis_meta VALUES(1,41);
                PRAGMA user_version=1;").unwrap();
            db.execute("INSERT INTO files(path,checkpoint) VALUES(?1,?2)", &[path.to_string_lossy().as_ref(), &old.to_string()]).unwrap();
        }
        let mut index = Index::shared();
        index.open_cache(&cache).unwrap();
        assert_eq!(index.generation, 41);
        assert_eq!(index.files[&path].offset, line);
        append(&path, claude_usage("m1", 4));
        let shown = index.scan(&home, None);
        assert!(shown.errors.is_empty(), "{:?}", shown.errors);
        assert_eq!(shown.sessions[0].usage.input, 4);
        assert_eq!(shown.sessions[0].event_count, 2);
        let db = index.database.as_mut().unwrap();
        assert_eq!(db.rows("PRAGMA user_version", &[]).unwrap()[0][0], "1");
        let tables = db.rows("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name", &[]).unwrap();
        assert_eq!(tables.concat(), ["analysis_meta", "events", "files"]);
        let written: Value = serde_json::from_str(&db.rows("SELECT checkpoint FROM files", &[]).unwrap()[0][0]).unwrap();
        let mut keys: Vec<_> = written.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        // The fields of 0.2.3's Indexed that it saves
        assert_eq!(keys, ["calls", "caught_up", "cumulative", "has_records", "identity", "modified", "observed_size", "offset", "parser_version", "prefix_hash", "records", "session", "tail_hash"]);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    #[test]
    fn sqlite_restart_reuses_checkpoints_and_usage_deduplication() {
        let (home, path, cache) = persistent_fixture("restart");
        append(
            &path,
            json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"Build a persistent index"}}),
        );
        let usage = json!({"type":"assistant","message":{"id":"m1","model":"opus","usage":{"input_tokens":10,"output_tokens":3},"content":[{"type":"text","text":"working"}]}});
        append(&path, usage.clone());
        let mut first = Index::default();
        first.open_cache(&cache).unwrap();
        let initial = drain(&mut first, &home);
        assert!(initial.bytes_read > 0);
        assert_eq!(initial.sessions[0].usage.input, 10);
        assert!(first.files[&path].parked);
        assert!(first.files[&path].records.is_empty() && first.files[&path].session.events.is_empty());
        assert_eq!(first.detail("claude", "s1").unwrap().unwrap().events.back().unwrap().text, "working");
        drop(first);
        let mut second = Index::default();
        second.open_cache(&cache).unwrap();
        let warm = drain(&mut second, &home);
        assert_eq!(warm.restored_files, 1);
        assert_eq!(warm.bytes_read, 0);
        assert_eq!(warm.sessions[0].usage.input, 10);
        assert!(second.files[&path].parked);
        assert!(second.files[&path].records.is_empty() && second.files[&path].session.events.is_empty());
        append(&path, usage);
        append(
            &path,
            json!({"type":"assistant","message":{"id":"m2","model":"opus","usage":{"input_tokens":7,"output_tokens":2}}}),
        );
        let update = drain(&mut second, &home);
        assert_eq!(update.sessions[0].usage.input, 17);
        assert_eq!(update.sessions[0].usage.output, 5);
        let detail = second.detail("claude", "s1").unwrap().unwrap();
        assert_eq!(detail.events.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["Build a persistent index", "working"]);
        assert!(second.files[&path].session.events.is_empty());
        assert!(!second
            .cached_events("claude", "s1", 100)
            .unwrap()
            .unwrap()
            .is_empty());
        drop(second);
        fs::remove_dir_all(home).unwrap();
    }
    #[test]
    fn sqlite_pages_survive_restart_and_truncation_removes_old_events() {
        let (home, path, cache) = persistent_fixture("history");
        for n in 0..620 {
            append(
                &path,
                json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":format!("user message number {n}")}}),
            );
        }
        let mut first = Index::default();
        first.open_cache(&cache).unwrap();
        drain(&mut first, &home);
        drop(first);
        let mut second = Index::default();
        second.open_cache(&cache).unwrap();
        let page = second.cached_events("claude", "s1", 320).unwrap().unwrap();
        assert_eq!(page.len(), 300);
        assert_eq!(page[0].seq, 21);
        let detail = second.detail("claude", "s1").unwrap().unwrap();
        assert_eq!(detail.events.len(), 300);
        assert_eq!(detail.events.front().unwrap().seq, 321);
        fs::write(&path, b"").unwrap();
        append(
            &path,
            json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"replacement session"}}),
        );
        drain(&mut second, &home);
        let page = second.cached_events("claude", "s1", 1000).unwrap().unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].text, "replacement session");
        second.clear_cache().unwrap();
        drop(second);
        let mut third = Index::default();
        third.open_cache(&cache).unwrap();
        assert!(third.files.is_empty());
        drop(third);
        fs::remove_dir_all(home).unwrap();
    }
    #[test]
    fn sqlite_partial_lines_resume_and_deleted_files_are_pruned() {
        let (home, path, cache) = persistent_fixture("partial");
        append(
            &path,
            json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"complete first message"}}),
        );
        {
            use std::io::Write;
            fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(b"{\"type\":\"user\"")
                .unwrap();
        }
        let mut first = Index::default();
        first.open_cache(&cache).unwrap();
        drain(&mut first, &home);
        drop(first);
        let mut second = Index::default();
        second.open_cache(&cache).unwrap();
        assert_eq!(drain(&mut second, &home).bytes_read, 0);
        {
            use std::io::Write;
            fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(b",\"message\":{\"content\":\"completed second message\"}}\n")
                .unwrap();
        }
        assert_eq!(drain(&mut second, &home).sessions[0].event_count, 2);
        fs::remove_file(path).unwrap();
        assert!(drain(&mut second, &home).sessions.is_empty());
        drop(second);
        let mut third = Index::default();
        third.open_cache(&cache).unwrap();
        assert!(third.files.is_empty());
        drop(third);
        fs::remove_dir_all(home).unwrap();
    }
    #[test]
    fn human_forks_are_not_subagents_and_directory_history_is_retained() {
        let mut i = Indexed::new(Path::new("fork.jsonl"), "codex");
        i.row(json!({"type":"session_meta","payload":{"id":"fork","cwd":"/work/root","thread_source":"user","source":"vscode","forked_from_id":"parent"}}));
        i.row(json!({"type":"turn_context","payload":{"cwd":"/work/repo/worktree","model":"m"}}));
        assert_eq!(i.session.origin, "human");
        assert_eq!(i.session.parent_id, None);
        assert_eq!(i.session.forked_from.as_deref(), Some("parent"));
        assert_eq!(i.session.directories.len(), 2);
    }
    #[test]
    fn windows_transcript_directories_are_preserved() {
        let mut i = Indexed::new(Path::new("windows.jsonl"), "codex");
        i.row(json!({"type":"session_meta","payload":{"id":"s","cwd":r"C:\Users\me\repo"}}));
        i.row(json!({"type":"turn_context","payload":{"cwd":r"C:\Users\me\repo\worktree"}}));
        assert_eq!(i.session.cwd, r"C:\Users\me\repo\worktree");
        assert!(i.session.directories.contains(r"C:\Users\me\repo"));
        assert!(i.session.directories.contains(r"C:\Users\me\repo\worktree"));
    }
    #[test]
    fn claude_counts_messages_not_fragments() {
        let mut i = Indexed::new(Path::new("a.jsonl"), "claude");
        for output in [4, 4, 9, 4, 9] {
            i.row(json!({"type":"assistant","message":{"id":"m1","model":"opus","usage":{"input_tokens":2,"cache_read_input_tokens":20,"cache_creation_input_tokens":5,"output_tokens":output}}}));
        }
        assert_eq!(i.session.usage.input, 27);
        assert_eq!(i.session.usage.output, 9);
    }
    #[test]
    fn a_codex_response_the_cache_missed_after_a_pause_is_a_cold_wakeup() {
        let mut x = Indexed::new(Path::new("x.jsonl"), "codex");
        let reply = |at: &str, input: u64, cached: u64| json!({"timestamp":at,"type":"event_msg","payload":{"type":"token_count",
            "info":{"last_token_usage":{"input_tokens":input,"cached_input_tokens":cached}}}});
        x.row(reply("2026-01-01T10:00:00Z", 50_000, 0));
        x.row(reply("2026-01-01T10:01:00Z", 60_000, 50_000));
        // A miss without a pause has another cause
        x.row(reply("2026-01-01T10:02:00Z", 60_000, 1_000));
        // A pause the cache survived
        x.row(reply("2026-01-01T11:30:00Z", 61_000, 60_000));
        assert_eq!(x.session.context.cold_wakeups, 0);
        x.row(reply("2026-01-01T19:30:00Z", 62_000, 2_000));
        // The same response reported again
        x.row(reply("2026-01-01T19:30:01Z", 62_000, 2_000));
        let ctx = &x.session.context;
        assert_eq!((ctx.cold_wakeups, ctx.cold_tokens, ctx.cache_ttl), (1, 60_000, 0));
        assert_eq!(ctx.cache_at, millis("2026-01-01T19:30:01Z"));
        // After a compaction the prompt is new: the miss is not the pause's
        x.row(json!({"timestamp":"2026-01-02T09:00:00Z","type":"compacted","payload":{"message":"compacted"}}));
        x.row(reply("2026-01-02T09:00:30Z", 9_000, 0));
        assert_eq!(x.session.context.cold_wakeups, 1);
    }
    #[test]
    fn context_size_tool_output_and_skills_come_from_the_records() {
        let mut c = Indexed::new(Path::new("a.jsonl"), "claude");
        let turn = |id: &str, read: u64, side: bool| json!({"type":"assistant","isSidechain":side,"message":{"id":id,"model":"opus","usage":{"input_tokens":10,"cache_read_input_tokens":read,"output_tokens":1},
            "content":[{"type":"tool_use","id":format!("call-{id}"),"name":if id == "m2" { "Skill" } else { "Read" },"input":{"skill":"deploy","file_path":"/x"}}]}});
        c.row(turn("m1", 1_000, false));
        c.row(turn("m1", 1_000, false));
        c.row(json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"call-m1","content":"0123456789"}]}}));
        c.row(turn("m2", 9_000, false));
        c.row(json!({"type":"user","isCompactSummary":true,"message":{"content":"summary of the work so far"}}));
        assert_eq!(c.session.context.now, 9_010, "a summary alone leaves the last measured size");
        c.row(json!({"type":"system","subtype":"compact_boundary","compactMetadata":{"preTokens":9_010,"postTokens":700}}));
        assert_eq!(c.session.context.now, 700, "the size after a compaction is the one the boundary records");
        c.row(json!({"type":"system","subtype":"compact_boundary","compactMetadata":{"preTokens":9_010}}));
        c.row(json!({"type":"user","isCompactSummary":true,"message":{"content":"x".repeat(400)}}));
        assert_eq!(c.session.context.now, 100, "without a recorded size it is estimated from the summary");
        c.row(turn("m3", 50_000, true));
        c.row(turn("m4", 3_000, false));
        let ctx = &c.session.context;
        // A subagent's turn inside the file is not this session's context
        assert_eq!((ctx.first, ctx.peak, ctx.now, ctx.compactions), (1_010, 9_010, 3_010, 2));
        assert_eq!(ctx.tool_bytes.get("Read"), Some(&10));
        assert_eq!(ctx.skills.get("deploy"), Some(&1), "a skill is counted when invoked, not when a file mentions it");

        let mut x = Indexed::new(Path::new("b.jsonl"), "codex");
        x.row(json!({"type":"response_item","payload":{"type":"function_call","name":"shell","call_id":"c1","arguments":"{}"}}));
        x.row(json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"abcd"}}));
        x.row(json!({"type":"event_msg","payload":{"type":"token_count","info":{"model_context_window":272000,"last_token_usage":{"input_tokens":40000},"total_token_usage":{"input_tokens":90000,"output_tokens":5}}}}));
        x.row(json!({"type":"compacted","payload":{"message":"compacted"}}));
        let ctx = &x.session.context;
        assert_eq!((ctx.now, ctx.window, ctx.compactions), (40_000, 272_000, 1));
        assert_eq!(ctx.tool_bytes.get("shell"), Some(&4));
    }
    /// Qwen Code (MCR-287): the keys of its records as 0.29 writes them; the
    /// words are synthetic. The prompt count holds the cached part and the
    /// candidates count the thoughts: neither is added again. A repeated
    /// uuid counts once and says nothing new
    #[test]
    fn qwen_counts_responses_not_repeated_records() {
        let mut i = Indexed::new(Path::new("0b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl"), "qwen");
        let reply = |uuid: &str, at: &str, prompt: u64, cached: u64, candidates: u64, thoughts: u64, calls: bool| {
            let mut parts = vec![json!({"text":"reasoning","thought":true}), json!({"text":"an answer"})];
            if calls {
                parts.push(json!({"functionCall":{"name":"read_file","args":{"file_path":"/x"},"id":format!("call-{uuid}")}}));
            }
            json!({"type":"assistant","uuid":uuid,"sessionId":"s","timestamp":at,"cwd":"/work","model":"qwen3-coder-plus","contextWindowSize":1_000_000,
                "usageMetadata":{"promptTokenCount":prompt,"cachedContentTokenCount":cached,"candidatesTokenCount":candidates,"thoughtsTokenCount":thoughts,"totalTokenCount":prompt+candidates},
                "message":{"role":"model","parts":parts}})
        };
        i.row(json!({"type":"user","uuid":"u1","timestamp":"2026-01-01T10:00:00Z","cwd":"/work","message":{"role":"user","parts":[{"text":"Fix the login bug"}]}}));
        i.row(reply("r1", "2026-01-01T10:00:01Z", 100, 0, 10, 4, true));
        assert_eq!(i.session.status, "working", "a response that calls a tool is followed by more work");
        i.row(reply("r1", "2026-01-01T10:00:02Z", 100, 0, 10, 4, true));
        i.row(reply("r2", "2026-01-01T10:00:03Z", 200, 90, 20, 8, false));
        assert_eq!((i.session.usage.input, i.session.usage.cached, i.session.usage.output, i.session.usage.reasoning, i.session.usage.cache_write), (300, 90, 30, 12, 0));
        assert_eq!(i.session.models.get("qwen3-coder-plus").map(|u| u.input), Some(300));
        assert_eq!(i.session.title, "Fix the login bug");
        assert_eq!(i.session.status, "idle", "a response that calls no tool ends the turn");
        assert_eq!(i.session.tools.get("read_file"), Some(&1), "a repeated record calls no tool again");
        let kinds: Vec<&str> = i.session.events.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["user", "assistant", "tool", "assistant"], "a thought part is not an event, a repeated record emits none");
    }
    #[test]
    fn qwen_context_tool_output_and_skills_come_from_the_records() {
        let mut i = Indexed::new(Path::new("q.jsonl"), "qwen");
        let reply = |uuid: &str, at: &str, prompt: u64, cached: u64, name: &str, args: Value| json!({"type":"assistant","uuid":uuid,"timestamp":at,"cwd":"/work","model":"qwen3-coder-plus","contextWindowSize":1_000_000,
            "usageMetadata":{"promptTokenCount":prompt,"cachedContentTokenCount":cached,"candidatesTokenCount":5,"thoughtsTokenCount":2,"totalTokenCount":prompt+5},
            "message":{"role":"model","parts":[{"functionCall":{"name":name,"args":args,"id":format!("call-{uuid}")}}]}});
        let result = |uuid: &str, call: &str, at: &str, status: &str, output: &str| json!({"type":"tool_result","uuid":uuid,"timestamp":at,"toolCallResult":{"callId":call,"status":status},
            "message":{"role":"user","parts":[{"functionResponse":{"id":call,"name":"read_file","response":{"output":output}}}]}});
        i.row(reply("r1", "2026-01-01T10:00:00Z", 1_000, 0, "read_file", json!({"file_path":"/x"})));
        i.row(result("t1", "call-r1", "2026-01-01T10:00:01Z", "success", "0123456789"));
        i.row(reply("r2", "2026-01-01T10:01:00Z", 9_000, 1_000, "skill", json!({"skill":"deploy"})));
        // A pause the cache did not survive; the same response reported again counts once
        i.row(reply("r3", "2026-01-01T19:00:00Z", 9_500, 500, "read_file", json!({"file_path":"/y"})));
        i.row(reply("r3", "2026-01-01T19:00:01Z", 9_500, 500, "read_file", json!({"file_path":"/y"})));
        i.row(result("t3", "call-r3", "2026-01-01T19:00:02Z", "error", "no such file"));
        let ctx = &i.session.context;
        assert_eq!((ctx.first, ctx.peak, ctx.now, ctx.window, ctx.compactions), (1_000, 9_500, 9_500, 1_000_000, 0));
        assert_eq!(ctx.tool_bytes.get("read_file"), Some(&22), "bytes of what the tools returned, matched by call id");
        assert_eq!(ctx.skills.get("deploy"), Some(&1));
        assert_eq!((ctx.cold_wakeups, ctx.cold_tokens, ctx.cache_ttl), (1, 9_000, 0));
        let err = i.session.events.iter().find(|e| e.kind == "result" && e.fact.as_ref().is_some_and(|f| f.call_id == "call-r3")).unwrap();
        assert_eq!(err.fact.as_ref().unwrap().explicit_error, Some(true));
    }
    /// MCR-287 review: a subagent's model response is written only as
    /// telemetry. Its usage joins the session's totals and per-model totals,
    /// deduplicated by response_id, and touches nothing else: no context,
    /// turns, events or status. A telemetry record without subagent_id is the
    /// main chain's, already counted from its assistant record. Words are synthetic
    #[test]
    fn qwen_subagent_usage_comes_from_telemetry_into_the_totals_only() {
        let mut i = Indexed::new(Path::new("q.jsonl"), "qwen");
        let tele = |rid: &str, sub: Option<&str>, input: u64, cached: u64, output: u64, thoughts: u64| {
            let mut event = json!({"event.name":"qwen-code.api_response","response_id":rid,"model":"qwen4-max","status_code":200,
                "input_token_count":input,"cached_content_token_count":cached,"output_token_count":output,"thoughts_token_count":thoughts,"total_token_count":input+output,
                "response_text":"words that are never kept"});
            if let Some(s) = sub {
                event["subagent_id"] = json!(s);
                event["subagent_name"] = json!("worker");
            }
            json!({"type":"system","subtype":"ui_telemetry","uuid":format!("t-{rid}"),"timestamp":"2026-01-01T10:00:00Z","systemPayload":{"uiEvent":event}})
        };
        i.row(json!({"type":"assistant","uuid":"r1","timestamp":"2026-01-01T10:00:00Z","cwd":"/work","model":"qwen3-coder-plus","contextWindowSize":1_000_000,
            "usageMetadata":{"promptTokenCount":100,"cachedContentTokenCount":0,"candidatesTokenCount":10,"thoughtsTokenCount":4,"totalTokenCount":110},
            "message":{"role":"model","parts":[{"text":"an answer"}]}}));
        // The main chain's own telemetry: never counted, the assistant record holds it
        i.row(tele("resp-main-1", None, 100, 0, 10, 4));
        i.row(tele("resp-empty", Some(""), 999, 0, 9, 0));
        // Two subagent responses; the first reported twice counts once
        i.row(tele("resp-sub-1", Some("s1"), 73_413, 0, 1_437, 1_068));
        i.row(tele("resp-sub-1", Some("s1"), 73_413, 0, 1_437, 1_068));
        i.row(tele("resp-sub-2", Some("s1"), 74_896, 73_407, 97, 33));
        // Other events and snapshots say nothing of usage
        i.row(json!({"type":"system","subtype":"ui_telemetry","systemPayload":{"uiEvent":{"event.name":"qwen-code.tool_call","subagent_id":"s1","input_token_count":999}}}));
        i.row(json!({"type":"system","subtype":"file_history_snapshot","systemPayload":{"uiEvent":{"event.name":"qwen-code.api_response","subagent_id":"s1","input_token_count":999}}}));
        let u = &i.session.usage;
        assert_eq!((u.input, u.cached, u.output, u.reasoning, u.cache_write), (148_409, 73_407, 1_544, 1_105, 0), "cached and thoughts are parts, never added again");
        assert_eq!(i.session.models.get("qwen4-max").map(|m| (m.input, m.cached, m.output, m.reasoning)), Some((148_309, 73_407, 1_534, 1_101)));
        assert_eq!(i.session.models.get("qwen3-coder-plus").map(|m| m.input), Some(100));
        // The context, the events and the status are the assistant record's alone
        let ctx = &i.session.context;
        assert_eq!((ctx.first, ctx.peak, ctx.now, ctx.window, ctx.compactions, ctx.cold_wakeups), (100, 100, 100, 1_000_000, 0, 0));
        assert_eq!(i.session.status, "idle");
        assert!(i.session.tools.is_empty());
        let kinds: Vec<&str> = i.session.events.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["assistant"]);
        assert!(i.session.events.iter().all(|e| !e.text.contains("words that are never kept")));
    }
    /// MCR-285 review 18019, 5: a subagent response without a response id is
    /// told apart by its call's execution id (scoped to its subagent), so two
    /// add up and a replay adds nothing; one with neither id is not counted.
    /// 6: an assistant record without usage, seen again, calls no tool again;
    /// a later record of the same uuid with its counts adds them once
    #[test]
    fn qwen_records_count_once_without_response_ids_or_usage() {
        let mut i = Indexed::new(Path::new("q.jsonl"), "qwen");
        let tele = |uuid: &str, ids: Value, input: u64| {
            let mut event = json!({"event.name":"qwen-code.api_response","subagent_id":"s1","model":"qwen4-max","input_token_count":input,"output_token_count":1});
            for (k, v) in ids.as_object().unwrap() {
                event[k] = v.clone();
            }
            json!({"type":"system","subtype":"ui_telemetry","uuid":uuid,"timestamp":"2026-01-01T10:00:00Z","systemPayload":{"uiEvent":event}})
        };
        i.row(tele("t1", json!({"response_id":"","execution_id":"x1"}), 100));
        i.row(tele("t2", json!({"response_id":"","execution_id":"x2"}), 200));
        i.row(tele("t1", json!({"response_id":"","execution_id":"x1"}), 100));
        i.row(tele("t3", json!({"execution_id":"x2", "subagent_id":"s2"}), 400));
        assert_eq!(i.session.usage.input, 700, "two calls add up, a replay adds nothing, another subagent's call is its own");
        i.row(tele("t4", json!({"response_id":""}), 999));
        assert_eq!(i.session.usage.input, 700, "a response with no id at all cannot be deduplicated and is not counted");
        let reply = |usage: Option<u64>, at: &str| {
            let mut r = json!({"type":"assistant","uuid":"r1","timestamp":at,"cwd":"/work","model":"qwen3-coder-plus",
                "message":{"role":"model","parts":[{"functionCall":{"name":"read_file","args":{"file_path":"/x"},"id":"call-r1"}}]}});
            if let Some(input) = usage {
                r["usageMetadata"] = json!({"promptTokenCount":input,"cachedContentTokenCount":0,"candidatesTokenCount":5,"thoughtsTokenCount":0,"totalTokenCount":input+5});
            }
            r
        };
        i.row(reply(None, "2026-01-01T10:00:01Z"));
        i.row(reply(None, "2026-01-01T10:00:02Z"));
        assert_eq!(i.session.tools.get("read_file"), Some(&1), "a record seen again without usage calls no tool again");
        i.row(reply(Some(50), "2026-01-01T10:00:03Z"));
        // Seen again hours later: had its response counted twice, it would
        // look like a cold wakeup
        i.row(reply(Some(50), "2026-01-01T19:00:00Z"));
        assert_eq!(i.session.tools.get("read_file"), Some(&1));
        assert_eq!((i.session.usage.input, i.session.context.now, i.session.context.cold_wakeups), (750, 50, 0), "the later counts are added once, its response counts once");
        let kinds: Vec<&str> = i.session.events.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["tool"]);
    }
    /// MCR-285 review 18019, 8: Qwen's writer records notifications as
    /// `type: user` with `provenance: system`: no title and no user event
    #[test]
    fn a_qwen_notification_is_not_the_persons_prompt() {
        let mut i = Indexed::new(Path::new("q.jsonl"), "qwen");
        i.row(json!({"type":"user","uuid":"n1","timestamp":"2026-01-01T10:00:00Z","provenance":"system","message":{"role":"user","parts":[{"text":"Background work completed"}]}}));
        i.row(json!({"type":"user","uuid":"u1","timestamp":"2026-01-01T10:00:01Z","provenance":"real_user","message":{"role":"user","parts":[{"text":"Fix the login bug"}]}}));
        assert_eq!(i.session.title, "Fix the login bug");
        let users: Vec<&str> = i.session.events.iter().filter(|e| e.kind == "user").map(|e| e.text.as_str()).collect();
        assert_eq!(users, ["Fix the login bug"]);
    }
    /// MCR-287 slice 3: a compression counts once per uuid, sets the context
    /// it left (the recorded count, else the summary estimate) and marks the
    /// next response's cache miss as no cold wakeup. The usage figures are
    /// untouched. Words are synthetic
    #[test]
    fn qwen_compactions_set_the_context_and_count_once() {
        let mut i = Indexed::new(Path::new("q.jsonl"), "qwen");
        let reply = |uuid: &str, at: &str, prompt: u64, cached: u64| json!({"type":"assistant","uuid":uuid,"timestamp":at,"cwd":"/work","model":"qwen3-coder-plus","contextWindowSize":1_000_000,
            "usageMetadata":{"promptTokenCount":prompt,"cachedContentTokenCount":cached,"candidatesTokenCount":5,"thoughtsTokenCount":2,"totalTokenCount":prompt+5},
            "message":{"role":"model","parts":[{"text":"an answer"}]}});
        let compression = |uuid: &str, at: &str, info: Value, history: Value| json!({"type":"system","subtype":"chat_compression","uuid":uuid,"timestamp":at,"cwd":"/work",
            "systemPayload":{"info":info,"compressedHistory":history,"contextPrefixLength":1,"summaryPrefixLength":1,"completedToolCallIds":[]}});
        i.row(reply("r1", "2026-01-01T10:00:00Z", 9_000, 0));
        let info = json!({"originalTokenCount":9_000,"newTokenCount":1_200,"newTokenCountIsEstimated":true,"compressionStatus":1,"triggerReason":"manual","summaryPrefixLength":1});
        let history = json!([{"role":"user","parts":[{"text":"the summary"}]}]);
        i.row(compression("c1", "2026-01-01T10:05:00Z", info.clone(), history.clone()));
        i.row(compression("c1", "2026-01-01T10:05:00Z", info, history));
        let ctx = &i.session.context;
        assert_eq!((ctx.compactions, ctx.now, ctx.peak, ctx.first, ctx.after_compaction), (1, 1_200, 9_000, 9_000, true));
        // the response after the compression: its cache miss is no cold wakeup
        i.row(reply("r2", "2026-01-01T19:00:00Z", 1_300, 100));
        let ctx = &i.session.context;
        assert_eq!((ctx.now, ctx.cold_wakeups, ctx.after_compaction, ctx.compactions), (1_300, 0, false, 1));
        // a second compression without counts: the summary's length estimates it
        let no_counts = json!({"originalTokenCount":1_300,"compressionStatus":1,"summaryPrefixLength":1});
        i.row(compression("c2", "2026-01-01T19:05:00Z", no_counts, json!([{"role":"user","parts":[{"text":"x".repeat(400)}]}])));
        let ctx = &i.session.context;
        assert_eq!((ctx.compactions, ctx.now), (2, 100));
        // No marker event: the record holds no message, and empty-text events are skipped
        assert!(i.session.events.iter().all(|e| e.kind != "memory"));
        assert_eq!(i.session.usage.input, 10_300);
    }
    #[test]
    fn qwen_scan_indexes_only_the_chats_conversations() {
        let home = std::env::temp_dir().join(format!("mdviewer-qwen-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let chats = home.join(".qwen/projects/-work-app/chats");
        fs::create_dir_all(chats.join("subagents/0b8c9630-d8ae-4b6f-a765-44266a0929e0")).unwrap();
        let id = "1b8c9630-d8ae-4b6f-a765-44266a0929e0";
        let row = json!({"type":"user","uuid":"u1","sessionId":id,"timestamp":"2026-01-01T10:00:00Z","cwd":"/work/app","message":{"role":"user","parts":[{"text":"Fix the login bug"}]}});
        append(&chats.join(format!("{id}.jsonl")), row.clone());
        // The read path parses telemetry too: a subagent's usage reaches the totals
        append(&chats.join(format!("{id}.jsonl")), json!({"type":"system","subtype":"ui_telemetry","uuid":"t1","timestamp":"2026-01-01T10:00:01Z","systemPayload":{"uiEvent":{"event.name":"qwen-code.api_response","response_id":"resp-sub-1","subagent_id":"s1","model":"qwen4-max","input_token_count":500,"cached_content_token_count":0,"output_token_count":20,"thoughts_token_count":5}}}));
        // The read path parses a compression too: the compaction reaches the figures
        append(&chats.join(format!("{id}.jsonl")), json!({"type":"system","subtype":"chat_compression","uuid":"c1","timestamp":"2026-01-01T10:00:02Z","systemPayload":{"info":{"originalTokenCount":500,"newTokenCount":100,"compressionStatus":1},"compressedHistory":[],"summaryPrefixLength":0}}));
        append(&chats.join("notes.jsonl"), row.clone());
        append(&chats.join("subagents/0b8c9630-d8ae-4b6f-a765-44266a0929e0/2b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl"), row.clone());
        // MCR-285 review 18019, 7: a chats folder nested deeper under the project is no conversation of it
        let archive = home.join(".qwen/projects/-work-app/memory/archive/chats");
        fs::create_dir_all(&archive).unwrap();
        append(&archive.join("3b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl"), row);
        let mut index = Index::default();
        let s = drain(&mut index, &home);
        let qwen: Vec<&Session> = s.sessions.iter().filter(|x| x.provider == "qwen").collect();
        assert_eq!(qwen.len(), 1, "only the conversation under chats, not a note, a subagent's file or an archive");
        assert_eq!((qwen[0].id.as_str(), qwen[0].origin.as_str(), qwen[0].title.as_str()), (id, "human", "Fix the login bug"));
        assert_eq!((qwen[0].usage.input, qwen[0].usage.output), (500, 20));
        assert_eq!((qwen[0].context.compactions, qwen[0].context.now), (1, 100));
        let _ = fs::remove_dir_all(&home);
    }
    #[test]
    fn a_request_after_the_cache_expired_is_a_cold_wakeup() {
        let mut c = Indexed::new(Path::new("a.jsonl"), "claude");
        let ask = |at: &str| json!({"type":"user","timestamp":at,"message":{"content":"go on"}});
        let reply = |id: &str, at: &str, read: u64, written: u64, kind: &str| json!({"type":"assistant","timestamp":at,"message":{"id":id,"model":"opus",
            "usage":{"input_tokens":10,"cache_read_input_tokens":read,"cache_creation_input_tokens":written,"output_tokens":1,"cache_creation":{kind:written}}}});
        c.row(ask("2026-11-16T10:00:00Z"));
        c.row(reply("m1", "2026-11-16T10:00:05Z", 0, 1_000, "ephemeral_5m_input_tokens"));
        // Within five minutes: served from the cache
        c.row(ask("2026-11-16T10:04:00Z"));
        c.row(reply("m2", "2026-11-16T10:04:30Z", 1_000, 100, "ephemeral_5m_input_tokens"));
        // Asked ten minutes later: everything is read again. The reply's repeated row counts once
        c.row(ask("2026-11-16T10:14:30Z"));
        c.row(reply("m3", "2026-11-16T10:20:00Z", 0, 1_200, "ephemeral_1h_input_tokens"));
        c.row(reply("m3", "2026-11-16T10:20:01Z", 0, 1_200, "ephemeral_1h_input_tokens"));
        // The cache now lives an hour: 40 minutes later it is still warm
        c.row(ask("2026-11-16T11:00:00Z"));
        c.row(reply("m4", "2026-11-16T11:00:10Z", 1_200, 0, "ephemeral_1h_input_tokens"));
        // A slow answer is not a wakeup: the request went out in time
        c.row(ask("2026-11-16T11:59:00Z"));
        c.row(reply("m5", "2026-11-16T12:10:00Z", 1_200, 50, "ephemeral_1h_input_tokens"));
        // Just past the hour by the recorded times, yet served from the cache: not counted
        c.row(ask("2026-11-16T13:11:00Z"));
        c.row(reply("m6", "2026-11-16T13:11:10Z", 1_250, 30, "ephemeral_1h_input_tokens"));
        let ctx = &c.session.context;
        assert_eq!((ctx.cold_wakeups, ctx.cold_tokens, ctx.cache_ttl), (1, 1_210, 3600));
        assert_eq!(ctx.cache_at, millis("2026-11-16T13:11:10Z"));
    }
    #[test]
    fn codex_cumulative_and_records_not_added_together() {
        let mut i = Indexed::new(Path::new("a.jsonl"), "codex");
        i.row(json!({"type":"session_meta","payload":{"id":"child","cwd":"/work","parent_thread_id":"parent"}}));
        i.row(json!({"type":"session_meta","payload":{"id":"parent","cwd":"/work"}}));
        assert_eq!(i.session.id, "child");
        for _ in 0..2 {
            i.row(json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"output_tokens":5}}}}));
        }
        assert!(!i.session.usage_known);
        for thread in ["parent", "child", "child"] {
            i.row(json!({"type":"token_usage_record","payload":{"thread_id":thread,"response_id":"r1","usage":{"input_tokens":20,"output_tokens":3}}}));
        }
        assert_eq!(i.session.usage.input, 20);
        assert_eq!(i.session.usage.output, 3);
    }
    #[test]
    fn task_titles_survive_reminders_and_standard_names_are_not_tickets() {
        let mut i = Indexed::new(Path::new("a.jsonl"), "codex");
        for text in [
            "<environment_context>context</environment_context>",
            "Build a dashboard for CORE-123 with UTF-8",
            "<system-reminder>notification</system-reminder>",
        ] {
            i.row(json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}}));
        }
        assert_eq!(i.session.title, "Build a dashboard for CORE-123 with UTF-8");
        assert_eq!(
            i.session.tickets.iter().cloned().collect::<Vec<_>>(),
            vec!["CORE-123"]
        );
    }
    #[test]
    fn cumulative_counter_reset_is_a_new_usage_epoch() {
        let mut i = Indexed::new(Path::new("a.jsonl"), "codex");
        for input in [100, 100, 20, 30] {
            i.row(json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":input}}}}));
        }
        assert_eq!(i.session.usage.input, 130);
    }
    #[test]
    fn history_pages_reach_events_outside_the_recent_window() {
        let path = std::env::temp_dir().join(format!(
            "mdviewer-history-test-{}.jsonl",
            std::process::id()
        ));
        let rows = (1..=620)
            .map(|n| {
                json!({"type":"user","message":{"content":format!("message {n}")}}).to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        fs::write(&path, rows).unwrap();
        let recent = events_before(&path, "claude", 620).unwrap();
        assert_eq!(recent.first().unwrap().seq, 321);
        let earlier = events_before(&path, "claude", 320).unwrap();
        assert_eq!(earlier.first().unwrap().seq, 21);
        assert_eq!(earlier.last().unwrap().seq, 320);
        let first = events_before(&path, "claude", 20).unwrap();
        assert_eq!(first.len(), 20);
        assert_eq!(first[0].text, "message 1");
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn partial_record_is_retried_and_truncation_resets() {
        let path = std::env::temp_dir().join(format!(
            "mdviewer-session-test-{}.jsonl",
            std::process::id()
        ));
        fs::write(&path, b"{\"type\":\"user\"").unwrap();
        let mut i = Indexed::new(&path, "claude");
        i.read(&path, None, &mut ScanCounters::default()).unwrap();
        assert_eq!(i.offset, 0);
        fs::write(
            &path,
            b"{\"type\":\"user\",\"message\":{\"content\":\"CORE-123 hello\"}}\n",
        )
        .unwrap();
        i.read(&path, None, &mut ScanCounters::default()).unwrap();
        i.read(&path, None, &mut ScanCounters::default()).unwrap();
        assert_eq!(i.session.event_count, 1);
        assert!(i.session.tickets.contains("CORE-123"));
        fs::write(&path, b"{}\n").unwrap();
        i.read(&path, None, &mut ScanCounters::default()).unwrap();
        assert_eq!(i.session.event_count, 0);
        fs::remove_file(path).unwrap();
    }

    /// MCR-149: a named pipe named like a transcript does not hold the
    /// index; it is refused as no regular file.
    #[cfg(unix)]
    #[test]
    fn a_named_pipe_is_not_read_as_a_transcript() {
        let dir = std::env::temp_dir().join(format!("mcr-index-pipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pipe = dir.join("0b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl");
        let c = std::ffi::CString::new(pipe.display().to_string()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut index = Indexed::new(&pipe, "claude");
            let _ = tx.send((index.read(&pipe, None, &mut ScanCounters::default()).is_err(), events_before(&pipe, "claude", 1).is_err()));
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the index waited on a pipe"), (true, true));
    }
}
