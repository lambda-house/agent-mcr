//! Local transcript index. No credential/config files, symlinks, or transcript writes.
use crate::session_db::Database;
use crate::transcripts::{antigravity_transcript_id, qwen_chat_id, qwen_person, Records};
/// Antigravity's sessions (`sessions/antigravity.rs`).
pub mod antigravity {
    include!("sessions/antigravity.rs");
}
/// OpenCode's sessions (`sessions/opencode.rs`). Included, not a file
/// module: the examples take this file by `#[path]`, where a child module's
/// file would be looked for elsewhere
pub mod opencode {
    include!("sessions/opencode.rs");
}
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
/// 10 separates message mentions from tool output for Profile, including
/// earlier messages outside the recent event window. Bumping this rebuilds
/// the stored figures from every transcript once.
pub const PARSER_VERSION: u32 = 10;
pub fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
        if records == Records::Antigravity {
            let cached = n("cache_read_tokens");
            return Self {
                input: n("input_tokens") + cached,
                cached,
                cache_write: 0,
                output: n("output_tokens"),
                reasoning: 0,
            };
        }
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
    #[serde(default)]
    pub truncated: bool,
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
    /// Responses of the main conversation, each counted once
    pub responses: u64,
    /// Their input sides added up: over `responses`, the context an average response read
    pub context_sum: u64,
    /// Those whose input side was above `LARGE_CONTEXT`, and their input sides added up
    pub large_responses: u64,
    pub large_sum: u64,
    /// Bytes each tool returned since the latest compaction: what of its output the context still holds
    pub held: BTreeMap<String, u64>,
    /// Per tool, `held` added up at every response: a result is read again by
    /// each response that follows it, so this ranks tools by what they cost
    pub carried: BTreeMap<String, u64>,
    /// What the session started with (Claude Code records it; empty for the others)
    pub start: StartParts,
}
/// A response that read more than this is counted as large (`Context.large_responses`).
pub const LARGE_CONTEXT: u64 = 200_000;
/// Names one map of `StartParts` keeps; what comes after is added up under `OTHER_PARTS`.
const MAX_PARTS: usize = 128;
const OTHER_PARTS: &str = "(other)";
/// Characters of a name kept in `StartParts`.
const MAX_PART_NAME: usize = 80;
/// Tools listed by name only: how many, and the bytes of their names.
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Listed {
    pub count: u64,
    pub bytes: u64,
}
/// What a Claude Code session starts with, as its transcript records it
/// (2.1.345: `api-request-shape` rows and `attachment` rows). Sizes in bytes
/// and names, never the text. The system prompt and the tool definitions are
/// those of the first request; the listings (deferred tools, skills, MCP
/// instructions) are added up until the first compaction (`attachment`).
/// What came later (a compaction sends the listings again, tool search loads
/// definitions) is in `skill_listings`, `skill_bytes_sent` and the `*_now`
/// figures only.
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct StartParts {
    /// The system prompt of the first request recorded
    pub system: u64,
    /// Each tool definition sent with that request, as compact JSON
    pub tools: BTreeMap<String, u64>,
    /// Definitions sent with the latest request, those loaded since the start included
    pub tools_now: u64,
    pub tool_bytes_now: u64,
    /// Tools listed without a definition, by server (`built-in` for the agent's own)
    pub deferred: BTreeMap<String, Listed>,
    /// Skills in the first listing, and each one's entry in it; a skill the
    /// listing names but whose entry was not found has no entry here
    pub skills_listed: u64,
    pub skills: BTreeMap<String, u64>,
    /// Listings sent, and their bytes added up
    pub skill_listings: u64,
    pub skill_bytes_sent: u64,
    /// The instructions of each MCP server
    pub mcp_instructions: BTreeMap<String, u64>,
    /// Instruction and memory files, by the last two parts of their path
    pub files: BTreeMap<String, u64>,
    /// The agent listing
    pub agents: u64,
}
/// Adds `bytes` under `name`, cut to `MAX_PART_NAME`; a map that is full takes it under `OTHER_PARTS`.
fn part(map: &mut BTreeMap<String, u64>, name: &str, bytes: u64) {
    let name: String = name.chars().take(MAX_PART_NAME).collect();
    let key = if map.contains_key(&name) || map.len() < MAX_PARTS { name } else { OTHER_PARTS.into() };
    *map.entry(key).or_default() += bytes;
}
/// The server of a tool name: `mcp__<server>__<tool>`, else the agent's own.
fn tool_server(name: &str) -> &str {
    name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")).map_or("built-in", |(server, _)| server)
}
/// Where the entry of each named skill starts in a listing, in the listing's
/// order: `- <name>:` or `- <name> (` at the start of a line, at or after the
/// entry before. A name with no such line is left out.
fn skill_starts<'a>(content: &str, names: impl Iterator<Item = &'a str>) -> Vec<(usize, &'a str)> {
    let mut starts = Vec::new();
    let mut from = 0;
    for name in names {
        let needle = format!("- {name}");
        let mut at = from;
        while let Some(found) = content[at..].find(&needle) {
            let start = at + found;
            let end = start + needle.len();
            let line = start == 0 || content.as_bytes()[start - 1] == b'\n';
            if line && (content[end..].starts_with(':') || content[end..].starts_with(" (")) {
                starts.push((start, name));
                from = end;
                break;
            }
            // The needle starts with an ASCII character, so the next byte is a character's start
            at = start + 1;
        }
    }
    starts
}
impl StartParts {
    /// An `api-request-shape` row: the system prompt and tool definitions of
    /// a request. The first is the start; each one is the latest.
    fn shape(&mut self, shape: &Value) {
        let Some(tools) = shape["tools"].as_array() else {
            return;
        };
        let sizes: Vec<(String, u64)> = tools.iter().map(|t| (strv(t, "name"), t.to_string().len() as u64)).collect();
        self.tools_now = sizes.len() as u64;
        self.tool_bytes_now = sizes.iter().map(|(_, bytes)| bytes).sum();
        if self.tools.is_empty() && self.system == 0 {
            self.system = shape["system"].as_array().map_or(0, |blocks| blocks.iter().map(|b| b["text"].as_str().map_or(0, str::len) as u64).sum());
            for (name, bytes) in sizes {
                part(&mut self.tools, &name, bytes);
            }
        }
    }
    /// An `attachment` row of the main conversation; `opening`: no compaction
    /// came before it. The listings arrive as deltas: the first names most of
    /// what the session starts with, and later ones before the first
    /// compaction add what connected late, a whole MCP server in most files
    /// (MCR-47 review 19448). Those are added, each per server or skill:
    /// a resumed process sends the whole list again, so a server or skill
    /// already known keeps the larger of its two figures instead of adding
    /// them up, and a server whose tool list grew in place is undercounted by
    /// what it added. After a compaction the listings are sent again whole:
    /// they count in `skill_listings` and `skill_bytes_sent` only.
    fn attachment(&mut self, a: &Value, opening: bool) {
        let lines = |v: &Value| v.as_array().map_or(0, |l| l.iter().map(|x| x.as_str().map_or(0, |s| s.len() + 1) as u64).sum::<u64>());
        match a["type"].as_str().unwrap_or("") {
            "skill_listing" => {
                let content = a["content"].as_str().unwrap_or("");
                self.skill_listings += 1;
                self.skill_bytes_sent += content.len() as u64;
                if opening {
                    let names: Vec<&str> = a["names"].as_array().map(|n| n.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                    let first = self.skill_listings == 1;
                    if first {
                        self.skills_listed = a["skillCount"].as_u64().unwrap_or(names.len() as u64);
                    }
                    let starts = skill_starts(content, names.into_iter());
                    let mut claimed = 0;
                    for (n, (start, name)) in starts.iter().enumerate() {
                        let end = starts.get(n + 1).map_or(content.len(), |next| next.0);
                        claimed += end - start;
                        let truncated: String = name.chars().take(MAX_PART_NAME).collect();
                        if first {
                            part(&mut self.skills, name, (end - start) as u64);
                        } else if !self.skills.contains_key(&truncated) && self.skills.len() < MAX_PARTS {
                            self.skills_listed += 1;
                            part(&mut self.skills, name, (end - start) as u64);
                        }
                    }
                    if first && content.len() > claimed {
                        part(&mut self.skills, OTHER_PARTS, (content.len() - claimed) as u64);
                    }
                }
            }
            "deferred_tools_delta" if opening => {
                let mut sent: BTreeMap<String, Listed> = BTreeMap::new();
                for name in a["addedNames"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    let server: String = tool_server(name).chars().take(MAX_PART_NAME).collect();
                    let listed = sent.entry(server).or_default();
                    listed.count += 1;
                    listed.bytes += name.len() as u64 + 1;
                }
                for (server, listed) in sent {
                    let key = if self.deferred.contains_key(&server) || self.deferred.len() < MAX_PARTS { server } else { OTHER_PARTS.into() };
                    let known = self.deferred.entry(key).or_default();
                    known.count = known.count.max(listed.count);
                    known.bytes = known.bytes.max(listed.bytes);
                }
            }
            "mcp_instructions_delta" if opening => {
                let names = a["addedNames"].as_array().into_iter().flatten();
                let blocks = a["addedBlocks"].as_array().into_iter().flatten();
                for (name, block) in names.zip(blocks) {
                    let name: String = name.as_str().unwrap_or("").chars().take(MAX_PART_NAME).collect();
                    let bytes = block.as_str().map_or(0, str::len) as u64;
                    if let Some(known) = self.mcp_instructions.get_mut(&name) {
                        *known = (*known).max(bytes);
                    } else {
                        part(&mut self.mcp_instructions, &name, bytes);
                    }
                }
            }
            "instructions" if self.files.is_empty() => {
                for file in a["files"].as_array().into_iter().flatten() {
                    let path = Path::new(file["path"].as_str().unwrap_or(""));
                    let mut last: Vec<String> = path.components().rev().take(2).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
                    last.reverse();
                    part(&mut self.files, &last.join("/"), file["content"].as_str().map_or(0, str::len) as u64);
                }
            }
            "agent_listing_delta" if self.agents == 0 => self.agents = lines(&a["addedLines"]),
            _ => {}
        }
    }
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
    /// A response of the main conversation that was not counted before: its
    /// input side goes into the average, and what the tools returned since
    /// the latest compaction was read once more.
    fn counted(&mut self, input: u64) {
        if input == 0 {
            return;
        }
        self.responses += 1;
        self.context_sum += input;
        if input > LARGE_CONTEXT {
            self.large_responses += 1;
            self.large_sum += input;
        }
        for (name, bytes) in &self.held {
            *self.carried.entry(name.clone()).or_default() += bytes;
        }
    }
    /// A compaction: the tool output the context held is gone from it.
    fn compacted(&mut self) {
        self.compactions += 1;
        self.held.clear();
    }
    /// The figures without the per-name maps of MCR-47 (`held`, `carried`,
    /// `start`): what a list of sessions carries. A snapshot holds every
    /// session of the index, and the Live list asks for its rows every ten
    /// seconds; only the stats pane of one session shows the maps
    /// (`Index::stats_of`).
    fn brief(&self) -> Self {
        Self { held: BTreeMap::new(), carried: BTreeMap::new(), start: StartParts::default(), ..self.clone() }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    // Kept with parser state, omitted from summaries. A legacy checkpoint
    // upgrades on first Live use without reindexing all other history.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    live_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conversation_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mixed_ids: bool,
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
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    message_tickets: BTreeSet<String>,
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
            live_revision: String::new(),
            conversation_id: None,
            mixed_ids: false,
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
            message_tickets: BTreeSet::new(),
            memory_refs: self.memory_refs.clone(),
            skill_observations: self.skill_observations.clone(),
            context: self.context.brief(),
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
        self.references(&text, &tool, matches!(kind, "user" | "assistant"));
        self.event_count += 1;
        if self.events.len() == MAX_EVENTS {
            self.events.pop_front();
        }
        let event = Event {
            seq: self.event_count,
            at: at.into(),
            kind: kind.into(),
            truncated: text.chars().nth(12000).is_some(),
            text: text.chars().take(12000).collect(),
            tool,
            fact: None,
        };
        self.pending_events.push(event.clone());
        self.events.push_back(event);
    }
    fn references(&mut self, text: &str, tool: &Option<String>, message: bool) {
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
                    if message {
                        self.message_tickets.insert(word.to_string());
                    }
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
        self.references(&text, &tool, false);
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
            truncated: text.chars().nth(12000).is_some(),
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
    /// Pending Codex calls allowed to supply a text status header. Keep the
    /// existing name map for byte accounting. Old checkpoints grant none.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    codex_status_calls: BTreeSet<String>,
    cumulative: Usage,
    has_records: bool,
    /// Codex: the session's token total at the latest `token_count` counted
    /// as a response. Codex writes the same event again (a rate-limit update
    /// repeats the last usage): one whose total did not move is no response.
    /// In memory only, so the saved entry keeps its fields: after the app
    /// starts again, a repeat of the count read before it counts once more
    #[serde(skip)]
    codex_total: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    last_tool: String,
    #[serde(skip)]
    last_call_id: String,
    identity: String,
    observed_size: u64,
    caught_up: bool,
    prefix_hash: u64,
    tail_hash: u64,
    #[serde(skip)]
    reset: bool,
    #[serde(skip)]
    dirty: bool,
    /// The event tail and parser maps are in the persisted checkpoint.
    #[serde(skip)]
    parked: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum RefreshSource {
    Discovery,
    Live,
}

impl Indexed {
    fn new(path: &Path, provider: &str) -> Self {
        // Two resets of the same path can share a clock tick.
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_REVISION: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT_REVISION.fetch_add(1, Ordering::Relaxed);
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
                live_revision: format!(
                    "{}{}",
                    live::revision_prefix(provider),
                    digest(&format!("{path:?}:{:?}:{serial}", SystemTime::now()))
                ),
                id: stem,
                provider: provider.into(),
                origin: if parent.is_some() {
                    "subagent"
                } else if provider == "claude" || provider == "qwen" || provider == "antigravity" {
                    // A Qwen Code chat under `chats` is the session's own
                    // conversation (MCR-287); only those files are indexed.
                    // Antigravity chats default to human unless DB says subagent.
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
            codex_status_calls: BTreeSet::new(),
            cumulative: Usage::default(),
            has_records: false,
            codex_total: 0,
            last_tool: String::new(),
            last_call_id: String::new(),
            identity: String::new(),
            observed_size: 0,
            caught_up: false,
            prefix_hash: 0,
            tail_hash: 0,
            reset: false,
            dirty: false,
            parked: false,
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
            *self.session.context.held.entry(name.clone()).or_default() += bytes as u64;
            *self.session.context.tool_bytes.entry(name).or_default() += bytes as u64;
        }
    }
    fn row(&mut self, r: Value) {
        let at = r["timestamp"].as_str().or_else(|| r["created_at"].as_str()).unwrap_or("");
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
                let total = info["total_token_usage"]["total_tokens"].as_u64().unwrap_or(0);
                let repeated = total > 0 && total == self.codex_total;
                self.codex_total = total;
                self.session.context.response(input);
                if !repeated {
                    self.session.context.counted(input);
                }
                if input > 0 && !repeated {
                    let cached = last["cached_input_tokens"].as_u64().unwrap_or(0);
                    self.session.context.paused_response(millis(at), cached, input.saturating_sub(cached));
                }
            }
            match kind {
                "session_meta" => {
                    // Forks embed their parent's metadata later: the FIRST metadata is authoritative.
                    if let Some(first) = &self.session.conversation_id {
                        // Only the fork's own declaration can vouch for a
                        // different id. A later row cannot grant itself access.
                        let id = strv(p, "id");
                        if id.is_empty() || (&id != first && self.session.forked_from.as_ref() != Some(&id)) {
                            self.session.mixed_ids = true;
                        }
                    } else if self.session.cwd.is_empty() {
                        self.session.mixed_ids |= self.session.event_count > 0;
                        self.session.id = strv(p, "id");
                        self.session.conversation_id = Some(self.session.id.clone());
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
                    self.session.context.compacted();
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
                        let call = p["call_id"].as_str().unwrap_or("");
                        // Codex can repeat a call record. Keep eligibility only
                        // when every record for the ID names the same builtin.
                        let builtin = codex_builtin_namespace(p)
                            && self.calls.get(call).is_none_or(|prior| {
                                prior == &name && self.codex_status_calls.contains(call)
                            });
                        self.called(call, &name, &fact);
                        if builtin && self.calls.contains_key(call) {
                            self.codex_status_calls.insert(call.into());
                        } else {
                            self.codex_status_calls.remove(call);
                        }
                        self.session.tool_event(at, "tool", args, Some(name), fact);
                    }
                    "function_call_output" | "custom_tool_call_output" => {
                        let text = value_text(&p["output"]);
                        let call = p["call_id"].as_str().unwrap_or("");
                        let mut fact = tool_fact(p, &text, "", self.offset);
                        let builtin =
                            self.codex_status_calls.remove(call) && codex_builtin_namespace(p);
                        let tool = self.calls.get(call).filter(|_| builtin).map(String::as_str);
                        fact.exit_code = recorded_exit(&p["output"], tool);
                        self.returned(call, text.len());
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
        } else if self.session.provider == "antigravity" {
            self.antigravity_row(&r);
        } else {
            if let Some(cwd) = r["cwd"].as_str() {
                self.session.cwd = cwd.into();
                self.session.directories.insert(cwd.into());
            }
            if self.session.parent_id.is_none() {
                if let Some(id) = r["sessionId"].as_str() {
                    if self.session.conversation_id.get_or_insert_with(|| id.into()) != id {
                        self.session.mixed_ids = true;
                    }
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
                        let main = r["isSidechain"] != true;
                        let input = usage.input;
                        if main {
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
                        // Claude writes a row per content block: a response counts at its first
                        if self.usage(strv(m, "id"), usage, model) && main {
                            self.session.context.counted(input);
                        }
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
            if kind == "api-request-shape" {
                self.session.context.start.shape(&r["shape"]);
            }
            if kind == "attachment" && r["isSidechain"] != true {
                let opening = self.session.context.compactions == 0;
                self.session.context.start.attachment(&r["attachment"], opening);
            }
            if r["isCompactSummary"] == true {
                self.session.context.compacted();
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
    /// so every response here is the main conversation's. A compaction is
    /// the `system` record `chat_compression`; the cache lifetime is not
    /// recorded, so a cold wakeup is a response after a pause (as Codex's)
    /// Antigravity (`agy`): JSONL rows in `transcript_full.jsonl`
    /// (`USER_INPUT`, `PLANNER_RESPONSE`, `GENERIC`).
    fn antigravity_row(&mut self, r: &Value) {
        let at = r["created_at"].as_str().unwrap_or("");
        match r["type"].as_str().unwrap_or("") {
            "USER_INPUT" => {
                let text = antigravity::strip_user_request_tags(r["content"].as_str().unwrap_or(""));
                self.session.title_from(&text);
                self.session.event(at, "user", text, None);
                self.session.status = "working".into();
            }
            "PLANNER_RESPONSE" => {
                let model = strv(r, "model");
                if !model.is_empty() {
                    self.session.model = model.clone();
                }
                if let Some(step) = r["step_index"].as_u64() {
                    let key = format!("agy-step:{step}");
                    let usage = Usage::from(r, Records::Antigravity);
                    let input = usage.input;
                    self.session.context.response(input);
                    let is_new = self.usage(key, usage.clone(), model);
                    if is_new {
                        self.session.context.counted(input);
                        self.session.context.paused_response(
                            millis(at),
                            usage.cached,
                            input.saturating_sub(usage.cached),
                        );
                        if let Some(text) = r["content"].as_str().filter(|s| !s.is_empty()) {
                            self.session.event(at, "assistant", text.into(), None);
                        }
                        let mut calls = false;
                        for call in r["tool_calls"].as_array().into_iter().flatten() {
                            calls = true;
                            let name = strv(call, "name");
                            *self.session.tools.entry(name.clone()).or_default() += 1;
                            let text = call["args"].to_string();
                            let fact = tool_fact(call, &text, &name, self.offset);
                            let call_id = call["id"].as_str().unwrap_or("");
                            self.called(call_id, &name, &fact);
                            self.last_tool = name.clone();
                            self.last_call_id = call_id.to_string();
                            self.session.tool_event(at, "tool", text, Some(name), fact);
                        }
                        self.session.status = if calls { "working" } else { "idle" }.into();
                    }
                }
            }
            "GENERIC" => {
                let text = r["content"].as_str().unwrap_or("").to_string();
                let bytes = text.len();
                let tool = if self.last_tool.is_empty() {
                    "tool".to_string()
                } else {
                    self.last_tool.clone()
                };
                *self.session.context.held.entry(tool.clone()).or_default() += bytes as u64;
                *self.session.context.tool_bytes.entry(tool).or_default() += bytes as u64;
                let mut fact = tool_fact(r, &text, "", self.offset);
                if fact.call_id.is_empty() && !self.last_call_id.is_empty() {
                    fact.call_id = std::mem::take(&mut self.last_call_id);
                }
                fact.exit_code = r["exit_code"].as_i64();
                fact.explicit_error = fact.exit_code.map(|v| v != 0);
                self.session.tool_event(at, "result", text, None, fact);
            }
            _ => {}
        }
    }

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
                        self.session.context.counted(usage.input);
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
                    ctx.compacted();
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
    fn park(&mut self) {
        self.session.events = VecDeque::new();
        self.session.pending_events = Vec::new();
        self.records = HashMap::new();
        self.calls = HashMap::new();
        self.codex_status_calls.clear();
        self.parked = true;
    }

    /// Both a discovery scan and a Live poll must checkpoint a reset
    /// even when the replacement has the same size and timestamp.
    fn refresh(&mut self, path: &Path, db: Option<&mut Database>, counted: &mut ScanCounters, source: RefreshSource) -> Result<u64, String> {
        let state = |i: &Self| (i.offset, i.modified, i.observed_size, i.caught_up);
        let old = state(self);
        let result = self.read(path, db, counted, source);
        self.dirty |= self.reset || state(self) != old;
        result
    }

    /// `counted` gets the metadata calls made, the file opened and the
    /// checkpoint reloaded (MCR-332).
    fn read(&mut self, path: &Path, db: Option<&mut Database>, counted: &mut ScanCounters, source: RefreshSource) -> Result<u64, String> {
        if self.parser_version != PARSER_VERSION {
            *self = Self::new(path, &self.session.provider);
            self.reset = true;
        }
        counted.stats += 1;
        if fs::symlink_metadata(path)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
        {
            return Err("Transcript replaced by a symlink".into());
        }
        let mut file = open_transcript(path)?;
        // The open, the `fstat` inside it and the one below
        counted.opens += 1;
        counted.stats += 2;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let identity = transcript_identity(&file, &meta);
        let replaced = !self.identity.is_empty() && self.identity != identity;
        // A selected transcript can be rewritten within one filesystem clock
        // tick. Check its bounded anchors even when metadata matches. Discovery
        // must still skip content reads across the rest of the session list.
        let unchanged = !replaced && modified == self.modified
            && meta.len() == self.observed_size && self.caught_up;
        if unchanged && source == RefreshSource::Discovery {
            return Ok(0);
        }
        // Verify the old bytes before an apparent append replaces the anchors.
        let anchors_changed = if !replaced && self.offset > 0 && self.offset <= meta.len() {
            let (prefix, tail) = anchors(&mut file, self.offset)?;
            prefix != self.prefix_hash || tail != self.tail_hash
        } else {
            false
        };
        if unchanged && !anchors_changed {
            return Ok(0);
        }
        if replaced
            || meta.len() < self.offset
            || anchors_changed
            || (meta.len() == self.offset && self.modified != modified)
        {
            *self = Self::new(path, &self.session.provider);
            self.reset = true;
        } else if self.parked {
            // An unchanged transcript returned above. An append needs its exact
            // deduplication state and event tail, so reload just this checkpoint.
            let db = db.ok_or("Missing session database")?;
            let rows = db.rows("SELECT checkpoint FROM files WHERE path=?1", &[path.to_string_lossy().as_ref()])?;
            let checkpoint = rows.first().ok_or("Missing checkpoint")?;
            *self = serde_json::from_str(&checkpoint[0]).map_err(|e| format!("Read index checkpoint: {e}"))?;
            counted.reloads += 1;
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
        let result = loop {
            line.clear();
            let n = match std::io::Read::by_ref(&mut reader)
                .take(MAX_LINE + 1)
                .read_until(b'\n', &mut line)
            {
                Ok(n) => n,
                Err(e) => break Err(e.to_string()),
            };
            if n == 0 {
                self.caught_up = true;
                break Ok(self.offset - initial_offset);
            }
            if line.last() != Some(&b'\n') {
                if n as u64 > MAX_LINE {
                    break Err(
                        "Transcript record exceeds 16 MiB; index stopped at this record".into(),
                    );
                }
                self.caught_up = true;
                break Ok(self.offset - initial_offset); // a writer has not finished this record yet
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
                // Besides the conversation: what the session started with
                // (MCR-47), and the boundary of a compaction, which records the
                // size it left. Until MCR-47 the boundary was not read here, so
                // `row` never saw it and the size before the compaction stood
                // until the next response (MCR-317)
                "claude" => serde_json::from_slice::<RecordType>(&line)
                    .map(|r| {
                        matches!(r.kind.as_str(), "assistant" | "user" | "summary" | "attachment" | "api-request-shape")
                            || (r.kind == "system" && r.subtype == "compact_boundary")
                    })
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
                "antigravity" => serde_json::from_slice::<RecordType>(&line)
                    .map(|r| matches!(r.kind.as_str(), "USER_INPUT" | "PLANNER_RESPONSE" | "GENERIC"))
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
                break Ok(self.offset - initial_offset);
            }
        };
        // A stopped read can still have consumed complete records. Checkpoint
        // their anchors with the offset so the next scan can resume there.
        let (prefix, tail) = anchors(reader.get_mut(), self.offset)?;
        self.prefix_hash = prefix;
        self.tail_hash = tail;
        result
    }
}
fn codex_builtin_namespace(row: &Value) -> bool {
    match row.get("namespace") {
        None | Some(Value::Null) => true,
        Some(ns) => matches!(ns.as_str(), Some("" | "functions")),
    }
}

// A Codex command reply can be an object, a serialized shell envelope,
// or a status header followed by stdout. Never search the body for status:
// a running command can print even an exact copy of the provider's header.
fn recorded_exit(output: &Value, tool: Option<&str>) -> Option<i64> {
    if output.is_object() {
        return output["exit_code"]
            .as_i64()
            .or_else(|| output["metadata"]["exit_code"].as_i64());
    }
    if !matches!(
        tool,
        Some("exec_command" | "write_stdin" | "shell" | "shell_command" | "apply_patch")
    ) {
        return None;
    }
    let text = output.as_str()?;
    if text.starts_with('{') {
        let envelope = serde_json::from_str::<Value>(text).ok()?;
        envelope["output"].as_str()?;
        return envelope["metadata"]["exit_code"].as_i64();
    }
    let mut lines = text.lines();
    let mut status = lines.next()?;
    if status.starts_with("Chunk ID: ") {
        status = lines.next()?;
    }
    if status.starts_with("Wall time: ") {
        status = lines.next()?;
    }
    if let Some(code) = status.strip_prefix("Process exited with code ") {
        return code.trim().parse().ok();
    }
    // Older shell replies begin with Exit code, then timing and Output.
    let code = status.strip_prefix("Exit code: ")?;
    let mut next = lines.next()?;
    if next.starts_with("Wall time: ") {
        next = lines.next()?;
    }
    (next == "Output:").then(|| code.trim().parse().ok())?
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
/// How long a complete walk of the transcript folders answers the scans
/// after it (MCR-332): the Journal, the Live list, the stats pane and the
/// analysis scanner each ask for a walk on their own timers.
pub const SCAN_REUSE: Duration = Duration::from_millis(1500);
#[derive(Default)]
pub struct Index {
    files: HashMap<PathBuf, Indexed>,
    database: Option<Database>,
    database_path: Option<PathBuf>,
    restored_files: usize,
    pub generation: u64,
    pub last_scan: u64,
    pub scan_errors: usize,
    /// How long a complete walk answers later scans; zero walks at every
    /// scan. The app's index uses `SCAN_REUSE` (`Index::shared`).
    pub reuse: Duration,
    walked: Option<Walked>,
    counters: ScanCounters,
    /// The app's index: it publishes its counters (`published`).
    shared: bool,
    /// Tests: called after reading this transcript, before its save.
    #[cfg(test)]
    pub(crate) after_read: Option<(PathBuf, Box<dyn Fn() + Send>)>,
}
/// The last walk, when it was complete (no error, nothing pending, every
/// listed transcript read, no row left to save): the scans within `reuse` of
/// it answer from it (MCR-332).
struct Walked {
    at: Instant,
    /// The wall clock at the same moment: `Instant` does not count the time
    /// a Mac sleeps, so a walk is reused only while both say it is recent
    /// (a clock set back walks too).
    wall: SystemTime,
    /// The home it walked: another home walks.
    home: PathBuf,
    scanned: usize,
}
/// The index's own work since the app started (MCR-332), counted where the
/// index does it: scans and walks, the scans that reused a walk, metadata
/// calls of transcript discovery and of `read` (`lstat`/`fstat`; not the
/// lookups of the roots) and transcripts opened, checkpoints reloaded from
/// and saved to SQLite. Not counted: the `metadata` of the pending check,
/// and an open whose own `fstat` check failed.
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
/// The app index's counters after its last scan, for `app_counters` (MCR-332).
/// A leaf lock, held only to copy them: no other lock is taken while it is
/// held. A scan takes it under the index lock, and also under the scanner's
/// grant lock or `sessions_journal_since`'s journal lock; `app_counters`
/// takes it alone, never the index lock.
static PUBLISHED: std::sync::Mutex<Option<ScanCounters>> = std::sync::Mutex::new(None);
/// The app index's counters, if it has scanned.
pub fn published() -> Option<ScanCounters> {
    *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner())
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
}
/// Lists the transcripts below `root` (MCR-370). Absent, so empty and no
/// error: a folder whose `read_dir` fails with `NotFound`, which is a
/// subfolder that vanished after its parent was listed (the root itself,
/// absent or below a file, `NotFound` or `NotADirectory`, is told apart
/// before by `scan_where`). Every other failure is an error, so the scan
/// prunes nothing: a folder that cannot be listed (no permission, or no
/// search permission on its parent), an entry the listing could not give,
/// and an entry whose type is unknown, including one that vanished before
/// `file_type()` asked for it where the file system gives no type in the
/// listing.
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
pub mod live {
    include!("sessions/live.rs");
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
            "SELECT path,json_remove(checkpoint,'$.session.events','$.records','$.calls','$.codex_status_calls') FROM files",
            &[],
        )? {
            let mut indexed: Indexed =
                serde_json::from_str(&row[1]).map_err(|e| format!("Read index checkpoint: {e}"))?;
            indexed.parked = true;
            restored.insert(PathBuf::from(&row[0]), indexed);
        }
        self.walked = None;
        self.generation = db.rows("SELECT generation FROM analysis_meta WHERE id=1", &[])?[0][0]
            .parse()
            .map_err(|e: std::num::ParseIntError| e.to_string())?;
        self.restored_files = restored.len();
        self.files = restored;
        self.database_path = Some(path.into());
        self.database = Some(db);
        Ok(())
    }
    pub fn clear_cache(&mut self) -> Result<(), String> {
        if let Some(db) = &mut self.database {
            db.batch("DELETE FROM files; UPDATE analysis_meta SET generation=generation+1 WHERE id=1; PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")?;
        }
        self.generation += 1;
        self.files.clear();
        self.walked = None;
        self.restored_files = 0;
        Ok(())
    }
    /// The app's index: scans within `SCAN_REUSE` of a complete walk reuse
    /// it, and it publishes its counters (MCR-332).
    pub fn shared() -> Self {
        Self { reuse: SCAN_REUSE, shared: true, ..Self::default() }
    }
    #[cfg(test)]
    pub fn counters(&self) -> ScanCounters {
        self.counters
    }
    fn checkpoint(&mut self, path: &Path) -> Result<(), String> {
        let item = self.files.get_mut(path).ok_or("Missing checkpoint")?;
        if let Some(db) = self.database.as_mut() {
            db.transaction(|db| {
                let key=path.to_string_lossy();
                if item.reset {db.execute("DELETE FROM files WHERE path=?1",&[key.as_ref()])?;}
                let json=serde_json::to_string(item).map_err(|e|e.to_string())?;
                db.execute("INSERT INTO files(path,checkpoint) VALUES(?1,?2) ON CONFLICT(path) DO UPDATE SET checkpoint=excluded.checkpoint",&[key.as_ref(),&json])?;
                for event in &item.session.pending_events {db.execute("INSERT OR REPLACE INTO events(path,seq,body) VALUES(?1,?2,?3)",&[key.as_ref(),&event.seq.to_string(),&serde_json::to_string(event).map_err(|e|e.to_string())?])?;}
                db.batch("UPDATE analysis_meta SET generation=generation+1 WHERE id=1")?;
                Ok(())
            })?;
            item.park();
        } else {
            item.session.pending_events.clear();
        }
        self.generation += 1;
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
        serde_json::json!({"files":self.files.len(),"pendingFiles":self.files.values().filter(|i| !i.caught_up || i.dirty || i.parser_version != PARSER_VERSION).count(),"legacyParserFiles":self.files.values().filter(|i|i.parser_version != PARSER_VERSION).count(),"parserVersion":PARSER_VERSION,"scanErrors":self.scan_errors,"malformedLines":self.files.values().map(|i|i.session.malformed_lines).sum::<u64>()})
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
    /// One session's summary with all of its context figures, the per-name
    /// maps a list leaves out included: for the stats pane.
    pub fn stats_of(&self, provider: &str, id: &str) -> Option<Session> {
        self.files.values().find(|i| i.session.provider == provider && i.session.id == id).map(|i| Session {
            // Profile shows what the speakers mentioned. Search still includes tools.
            tickets: i.session.message_tickets.clone(),
            context: i.session.context.clone(),
            ..i.session.summary()
        })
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
    pub fn scan_where(&mut self, home: &Path, workspace: Option<&Path>, keep: impl Fn(&Session) -> bool) -> Snapshot {
        self.counters.scans += 1;
        // Within `reuse` of a complete walk of this home: no transcript is
        // opened or asked, nothing is pruned (MCR-332)
        let recent = |w: &&Walked| w.at.elapsed() < self.reuse && w.wall.elapsed().is_ok_and(|d| d < self.reuse);
        if let Some(walked) = self.walked.as_ref().filter(|w| recent(w) && w.home == home) {
            let scanned = walked.scanned;
            self.counters.reused += 1;
            return self.summarise(home, workspace, keep, Vec::new(), scanned, 0, 0);
        }
        let mut errors = vec![];
        let mut paths = vec![];
        let began = std::time::Instant::now();
        let began_wall = SystemTime::now();
        let mut discovered = vec![];
        let agy_meta = antigravity::load_summaries(home);
        let agy_root = home.join(".gemini/antigravity-cli/brain");
        for (relative, provider, walk_depth) in [
            (".codex/sessions", "codex", 8),
            (".claude/projects", "claude", 8),
            (".qwen/projects", "qwen", 8),
            (".gemini/antigravity-cli/brain", "antigravity", 4),
        ] {
            let root = home.join(relative);
            let mut found = vec![];
            // Only a root that is not there is empty: a lookup that failed
            // (an ancestor without search permission) is an error, and an
            // error keeps the history (MCR-370)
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
            walk(&root, walk_depth, &mut found, &mut errors);
            for path in found {
                // Qwen Code: only the person's conversations, the same rule
                // its adapter resumes by (MCR-287)
                // exactly <project>/chats/<uuid>.jsonl below the root (MCR-285 review 18019, 7)
                if provider == "qwen" && path.strip_prefix(&root).ok().and_then(qwen_chat_id).is_none() {
                    continue;
                }
                if provider == "antigravity" && path.strip_prefix(&root).ok().and_then(antigravity_transcript_id).is_none() {
                    continue;
                }
                let modified = path.metadata().ok().and_then(|m| m.modified().ok());
                self.counters.stats += 1;
                discovered.push((path, provider, modified));
            }
        }
        discovered.sort_by_key(|(_, _, m)| std::cmp::Reverse(*m));
        let mut pending_files = 0;
        let mut bytes_read = 0;
        // A listed transcript the read budget left without its read turn
        // (MCR-332 review 18556): main's pending count does not see one that
        // was caught up, so the walk is not kept for reuse
        let mut skipped = false;
        for (path, provider, _) in discovered {
            let item = self
                .files
                .entry(path.clone())
                .or_insert_with(|| Indexed::new(&path, provider));
            if began.elapsed() < std::time::Duration::from_millis(750) {
                match item.refresh(&path, self.database.as_mut(), &mut self.counters, RefreshSource::Discovery) {
                    Ok(bytes) => bytes_read += bytes,
                    Err(e) => errors.push(format!("{}: {e}", path.display())),
                }
                if provider == "antigravity" {
                    if let Some(conv_id) = path.strip_prefix(&agy_root).ok().and_then(antigravity_transcript_id) {
                        if item.session.id != conv_id {
                            item.session.id = conv_id.to_string();
                            item.dirty = true;
                        }
                        if let Some(meta) = agy_meta.get(conv_id) {
                            if !meta.cwd.is_empty() && item.session.cwd != meta.cwd {
                                item.session.cwd = meta.cwd.clone();
                                item.session.directories.insert(meta.cwd.clone());
                                item.dirty = true;
                            }
                            if !meta.title.is_empty() && item.session.title != meta.title {
                                item.session.title = meta.title.chars().take(220).collect();
                                item.dirty = true;
                            }
                            let parent = (!meta.parent_id.is_empty()).then(|| meta.parent_id.clone());
                            if item.session.parent_id != parent {
                                item.session.origin = if parent.is_some() { "subagent" } else { "human" }.into();
                                item.session.parent_id = parent;
                                item.dirty = true;
                            }
                        }
                    }
                }
                #[cfg(test)]
                if let Some((hooked, hook)) = &self.after_read {
                    if *hooked == path {
                        hook();
                    }
                }
                if item.dirty {
                    match self.checkpoint(&path) {
                        Ok(()) if self.database.is_some() => self.counters.checkpoints += 1,
                        Ok(()) => {}
                        Err(e) => errors.push(format!("Persist {}: {e}", path.display())),
                    }
                }
            } else {
                skipped = true;
            }
            let item = &self.files[&path];
            if item.parser_version != PARSER_VERSION
                || !item.caught_up
                || path.metadata().is_ok_and(|m| m.len() > item.observed_size)
            {
                pending_files += 1;
            }
            paths.push(path);
        }
        // OpenCode keeps its sessions in its own database, not in files
        // (`opencode`): its sessions are read after the transcripts, in the
        // same read budget, and kept or pruned by the same rule
        // Its errors keep its own sessions only: the transcripts are pruned
        // by theirs
        let mut store_errors = Vec::new();
        self.scan_opencode(home, began, &mut paths, &mut store_errors, &mut pending_files, &mut skipped);
        let present: std::collections::HashSet<_> = paths.iter().cloned().collect();
        // A failed directory enumeration must not purge previously indexed history.
        let (walked_ok, store_ok) = (errors.is_empty(), store_errors.is_empty());
        errors.append(&mut store_errors);
        {
            let deleted: Vec<_> = self
                .files
                .keys()
                .filter(|p| !present.contains(*p) && if opencode::is_key(p) { store_ok } else { walked_ok })
                .cloned()
                .collect();
            for path in deleted {
                if let Some(db) = &mut self.database {
                    if let Err(e) = db.execute(
                        "DELETE FROM files WHERE path=?1",
                        &[path.to_string_lossy().as_ref()],
                    ) {
                        errors.push(e.to_string());
                        continue;
                    }
                }
                self.files.remove(&path);
                if let Some(db) = &mut self.database {
                    let _ = db.batch("UPDATE analysis_meta SET generation=generation+1 WHERE id=1");
                }
                self.generation += 1;
            }
        }
        self.last_scan = chrono::Utc::now().timestamp_millis().max(0) as u64;
        self.scan_errors = errors.len();
        self.counters.walks += 1;
        self.counters.bytes_read += bytes_read;
        self.counters.walk_micros += began.elapsed().as_micros() as u64;
        // Kept only with nothing left to do: no error, nothing pending, every
        // listed transcript read in its turn, and no row whose save is
        // outstanding (`dirty`, which `analysis_coverage` counts as pending
        // and main's pending count does not)
        let complete = errors.is_empty() && pending_files == 0 && !skipped && !self.files.values().any(|i| i.dirty);
        self.walked = complete.then(|| Walked { at: began, wall: began_wall, home: home.to_path_buf(), scanned: paths.len() });
        self.summarise(home, workspace, keep, errors, paths.len(), pending_files, bytes_read)
    }

    /// OpenCode's sessions (`opencode`): each one the store lists is added to
    /// `paths` by its key, so it is not pruned; one whose turn the read
    /// budget did not reach is pending, as a transcript's. A store that is
    /// not there has no sessions; one that is there and cannot be read is an
    /// error, which keeps every session indexed before (MCR-370)
    fn scan_opencode(&mut self, home: &Path, began: Instant, paths: &mut Vec<PathBuf>, errors: &mut Vec<String>, pending_files: &mut usize, skipped: &mut bool) {
        // Its lookup is a root's, which the counters leave out
        let store = opencode::store_path(home);
        match fs::symlink_metadata(&store) {
            Ok(m) if m.file_type().is_symlink() => return errors.push(format!("{} is a symlink; skipped", store.display())),
            Ok(m) if !m.is_file() => return errors.push(format!("{} is not a file; skipped", store.display())),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => return,
            Err(e) => return errors.push(format!("{}: {e}", store.display())),
        }
        // Read-only: the index never writes OpenCode's store
        let mut db = match Database::open(&store, true, false) {
            Ok(db) => db,
            Err(e) => return errors.push(format!("{}: {e}", store.display())),
        };
        self.counters.opens += 1;
        let rows = match opencode::list(&mut db) {
            Ok(rows) => rows,
            Err(e) => return errors.push(format!("{}: {e}", store.display())),
        };
        for row in rows {
            let key = opencode::key(&store, &row.id);
            let item = self.files.entry(key.clone()).or_insert_with(|| Indexed::opencode(&key, &row.id));
            if began.elapsed() < Duration::from_millis(750) {
                match item.read_opencode(&key, &mut db, &row, self.database.as_mut(), &mut self.counters.reloads) {
                    Ok(true) => item.dirty = true,
                    Ok(false) => {}
                    Err(e) => errors.push(format!("{}: {e}", key.display())),
                }
                if item.dirty {
                    match self.checkpoint(&key) {
                        Ok(()) if self.database.is_some() => self.counters.checkpoints += 1,
                        Ok(()) => {}
                        Err(e) => errors.push(format!("Persist {}: {e}", key.display())),
                    }
                }
            } else {
                *skipped = true;
            }
            let item = &self.files[&key];
            if item.parser_version != PARSER_VERSION || !item.caught_up || item.identity != row.fingerprint {
                *pending_files += 1;
            }
            paths.push(key);
        }
    }

    /// The snapshot of what the index holds, `keep`'s sessions only, for a
    /// walk or for a scan that reuses one: the end of `scan_where` before
    /// MCR-332. Its time is the walk's (`last_scan`).
    #[allow(clippy::too_many_arguments)]
    fn summarise(
        &mut self,
        home: &Path,
        workspace: Option<&Path>,
        keep: impl Fn(&Session) -> bool,
        errors: Vec<String>,
        scanned: usize,
        pending_files: usize,
        bytes_read: u64,
    ) -> Snapshot {
        if self.shared {
            *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.counters);
        }
        let mut sessions: Vec<_> = self
            .files
            .values()
            .filter(|i| {
                !i.session.cwd.is_empty()
                    && workspace.is_none_or(|w| Path::new(&i.session.cwd).starts_with(w))
                    && keep(&i.session)
            })
            .map(|i| {
                let mut s = i.session.summary();
                let age = chrono::Utc::now().timestamp_millis().max(0) as u64
                    - s.modified
                        .min(chrono::Utc::now().timestamp_millis().max(0) as u64);
                if s.status == "working" && age > 120_000 {
                    s.status = "stale".into();
                }
                s
            })
            .collect();
        sessions.sort_by(|a, b| b.modified.cmp(&a.modified)
            .then_with(|| a.provider.cmp(&b.provider))
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.source.cmp(&b.source)));
        Snapshot {
            sessions,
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
            scanned_files: scanned,
            indexed_at: self.last_scan,
        }
    }
}
/// Opens a transcript only as a regular file: on unix without following a
/// symlink and without waiting (`O_NONBLOCK`), checked again once open, so a
/// named pipe put in an agent's folder never holds the index (MCR-149).
fn open_transcript(path: &Path) -> Result<File, String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Transcript is not a regular file".into());
    }
    Ok(file)
}
/// What tells a transcript replaced at the same path from the file read
/// before: `dev:ino` on Unix.
#[cfg(unix)]
fn transcript_identity(_file: &File, meta: &fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!("{}:{}", meta.dev(), meta.ino())
}
/// On Windows the volume serial number and the 64-bit file index of the open
/// handle (MCR-392). The creation time used before is no identity: NTFS
/// file-name tunneling gives a file renamed over a recently replaced name the
/// old file's creation time.
#[cfg(windows)]
fn transcript_identity(file: &File, meta: &fs::Metadata) -> String {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle stays open for the life of `file`, and `info` is a
    // plain struct the call fills.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0 {
        let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        return format!("{}:{}", info.dwVolumeSerialNumber, index);
    }
    // Not expected on an open local handle. If the file id cannot be read,
    // the creation time is used as before, with its tunneling limit: a stable
    // value, so a restored checkpoint and a read across slices compare as
    // they did before MCR-392 (review 18666).
    format!("{:?}", meta.created().ok())
}
pub fn events_before(path: &Path, provider: &str, before: u64) -> Result<Vec<Event>, String> {
    // An OpenCode session's events are in the index's own database only
    if provider == opencode::PROVIDER || opencode::is_key(path) {
        return Err("This session's earlier events are not in the index".into());
    }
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
    /// A Claude transcript's path, built as the walk builds it: its root is
    /// joined as one string, ".claude/projects" (`Index::scan_where`, its
    /// `home.join(relative)`, sessions.rs:1557 at MCR-382), and the rest by
    /// components, as `read_dir` adds them. On Windows the
    /// walked path's text is `<home>\.claude/projects\<project>\<file>`, and a
    /// test that compares it as text (SQLite keys, a trigger's `NEW.path`,
    /// a source) needs that same text (MCR-382).
    fn claude_transcript(home: &Path, project: &str, file: &str) -> PathBuf {
        home.join(".claude/projects").join(project).join(file)
    }
    fn persistent_fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let home =
            std::env::temp_dir().join(format!("mdviewer-sqlite-{name}-{}", std::process::id()));
        let transcript = claude_transcript(&home, "project", "session.jsonl");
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
    /// MCR-47: what a Claude Code session starts with, from the rows 2.1.345
    /// writes; sizes and names. The listings add up until the first
    /// compaction (review 19448), each server and skill once
    #[test]
    fn the_start_of_a_claude_session_comes_from_its_shape_and_attachment_rows() {
        let mut c = Indexed::new(Path::new("a.jsonl"), "claude");
        let tool = |name: &str| json!({"name": name, "description": "d", "input_schema": {}});
        let size = |name: &str| tool(name).to_string().len() as u64;
        let named = |name: &str| name.len() as u64 + 1;
        let (first, second, third) = ("- deploy: Deploys.\nSecond line - ship-local: not an entry\n", "- ship-local (ship): Ships.\n", "- plug:late: Late.");
        let listing = format!("{first}{second}{third}");
        c.row(json!({"type":"api-request-shape","shape":{"system":[{"type":"text","text":"abc"},{"type":"text","text":"defgh"}],"tools":[tool("Read"),tool("mcp__mcr__whoami")]}}));
        c.row(json!({"type":"attachment","attachment":{"type":"skill_listing","isInitial":true,"skillCount":4,"names":["deploy","ship-local","plug:late","gone"],"content":listing}}));
        c.row(json!({"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":["CronCreate","mcp__mcr__ask","mcp__mcr__reply","mcp__home-assistant__x__y"]}}));
        c.row(json!({"type":"attachment","attachment":{"type":"mcp_instructions_delta","addedNames":["mcr","atlassian"],"addedBlocks":["## mcr\nrules","## atlassian"]}}));
        c.row(json!({"type":"attachment","attachment":{"type":"instructions","files":[{"path":"/Users/x/work/app/CLAUDE.md","content":"0123456789"},{"path":"/Users/x/.claude/projects/app/memory/MEMORY.md","content":"01234"}]}}));
        c.row(json!({"type":"attachment","attachment":{"type":"agent_listing_delta","isInitial":true,"addedLines":["- a: one","- b: two"]}}));
        // A subagent's attachment inside the file is not this session's start
        c.row(json!({"type":"attachment","isSidechain":true,"attachment":{"type":"instructions","files":[{"path":"/x/SUB.md","content":"0123"}]}}));
        // A later request shape changes the latest definitions, never the start
        c.row(json!({"type":"api-request-shape","shape":{"system":[{"type":"text","text":"another prompt"}],"tools":[tool("Read"),tool("mcp__mcr__whoami"),tool("mcp__mcr__ask")]}}));
        // Later listings before a compaction add what connected late; a
        // server or skill sent again (a resume) keeps the larger figure, and
        // a removal takes back nothing that was sent
        c.row(json!({"type":"attachment","attachment":{"type":"skill_listing","isInitial":false,"skillCount":2,"names":["other","deploy"],"content":"- other: x\n- deploy: Deploys.\n"}}));
        c.row(json!({"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":["mcp__linear__find","mcp__mcr__ask","mcp__mcr__reply","mcp__mcr__listen"]}}));
        c.row(json!({"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":[],"removedNames":["CronCreate","mcp__mcr__ask"]}}));
        c.row(json!({"type":"attachment","attachment":{"type":"mcp_instructions_delta","addedNames":["linear","mcr"],"addedBlocks":["## linear","## mcr"],"removedNames":["atlassian"]}}));
        c.row(json!({"type":"attachment","attachment":{"type":"instructions","files":[{"path":"/x/LATER.md","content":"0123"}]}}));
        // After a compaction the listings are sent again whole: sends only
        c.row(json!({"type":"user","isCompactSummary":true,"message":{"role":"user","content":"summary"}}));
        c.row(json!({"type":"attachment","attachment":{"type":"skill_listing","isInitial":false,"skillCount":1,"names":["after"],"content":"- after: y"}}));
        c.row(json!({"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":["mcp__kubernetes__pods","mcp__mcr__ask","mcp__mcr__reply","mcp__mcr__listen","mcp__mcr__whoami"]}}));
        c.row(json!({"type":"attachment","attachment":{"type":"mcp_instructions_delta","addedNames":["kubernetes"],"addedBlocks":["## kubernetes"]}}));
        let s = &c.session.context.start;
        let sizes = |pairs: &[(&str, u64)]| pairs.iter().map(|(name, bytes)| (name.to_string(), *bytes)).collect::<BTreeMap<_, _>>();
        assert_eq!(s.system, 8);
        assert_eq!(s.tools, sizes(&[("Read", size("Read")), ("mcp__mcr__whoami", size("mcp__mcr__whoami"))]));
        assert_eq!((s.tools_now, s.tool_bytes_now), (3, size("Read") + size("mcp__mcr__whoami") + size("mcp__mcr__ask")));
        // An entry runs to the next entry's start; a name inside a line is no entry, and "gone" has none
        assert_eq!(s.skills, sizes(&[("deploy", first.len() as u64), ("ship-local", second.len() as u64), ("plug:late", third.len() as u64), ("other", 11)]));
        assert_eq!((s.skills_listed, s.skill_listings, s.skill_bytes_sent), (5, 3, listing.len() as u64 + 30 + 10));
        let listed = |count, bytes| Listed { count, bytes };
        assert_eq!(s.deferred, BTreeMap::from([
            ("built-in".to_string(), listed(1, named("CronCreate"))),
            ("home-assistant".to_string(), listed(1, named("mcp__home-assistant__x__y"))),
            ("linear".to_string(), listed(1, named("mcp__linear__find"))),
            ("mcr".to_string(), listed(3, named("mcp__mcr__ask") + named("mcp__mcr__reply") + named("mcp__mcr__listen"))),
        ]));
        assert_eq!(s.mcp_instructions, sizes(&[("atlassian", 12), ("linear", 9), ("mcr", 12)]));
        assert_eq!(s.files, sizes(&[("app/CLAUDE.md", 10), ("memory/MEMORY.md", 5)]));
        assert_eq!(s.agents, 18);
        // A list of sessions carries the figures, not the maps
        let brief = c.session.summary().context;
        assert_eq!((brief.start.clone(), brief.held.len(), brief.carried.len()), (StartParts::default(), 0, 0));
        // Nothing of the text is kept
        let kept = serde_json::to_string(&c.session.context).unwrap();
        assert!(!kept.contains("Deploys") && !kept.contains("rules") && !kept.contains("another prompt"), "{kept}");

        // Another agent records none of it
        let mut x = Indexed::new(Path::new("b.jsonl"), "codex");
        x.row(json!({"type":"attachment","attachment":{"type":"instructions","files":[{"path":"/x/A.md","content":"0123"}]}}));
        assert_eq!(x.session.context.start, StartParts::default());

        // A map that is full adds the rest up under one name
        let mut map = BTreeMap::new();
        for n in 0..MAX_PARTS + 3 {
            part(&mut map, &format!("tool-{n:04}"), 2);
        }
        part(&mut map, "tool-0001", 5);
        assert_eq!((map.len(), map[OTHER_PARTS], map["tool-0001"]), (MAX_PARTS + 1, 6, 7));
        part(&mut map, &"n".repeat(MAX_PART_NAME + 9), 1);
        assert_eq!(map[OTHER_PARTS], 7);
    }
    /// MCR-47: a tool's result is read again by every response that follows
    /// it until a compaction, so `carried` ranks tools by what they cost
    #[test]
    fn responses_are_counted_once_and_tool_output_is_carried_until_a_compaction() {
        let mut c = Indexed::new(Path::new("a.jsonl"), "claude");
        let turn = |id: &str, read: u64, side: bool| json!({"type":"assistant","isSidechain":side,"message":{"id":id,"model":"opus","usage":{"input_tokens":0,"cache_read_input_tokens":read,"output_tokens":1},
            "content":[{"type":"tool_use","id":format!("call-{id}"),"name":"Read","input":{}}]}});
        let result = |id: &str, text: &str| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":format!("call-{id}"),"content":text}]}});
        c.row(turn("m1", 100_000, false));
        // Claude writes a row per content block: the same response again counts nothing
        c.row(turn("m1", 100_000, false));
        c.row(result("m1", "0123456789"));
        c.row(turn("m2", 250_000, false));
        c.row(result("m2", "01234"));
        // A subagent's response inside the file read none of this context
        c.row(turn("s1", 900_000, true));
        c.row(turn("m3", 300_000, false));
        let ctx = &c.session.context;
        assert_eq!((ctx.responses, ctx.context_sum, ctx.large_responses, ctx.large_sum), (3, 650_000, 2, 550_000));
        assert_eq!((ctx.held.get("Read"), ctx.carried.get("Read")), (Some(&15), Some(&25)), "10 bytes read by two responses, 5 by one");
        c.row(json!({"type":"user","isCompactSummary":true,"message":{"content":"summary"}}));
        c.row(turn("m4", 1_000, false));
        let ctx = &c.session.context;
        assert_eq!((ctx.responses, ctx.held.get("Read"), ctx.carried.get("Read"), ctx.tool_bytes.get("Read")), (4, None, Some(&25), Some(&15)), "a compaction takes the output out of the context, not out of the totals");

        let mut x = Indexed::new(Path::new("b.jsonl"), "codex");
        let count = |input: u64| json!({"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":input}}}});
        x.row(json!({"type":"response_item","payload":{"type":"function_call","name":"shell","call_id":"c1","arguments":"{}"}}));
        x.row(json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"abcd"}}));
        x.row(count(40_000));
        x.row(count(210_000));
        x.row(json!({"type":"compacted","payload":{"message":"compacted"}}));
        x.row(count(9_000));
        let ctx = &x.session.context;
        assert_eq!((ctx.responses, ctx.context_sum, ctx.large_responses, ctx.carried.get("shell"), ctx.held.get("shell")), (3, 259_000, 1, Some(&8), None));

        // Codex writes a token_count again whose total did not move (a rate
        // limit update): no second response (review 19448)
        let mut x = Indexed::new(Path::new("c.jsonl"), "codex");
        let count = |input: u64, total: u64| json!({"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":input},"total_token_usage":{"input_tokens":total,"total_tokens":total}}}});
        x.row(count(40_000, 40_000));
        x.row(count(40_000, 40_000));
        x.row(count(50_000, 90_000));
        let ctx = &x.session.context;
        assert_eq!((ctx.responses, ctx.context_sum, ctx.now), (2, 90_000, 50_000));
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
    fn profile_ignores_tool_only_keys_even_after_index_reload() {
        let mut i = Indexed::new(Path::new("a.jsonl"), "codex");
        i.session.id = "a".into();
        i.session.event("", "user", "Check CORE-152".into(), None);
        i.session.tool_event("", "result", "CORE-163 CORE-206".into(), None, ToolFact::default());
        i.session.event("", "assistant", "Fixed CORE-206".into(), None);
        i.session.event("", "memory", "CORE-222".into(), None);
        let mut index = Index::default();
        index.files.insert("a.jsonl".into(), serde_json::from_value(serde_json::to_value(i).unwrap()).unwrap());
        let stats = index.stats_of("codex", "a").unwrap();
        assert_eq!(stats.tickets.into_iter().collect::<Vec<_>>(), ["CORE-152", "CORE-206"]);
        assert_eq!(index.summary_of("codex", "a").unwrap().tickets.len(), 4);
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
    /// The rows `row` reads must pass the file's filter too: the start of a
    /// session (MCR-47) and a compaction's boundary (MCR-317) come from kinds
    /// the conversation itself does not have
    #[test]
    fn a_claude_file_gives_its_start_and_the_size_a_compaction_left() {
        let path = std::env::temp_dir().join(format!("agent-mcr-start-test-{}.jsonl", std::process::id()));
        let rows = [
            json!({"type":"api-request-shape","shape":{"system":[{"type":"text","text":"prompt"}],"tools":[{"name":"Read","description":"d","input_schema":{}}]}}),
            json!({"type":"attachment","attachment":{"type":"skill_listing","isInitial":true,"skillCount":1,"names":["deploy"],"content":"- deploy: Deploys."}}),
            json!({"type":"assistant","message":{"id":"m1","model":"opus","usage":{"input_tokens":10,"cache_read_input_tokens":9_000,"output_tokens":1},"content":[]}}),
            json!({"type":"system","subtype":"compact_boundary","compactMetadata":{"preTokens":9_010,"postTokens":700}}),
            json!({"type":"user","isCompactSummary":true,"message":{"content":"summary"}}),
            // A kind with nothing to read changes nothing
            json!({"type":"file-history-snapshot","snapshot":{}}),
        ];
        let text: String = rows.iter().map(|r| format!("{r}\n")).collect();
        fs::write(&path, text).unwrap();
        let mut i = Indexed::new(&path, "claude");
        i.read(&path, None, &mut ScanCounters::default(), RefreshSource::Discovery).unwrap();
        let ctx = &i.session.context;
        assert_eq!((ctx.start.system, ctx.start.tools.len(), ctx.start.skills.get("deploy")), (6, 1, Some(&18)));
        assert_eq!((ctx.now, ctx.peak, ctx.compactions, ctx.responses), (700, 9_010, 1, 1), "the boundary's size, not the one before the compaction");
        assert_eq!(i.session.malformed_lines, 0);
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
        i.read(&path, None, &mut ScanCounters::default(), RefreshSource::Discovery).unwrap();
        assert_eq!(i.offset, 0);
        fs::write(
            &path,
            b"{\"type\":\"user\",\"message\":{\"content\":\"CORE-123 hello\"}}\n",
        )
        .unwrap();
        i.read(&path, None, &mut ScanCounters::default(), RefreshSource::Discovery).unwrap();
        i.read(&path, None, &mut ScanCounters::default(), RefreshSource::Discovery).unwrap();
        assert_eq!(i.session.event_count, 1);
        assert!(i.session.tickets.contains("CORE-123"));
        fs::write(&path, b"{}\n").unwrap();
        i.read(&path, None, &mut ScanCounters::default(), RefreshSource::Discovery).unwrap();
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
            let _ = tx.send((index.read(&pipe, None, &mut ScanCounters::default(), RefreshSource::Discovery).is_err(), events_before(&pipe, "claude", 1).is_err()));
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the index waited on a pipe"), (true, true));
    }
    /// A folder that cannot be listed, or a root whose lookup fails, is an
    /// error, and a walk with an error prunes nothing (MCR-370). Main took a
    /// folder that can be read but not searched, and a root below a folder
    /// without search permission, for empty and deleted their history; a
    /// folder that cannot be read at all was an error on main too.
    #[cfg(unix)]
    #[test]
    fn an_enumeration_error_keeps_the_files() {
        use std::os::unix::fs::PermissionsExt;
        let (home, path, cache) = persistent_fixture("enumeration");
        let other = claude_transcript(&home, "other", "session-2.jsonl");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        for p in [&path, &other] {
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s","message":{"content":"kept"}}));
        }
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        assert_eq!(drain(&mut index, &home).sessions.len(), 2);
        // The root can be read but not searched: its folders are listed and
        // their lookup fails (main's `exists()` said false, with no error)
        let projects = home.join(".claude/projects");
        fs::set_permissions(&projects, fs::Permissions::from_mode(0o644)).unwrap();
        let failed = index.scan(&home, None);
        fs::set_permissions(&projects, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!failed.errors.is_empty(), "a folder without search permission was taken for empty");
        assert_eq!(failed.sessions.len(), 2);
        // A folder that cannot be read: an error on main too
        let folder = other.parent().unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o000)).unwrap();
        let failed = index.scan(&home, None);
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!failed.errors.is_empty(), "the folder could be read");
        assert_eq!(failed.sessions.len(), 2);
        // An ancestor of a root without search permission: the root's lookup
        // fails, which is not a root that is absent (MCR-370)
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
    /// A kept walk is reused only while the wall clock agrees: a Mac that
    /// slept (its `Instant` stood still) or a clock set back walks again;
    /// opening or clearing the cache drops it (MCR-332).
    #[test]
    fn a_kept_walk_ends_with_sleep_a_clock_set_back_or_a_cleared_cache() {
        let (home, path, cache) = persistent_fixture("kept");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s","message":{"content":"one"}}));
        let mut index = Index::shared();
        // A window no scheduling delay closes
        index.reuse = Duration::from_secs(3600);
        // The walks one scan made
        let walked = |index: &mut Index| {
            let before = index.counters().walks;
            index.scan(&home, None);
            index.counters().walks - before
        };
        // A walk kept before the cache was opened is not reused after it
        assert_eq!(walked(&mut index), 1, "walked");
        assert_eq!(walked(&mut index), 0, "reused before the cache");
        index.open_cache(&cache).unwrap();
        assert_eq!(walked(&mut index), 1, "walked after opening the cache");
        assert_eq!(walked(&mut index), 0, "reused");
        // Asleep for two hours: the wall clock moved, the `Instant` did not
        index.walked.as_mut().unwrap().wall -= Duration::from_secs(7200);
        assert_eq!(walked(&mut index), 1, "walked after sleep");
        // A clock set back: the walk lies in the future
        index.walked.as_mut().unwrap().wall += Duration::from_secs(7200);
        assert_eq!(walked(&mut index), 1, "walked after the clock went back");
        assert_eq!(walked(&mut index), 0, "reused again");
        index.clear_cache().unwrap();
        assert_eq!(walked(&mut index), 1, "walked after clearing the cache");
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    fn claude_usage(id: &str, input: u64) -> Value {
        json!({"type":"assistant","message":{"id":id,"model":"opus","usage":{"input_tokens":input,"output_tokens":1},"content":[{"type":"text","text":format!("reply {id}")}]}})
    }
    /// Within the window of a complete walk a scan opens and asks nothing,
    /// answers with that walk's rows and time, and prunes nothing (MCR-332).
    #[test]
    fn a_second_scan_inside_the_window_opens_no_file() {
        let (home, path, cache) = persistent_fixture("reuse");
        let other = claude_transcript(&home, "other", "session-2.jsonl");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        for p in [&path, &other] {
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s","message":{"content":"first"}}));
        }
        let mut index = Index::shared();
        // A window no scheduling delay closes
        let window = Duration::from_secs(3600);
        index.reuse = window;
        index.open_cache(&cache).unwrap();
        let first = index.scan(&home, None);
        assert_eq!(first.sessions.len(), 2);
        // Per transcript: the walk's metadata; read's lstat, open, the fstat
        // in `open_transcript` and its own
        let after_first = index.counters();
        assert_eq!((after_first.walks, after_first.opens, after_first.stats), (1, 2, 8));
        append(&path, json!({"type":"user","message":{"content":"second"}}));
        // Inside the window: no walk, no metadata call, no file opened, and
        // the rows are those of the walk, by every caller, with its time
        std::thread::sleep(Duration::from_millis(5));
        let reused = index.scan(&home, None);
        assert_eq!(reused.indexed_at, first.indexed_at, "the walk's time");
        let picked = index.scan_where(&home, None, |s| s.source == path.to_string_lossy());
        let now = index.counters();
        assert_eq!((now.scans, now.walks, now.opens, now.stats, now.reused), (3, 1, 2, 8, 2));
        assert_eq!(reused.scanned_files, 2);
        assert_eq!(reused.bytes_read, 0);
        assert_eq!(picked.sessions.len(), 1);
        assert!(reused.sessions.iter().all(|s| s.event_count == 1));
        // A walk opens every transcript, as on main; the grown one is read,
        // reloaded from its checkpoint, saved and parked
        index.reuse = Duration::ZERO;
        let before = index.counters();
        let next = index.scan(&home, None);
        let now = index.counters();
        assert_eq!((now.opens - before.opens, now.stats - before.stats), (2, 8));
        assert_eq!((now.reloads - before.reloads, now.checkpoints - before.checkpoints), (1, 1));
        assert!(index.files[&path].parked);
        let grown = next.sessions.iter().position(|s| s.source == path.to_string_lossy()).unwrap();
        assert_eq!(next.sessions[grown].event_count, 2);
        // The reuse path never prunes: a deleted file stays until a walk
        index.reuse = window;
        fs::remove_file(&other).unwrap();
        assert_eq!(index.scan(&home, None).sessions.len(), 2);
        index.reuse = Duration::ZERO;
        assert_eq!(index.scan(&home, None).sessions.len(), 1);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// Only a complete walk of the same home is reused: one that left a
    /// transcript pending or had an error is not, so the Journal's retry
    /// while ingestion is pending walks and gets the rows, as on main
    /// (MCR-332).
    #[test]
    fn only_a_complete_walk_of_the_same_home_is_reused() {
        let (home, first, _) = persistent_fixture("complete");
        let second = claude_transcript(&home, "other", "second.jsonl");
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        append(&second, json!({"type":"user","cwd":home.join("repo"),"sessionId":"b","message":{"content":"one"}}));
        let older = std::time::SystemTime::now() - Duration::from_secs(60);
        fs::File::options().append(true).open(&second).unwrap().set_modified(older).unwrap();
        append(&first, json!({"type":"user","cwd":home.join("repo"),"sessionId":"a","message":{"content":"one"}}));
        let mut index = Index::shared();
        index.reuse = Duration::from_secs(3600);
        // The first transcript's read spends main's 750 ms: the second, new,
        // is not read and is pending
        index.after_read = Some((first.clone(), Box::new(|| std::thread::sleep(Duration::from_millis(800)))));
        let partial = index.scan(&home, None);
        index.after_read = None;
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
            let window = std::mem::replace(&mut index.reuse, Duration::ZERO);
            let failed = index.scan(&other, None);
            index.reuse = window;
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
    /// A transcript that grows after its read, before its save, is pending,
    /// as on main (its metadata after the save): the walk is not reused, and
    /// the retry gets the new event (MCR-332).
    #[test]
    fn growth_during_a_save_is_pending() {
        let (home, path, cache) = persistent_fixture("grows");
        append(&path, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s1","message":{"content":"one"}}));
        let mut index = Index::shared();
        index.reuse = Duration::from_secs(3600);
        index.open_cache(&cache).unwrap();
        index.scan(&home, None);
        // Past the window of that complete walk
        index.walked = None;
        append(&path, json!({"type":"user","message":{"content":"two"}}));
        let grown = path.clone();
        index.after_read = Some((path.clone(), Box::new(move || append(&grown, json!({"type":"user","message":{"content":"three"}})))));
        let walks = index.counters().walks;
        let scan = index.scan(&home, None);
        index.after_read = None;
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
    /// The counters count what happened: no save without a database, and
    /// no open (nor `fstat`) for a transcript that could not be opened
    /// (MCR-332).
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
        // The walk's metadata; read's lstat, open and two fstats
        assert_eq!((c.opens, c.stats, c.checkpoints), (1, 4, 0));
        append(&path, json!({"type":"user","message":{"content":"two"}}));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        let refused = index.scan(&home, None);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(refused.errors.len(), 1, "{:?}", refused.errors);
        let d = index.counters();
        // The walk's metadata and read's lstat; the open failed
        assert_eq!((d.opens - c.opens, d.stats - c.stats), (0, 2));
        fs::remove_dir_all(home).unwrap();
    }
    /// A transcript whose save failed is saved by the next walk, though its
    /// file did not change, as on main (it stays dirty).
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
    /// A walk whose read budget ran out before a listed transcript is not
    /// reused, though nothing is pending: a caught-up transcript replaced by
    /// one of the same length and time adds nothing to main's pending count
    /// (MCR-332 review 18556). The next scan, inside the production window,
    /// walks and shows the new title.
    #[test]
    fn a_walk_that_skipped_a_transcript_is_not_reused() {
        let (home, first, _) = persistent_fixture("skipped");
        let second = claude_transcript(&home, "other", "second.jsonl");
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        append(&first, json!({"type":"user","cwd":home.join("repo"),"sessionId":"a","message":{"content":"the newer one"}}));
        let line = |title: &str| format!("{}\n", json!({"type":"user","cwd":home.join("repo"),"sessionId":"b","message":{"content":title}}));
        fs::write(&second, line("alpha title text")).unwrap();
        let older = std::time::SystemTime::now() - Duration::from_secs(60);
        fs::File::options().append(true).open(&second).unwrap().set_modified(older).unwrap();
        let mut index = Index::shared();
        assert_eq!(index.reuse, SCAN_REUSE);
        let title = |s: &Snapshot| s.sessions.iter().find(|s| s.id == "b").unwrap().title.clone();
        assert_eq!(title(&index.scan(&home, None)), "alpha title text");
        // Replaced by another file of the same length, its time kept
        let replacement = second.with_extension("new");
        fs::write(&replacement, line("bravo title text")).unwrap();
        fs::File::options().append(true).open(&replacement).unwrap().set_modified(older).unwrap();
        fs::rename(&replacement, &second).unwrap();
        // Past the window of the first walk; the newer transcript spends the
        // read budget, so the walk reaches the replaced one after it
        index.walked = None;
        index.after_read = Some((first.clone(), Box::new(|| std::thread::sleep(Duration::from_millis(800)))));
        let skipping = index.scan(&home, None);
        index.after_read = None;
        assert!(skipping.errors.is_empty(), "{:?}", skipping.errors);
        assert_eq!(skipping.pending_files, 0, "main's pending count");
        assert_eq!(title(&skipping), "alpha title text", "not read");
        // At once, inside the production window: a walk, with the new title
        let walks = index.counters().walks;
        let next = index.scan(&home, None);
        assert_eq!(index.counters().walks, walks + 1, "reused a walk that skipped a transcript");
        assert_eq!(title(&next), "bravo title text");
        fs::remove_dir_all(home).unwrap();
    }
    /// Two files at one path, the second renamed over the first with the same
    /// length and modified time, have different identities on Windows; one
    /// file opened twice keeps its identity (MCR-392).
    #[cfg(windows)]
    #[test]
    fn a_file_renamed_over_a_transcript_has_another_identity() {
        let dir = std::env::temp_dir().join(format!("mcr-identity-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.jsonl");
        let older = std::time::SystemTime::now() - Duration::from_secs(60);
        let make = |p: &Path, text: &str| {
            fs::write(p, text).unwrap();
            fs::File::options().append(true).open(p).unwrap().set_modified(older).unwrap();
        };
        let identity = |p: &Path| {
            let file = open_transcript(p).unwrap();
            let meta = file.metadata().unwrap();
            (transcript_identity(&file, &meta), meta.len(), meta.modified().unwrap())
        };
        // `serial:index`, not the creation-time fallback, so a failed lookup
        // cannot pass the `assert_ne!` below
        let file_id = |id: &str| {
            let parts: Vec<&str> = id.split(':').collect();
            parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        };
        make(&path, "alpha\n");
        let first = identity(&path);
        assert!(file_id(&first.0), "{}", first.0);
        assert_eq!(identity(&path), first, "the same file");
        let replacement = dir.join("t.new");
        make(&replacement, "bravo\n");
        fs::rename(&replacement, &path).unwrap();
        let second = identity(&path);
        assert!(file_id(&second.0), "{}", second.0);
        assert_eq!((second.1, second.2), (first.1, first.2), "same length and time");
        assert_ne!(second.0, first.0);
        fs::remove_dir_all(dir).unwrap();
    }
    /// A walk that leaves a row to save is not reused, though it had no error
    /// and nothing pending (MCR-332 review 18551, 3): a save refused once,
    /// then a walk that reaches the row after the read budget. The next scan
    /// walks and saves it.
    #[test]
    fn a_walk_that_left_a_save_is_not_reused() {
        let (home, first, cache) = persistent_fixture("outstanding");
        let second = claude_transcript(&home, "other", "second.jsonl");
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        append(&first, json!({"type":"user","cwd":home.join("repo"),"sessionId":"a","message":{"content":"one"}}));
        append(&second, json!({"type":"user","cwd":home.join("repo"),"sessionId":"b","message":{"content":"one"}}));
        let older = std::time::SystemTime::now() - Duration::from_secs(60);
        let age = |p: &Path| fs::File::options().append(true).open(p).unwrap().set_modified(older).unwrap();
        age(&second);
        let mut index = Index::shared();
        index.reuse = Duration::from_secs(3600);
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        let stored = |index: &mut Index| {
            let rows = index.database.as_mut().unwrap().rows("SELECT count(*) FROM events WHERE path=?1", &[second.to_string_lossy().as_ref()]).unwrap();
            rows[0][0].clone()
        };
        // The second's next event is read, and its save refused once
        let refused = second.to_string_lossy().to_string();
        index.database.as_mut().unwrap().batch(sqlx::AssertSqlSafe(format!("CREATE TRIGGER no_update BEFORE UPDATE ON files WHEN NEW.path='{refused}' BEGIN SELECT RAISE(ABORT,'rejected'); END;"))).unwrap();
        append(&second, json!({"type":"user","message":{"content":"two"}}));
        age(&second);
        index.walked = None;
        let failed = index.scan(&home, None);
        assert!(failed.errors.iter().any(|e| e.starts_with("Persist")), "{:?}", failed.errors);
        assert!(index.files[&second].dirty);
        index.database.as_mut().unwrap().batch("DROP TRIGGER no_update;").unwrap();
        // The first, newer, spends the read budget: the walk reaches the
        // second after it, so neither reads nor saves it
        append(&first, json!({"type":"user","message":{"content":"two"}}));
        index.after_read = Some((first.clone(), Box::new(|| std::thread::sleep(Duration::from_millis(800)))));
        let quiet = index.scan(&home, None);
        index.after_read = None;
        assert!(quiet.errors.is_empty(), "{:?}", quiet.errors);
        assert_eq!(quiet.pending_files, 0, "main's pending count");
        assert_eq!(index.analysis_coverage()["pendingFiles"], 1);
        assert!(index.files[&second].dirty);
        assert_eq!(stored(&mut index), "1");
        // The next scan, inside the window, walks and saves it
        let walks = index.counters().walks;
        let saved = index.scan(&home, None);
        assert_eq!(index.counters().walks, walks + 1, "reused a walk that left a save");
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        assert!(!index.files[&second].dirty);
        assert_eq!(stored(&mut index), "2");
        assert_eq!(index.analysis_coverage()["pendingFiles"], 0);
        // Now complete: reused
        index.scan(&home, None);
        assert_eq!(index.counters().walks, walks + 1);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A walk with a listing error is not reused, though it left nothing
    /// pending and no row to save: the folder's files are not listed (MCR-370),
    /// and a reused answer would say no error (MCR-332).
    #[cfg(unix)]
    #[test]
    fn a_walk_with_a_listing_error_is_not_reused() {
        use std::os::unix::fs::PermissionsExt;
        let (home, path, _) = persistent_fixture("listing");
        let other = claude_transcript(&home, "other", "session-2.jsonl");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        for p in [&path, &other] {
            append(p, json!({"type":"user","cwd":home.join("repo"),"sessionId":"s","message":{"content":"one"}}));
        }
        let mut index = Index::shared();
        index.reuse = Duration::from_secs(3600);
        let folder = other.parent().unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o000)).unwrap();
        let first = index.scan(&home, None);
        let second = index.scan(&home, None);
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((first.pending_files, second.pending_files), (0, 0));
        assert!(!first.errors.is_empty(), "the folder could be listed");
        assert_eq!(index.counters().walks, 2, "reused a walk with an error");
        assert!(!second.errors.is_empty(), "{:?}", second.errors);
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
        reading.read(&path, None, &mut ScanCounters::default(), RefreshSource::Discovery).unwrap();
        let mut old = serde_json::to_value(&reading).unwrap();
        old["session"]["events"] = json!([]);
        for field in ["conversationId", "mixedIds", "liveRevision"] {
            old["session"].as_object_mut().unwrap().remove(field);
        }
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
    /// Event reads only read SQLite, as on main: none waits for another
    /// writer under the grant and index locks, and revocation is not held
    /// up (MCR-332).
    #[test]
    fn event_reads_do_not_wait_for_a_writer() {
        use crate::session_analysis::Grant;
        use crate::session_mcp::Service;
        use std::sync::{Arc, Mutex};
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
        // Keep the writer locked through every read and revocation. A
        // competing write must fail immediately, even on a paused runner.
        let db = index.database.as_mut().unwrap();
        db.batch("PRAGMA busy_timeout=0").unwrap();
        assert!(db.batch("BEGIN IMMEDIATE").is_err());
        db.expect_reads_only = true;
        let events = index.analysis_events("claude", "s1", 0, 100).unwrap();
        let recent = index.cached_events("claude", "s1", count).unwrap().unwrap();
        let memory = index.memory_events("claude", "s1").unwrap();
        assert_eq!(events.iter().map(|e| e.seq).collect::<Vec<_>>(), (1..=count).collect::<Vec<_>>());
        assert_eq!(recent.iter().map(|e| e.seq).collect::<Vec<_>>(), (1..=count).collect::<Vec<_>>());
        assert_eq!(events.last().unwrap().text, "reply m3");
        assert_eq!(memory.len(), 1);
        // An MCP client reading that session while the grant is revoked
        let index = Arc::new(Mutex::new(index));
        let service = Arc::new(Service::default());
        *service.grant.lock().unwrap() = Grant { enabled: true, excerpts: true, ..Grant::default() };
        service.call(&index, "test", "get_session", json!({"session":"claude:s1"})).unwrap();
        let (answering, answered_once) = std::sync::mpsc::channel();
        let reader = {
            let (service, index) = (service.clone(), index.clone());
            std::thread::spawn(move || {
                let mut answered = 0;
                while service.call(&index, "test", "get_session", json!({"session":"claude:s1"})).is_ok() {
                    answered += 1;
                    let _ = answering.send(());
                }
                answered
            })
        };
        // Revoked while the reader is answering
        answered_once.recv().unwrap();
        service.revoke();
        assert!(reader.join().unwrap() > 0);
        assert!(service.call(&index, "test", "get_session", json!({"session":"claude:s1"})).is_err());
        other.batch("ROLLBACK").unwrap();
        drop(other);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A save that failed stops no other save: the next transcript read in
    /// the walk is saved too, as on main.
    #[test]
    fn a_save_that_failed_stops_no_other() {
        let (home, first, cache) = persistent_fixture("other");
        let second = claude_transcript(&home, "other", "second.jsonl");
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        append(&first, json!({"type":"user","cwd":home.join("repo"),"sessionId":"a","message":{"content":"one"}}));
        append(&second, json!({"type":"user","cwd":home.join("repo"),"sessionId":"b","message":{"content":"one"}}));
        let mut index = Index::default();
        index.open_cache(&cache).unwrap();
        drain(&mut index, &home);
        let refused = first.to_string_lossy().to_string();
        index.database.as_mut().unwrap().batch(sqlx::AssertSqlSafe(format!("CREATE TRIGGER no_update BEFORE UPDATE ON files WHEN NEW.path='{refused}' BEGIN SELECT RAISE(ABORT,'rejected'); END;"))).unwrap();
        // The refused one is newer, so it is read and saved first
        append(&second, json!({"type":"user","message":{"content":"two"}}));
        let older = std::time::SystemTime::now() - Duration::from_secs(60);
        fs::File::options().append(true).open(&second).unwrap().set_modified(older).unwrap();
        append(&first, json!({"type":"user","message":{"content":"two"}}));
        let scan = index.scan(&home, None);
        assert_eq!(scan.errors.len(), 1, "{:?}", scan.errors);
        assert!(scan.errors[0].contains(&refused), "{:?}", scan.errors);
        assert!(!index.files[&second].dirty, "saved");
        assert_eq!(index.cached_events("claude", "b", 10).unwrap().unwrap().len(), 2);
        drop(index);
        fs::remove_dir_all(home).unwrap();
    }
    /// A walk with a read error prunes nothing, as on main: under a held
    /// writer it begins no deletion, so it does not wait.
    #[cfg(unix)]
    #[test]
    fn a_read_error_prunes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let (home, path, cache) = persistent_fixture("unreadable");
        let gone = claude_transcript(&home, "other", "gone.jsonl");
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

    #[test]
    fn antigravity_sessions_and_subagents_are_indexed_with_summaries_db() {
        let home = std::env::temp_dir().join(format!("amcr-agy-sess-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let parent_id = "11111111-2222-4333-8444-555555555555";
        let child_id = "22222222-2222-4333-8444-555555555555";
        let agy_root = home.join(".gemini/antigravity-cli");
        for (id, rows) in [
            (
                parent_id,
                vec![
                    json!({"type":"USER_INPUT","created_at":"2026-12-15T10:00:00Z","content":"<USER_REQUEST>\nInspect parser\n</USER_REQUEST>"}),
                    json!({"type":"PLANNER_RESPONSE","step_index":0,"created_at":"2026-12-15T10:00:05Z","model":"gemini-4-hydrogen-low","input_tokens":100,"cache_read_tokens":400,"output_tokens":30,"content":"Reading file","tool_calls":[{"id":"c1","name":"read_file","args":{"path":"a.rs"}}]}),
                    json!({"type":"GENERIC","created_at":"2026-12-15T10:00:06Z","content":"fn main() {}","exit_code":0}),
                ],
            ),
            (
                child_id,
                vec![
                    json!({"type":"USER_INPUT","created_at":"2026-12-15T10:01:00Z","content":"Check child"}),
                    json!({"type":"PLANNER_RESPONSE","step_index":0,"created_at":"2026-12-15T10:01:05Z","model":"gemini-4-hydrogen-low","input_tokens":20,"cache_read_tokens":80,"output_tokens":5,"content":"Done"}),
                ],
            ),
        ] {
            let log_dir = agy_root.join("brain").join(id).join(".system_generated/logs");
            fs::create_dir_all(&log_dir).unwrap();
            let path = log_dir.join("transcript_full.jsonl");
            for r in rows {
                append(&path, r);
            }
        }
        let mut db = Database::open(&agy_root.join("conversation_summaries.db"), false, false).unwrap();
        db.batch(
            "CREATE TABLE conversation_summaries(
                conversation_id TEXT PRIMARY KEY,
                title TEXT,
                workspace_uris TEXT,
                parent_conversation_id TEXT,
                status TEXT,
                not_fully_idle INTEGER,
                last_modified_time TEXT
            );",
        )
        .unwrap();
        db.execute(
            "INSERT INTO conversation_summaries VALUES(?1,?2,?3,?4,?5,?6,?7)",
            &[parent_id, "DB Title", "[\"file:///work/agy%20app\"]", "", "CASCADE_RUN_STATUS_IDLE", "0", "2026-12-15 10:00:07+00:00"],
        )
        .unwrap();
        db.execute(
            "INSERT INTO conversation_summaries VALUES(?1,?2,?3,?4,?5,?6,?7)",
            &[child_id, "Subagent work", "[\"file:///work/agy%20app\"]", parent_id, "CASCADE_RUN_STATUS_RUNNING", "1", "2026-12-15 10:01:06+00:00"],
        )
        .unwrap();
        drop(db);

        let mut index = Index::default();
        let res = index.scan(&home, None);
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        assert_eq!(res.sessions.len(), 2);
        let parent = res.sessions.iter().find(|s| s.id == parent_id).unwrap();
        assert_eq!(parent.provider, "antigravity");
        assert_eq!(parent.cwd, "/work/agy app");
        assert_eq!(parent.title, "DB Title");
        assert_eq!(parent.usage.input, 500);
        assert_eq!(parent.usage.cached, 400);
        assert_eq!(parent.usage.output, 30);
        let child = res.sessions.iter().find(|s| s.id == child_id).unwrap();
        assert_eq!(child.parent_id.as_deref(), Some(parent_id));
        let subs = crate::sessions::antigravity::list_subagent_summaries(&home, parent_id, 0);
        assert_eq!(subs.len(), 1);
        assert_eq!((subs[0].id.as_str(), subs[0].finished()), (child_id, false));
        drop(index);
        let _ = fs::remove_dir_all(home);
    }
}
