//! One adapter per agent program. Everything the harness has to know about a
//! particular agent is here: how it is launched and resumed, which files its
//! launch reads, how its conversation is found again, how a turn is stopped
//! and how it reports. The harness service asks the adapter and never names
//! an agent itself, so another agent is another adapter.

use crate::harness::{claude_file_names, claude_mcp, claude_plugin, claude_settings, hooks_for, Resumable, Subagent, AGENT_SERVER, PEER_NOTE};
use serde::Serialize;
#[cfg(any(unix, test))]
use serde_json::json;
use std::io::Read;
use std::path::Path;

pub mod envelope;
mod plugins;
/// For the tests of other modules: the block an OpenCode launch carries
#[cfg(test)]
pub use plugins::opencode_permission;
pub use envelope::{Envelope, Facts};
use envelope::{Conversation, Guard, History, Install, Intake, Kind, Mcp, Note, Prompt, Rung, Screen, Signals, State, Store, Surface, Tools, UnderRoot};
use crate::features::Channel;
use crate::inference::{Api, Resolved, KEYLESS};
// The golden record, the same on every system (golden.rs, MCR-418)
#[cfg(test)]
mod golden;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: &'static str,
    pub label: &'static str,
    pub command: &'static str,
    pub can_supervise: bool,
    pub task_tracking: bool,
    /// A bare session of it the operator starts by hand starts in plan mode
    /// unless they say otherwise (MCR-318): `Expresses::plan_first`, for the app
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plan_first: bool,
}

pub fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub use crate::transcripts::{is_uuid, Records};

pub fn modified_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The first JSON string value of `key` in the head of a transcript. Lines
/// can be megabytes long, so this never parses whole lines.
pub fn head_value(path: &Path, key: &str, limit: u64) -> Option<String> {
    // A regular file only: a named pipe in an agent's folder would wait for good
    value_from(&mut crate::transcript_stats::open_regular(path).ok()?.take(limit), key)
}

/// `value_in` for a reader, read only as far as the value: it mostly stands in
/// the first few kB, and the earlier sessions ask hundreds of files at once.
/// A value cut off by the end of a step does not parse and is read further
fn value_from(reader: &mut impl Read, key: &str) -> Option<String> {
    let mut head = Vec::new();
    let mut step = 16 * 1024;
    loop {
        let read = reader.by_ref().take(step).read_to_end(&mut head).ok()?;
        if let Some(value) = value_in(&head, key) {
            return Some(value);
        }
        if (read as u64) < step {
            return None;
        }
        // As much again as there is, so the bytes searched stay below twice the head
        step = head.len() as u64;
    }
}

/// The first JSON string value of `key` in these bytes of a transcript's head.
pub fn value_in(head: &[u8], key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let at = head.windows(needle.len()).position(|w| w == needle.as_bytes())? + needle.len() - 1;
    serde_json::Deserializer::from_slice(&head[at..]).into_iter::<String>().next()?.ok()
}

fn clean_title(raw: &str) -> Option<String> {
    let t = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.len() < 4
        || t.starts_with('<')
        || t.starts_with("[SYSTEM")
        || t.starts_with('#')
    {
        return None;
    }
    Some(t.chars().take(120).collect())
}

fn extract_text(v: &serde_json::Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return clean_title(s);
    }
    if let Some(arr) = v.as_array() {
        for item in arr {
            if item.get("type").and_then(|t| t.as_str()) == Some("text") {
                if let Some(s) = item.get("text").and_then(|t| t.as_str()).and_then(clean_title) {
                    return Some(s);
                }
            }
        }
    }
    None
}

/// The words a person's Qwen Code record holds: its text parts, joined. A
/// part marked `thought` is the model's reasoning, never the person's words
/// (Qwen Code 0.29, MCR-287: Gemini-style `message.parts`, no `type` field)
fn qwen_text(v: &serde_json::Value) -> Option<String> {
    let parts = v.get("message")?.get("parts")?.as_array()?;
    let text = parts
        .iter()
        .filter(|p| p.get("thought").and_then(|t| t.as_bool()) != Some(true))
        .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
        .collect::<Vec<_>>()
        .join("\n");
    clean_title(&text)
}

#[derive(Clone, Default)]
struct TranscriptSummary {
    title: Option<String>,
    role: Option<String>,
    tags: Vec<String>,
}

fn transcript_summary(path: &Path, records: Records) -> TranscriptSummary {
    use std::collections::HashMap;
    use std::io::BufRead;
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (u64, TranscriptSummary)>>> = OnceLock::new();
    let mtime = modified_ms(path);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((cached_mtime, summary)) = guard.get(path) {
            if *cached_mtime == mtime {
                return summary.clone();
            }
        }
    }

    let Ok(file) = crate::transcript_stats::open_regular(path) else { return TranscriptSummary::default() };
    let mut reader = std::io::BufReader::new(file.take(192 * 1024));
    let mut line = String::new();
    let mut custom = None;
    let mut first_user = None;

    let mut reads = 0usize;
    let mut edits = 0usize;
    let mut shell = 0usize;
    let mut tests = 0usize;
    let mut subagents = 0usize;
    let mut ui_hits = 0usize;
    let mut rust_hits = 0usize;
    let mut py_hits = 0usize;
    let mut docs_hits = 0usize;
    let mut data_hits = 0usize;
    let mut test_file_hits = 0usize;

    for _ in 0..120 {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if line.len() <= 32 * 1024 {
            if records == Records::Antigravity {
                if first_user.is_none() && line.contains("\"USER_INPUT\"") {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                        if v.get("type").and_then(|t| t.as_str()) == Some("USER_INPUT") {
                            if let Some(raw) = v.get("content").and_then(|c| c.as_str()) {
                                first_user = clean_title(&crate::sessions::antigravity::strip_user_request_tags(raw));
                            }
                        }
                    }
                }
            } else if records == Records::Qwen {
                // No custom-title record: the title is the person's first prompt
                if first_user.is_none() && line.contains("\"type\":\"user\"") {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                        if crate::transcripts::qwen_person(&v) {
                            first_user = qwen_text(&v);
                        }
                    }
                }
            } else if records == Records::Claude {
                if line.contains("\"custom-title\"") || line.contains("\"customTitle\"") || line.contains("\"summary\"") {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                        for k in ["customTitle", "summary", "title"] {
                            if let Some(t) = v.get(k).and_then(|x| x.as_str()).and_then(clean_title) {
                                custom = Some(t);
                            }
                        }
                    }
                } else if first_user.is_none() && line.contains("\"type\":\"user\"") {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                        if v.get("type").and_then(|t| t.as_str()) == Some("user") {
                            first_user = v.get("message").and_then(|m| m.get("content")).and_then(extract_text);
                        }
                    }
                }
            } else if line.contains("\"thread_name\"") || line.contains("\"user_message\"") {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                    if let Some(t) = v.get("payload").and_then(|p| p.get("thread_name")).and_then(|x| x.as_str()).and_then(clean_title) {
                        custom = Some(t);
                    } else if first_user.is_none() && v.get("payload").and_then(|p| p.get("type")).and_then(|t| t.as_str()) == Some("user_message") {
                        first_user = v.get("payload").and_then(|p| p.get("message")).and_then(|x| x.as_str()).and_then(clean_title);
                    }
                }
            }
        }

        // Activity & scope fingerprinting from tool calls (0 LLM tokens).
        // Qwen Code names its calls `functionCall` (MCR-287); Antigravity names
        // its calls array `tool_calls`.
        if line.contains("\"tool_use\"") || line.contains("\"function_call\"") || line.contains("\"functionCall\"") || line.contains("\"apply_patch\"") || line.contains("\"tool_calls\"") {
            if ["\"Read\"", "\"Grep\"", "\"Glob\"", "\"WebSearch\"", "\"WebFetch\"", "\"read_file\"", "\"grep_search\"", "\"glob\"", "\"find_by_name\"", "\"list_dir\"", "\"view_file\""]
                .iter().any(|k| line.contains(k))
            {
                reads += 1;
            }
            if ["\"Edit\"", "\"Write\"", "\"MultiEdit\"", "\"apply_patch\"", "\"edit\"", "\"write_file\"", "\"edit_file\"", "\"write_to_file\"", "\"replace_file_content\"", "\"multi_replace_file_content\""].iter().any(|k| line.contains(k)) {
                edits += 1;
            }
            if line.contains("\"Bash\"") || line.contains("\"exec_command\"") || line.contains("\"run_shell_command\"") || line.contains("\"run_command\"") {
                shell += 1;
                if ["cargo test", "vitest", "jest", "pytest", "npm test", "playwright"].iter().any(|k| line.contains(k)) {
                    tests += 1;
                }
            }
            if line.contains("\"Agent\"") || line.contains("\"Task\"") || line.contains("\"subagent_type\"") || line.contains("\"invoke_subagent\"") {
                subagents += 1;
            }
            if [".css", ".scss", ".tsx", ".jsx"].iter().any(|ext| line.contains(ext)) {
                ui_hits += 1;
            }
            if line.contains(".rs") {
                rust_hits += 1;
            }
            if line.contains(".py") {
                py_hits += 1;
            }
            if line.contains(".md") {
                docs_hits += 1;
            }
            if line.contains(".sql") || line.contains(".prisma") {
                data_hits += 1;
            }
            if line.contains(".test.") || line.contains(".spec.") || line.contains("/tests/") {
                test_file_hits += 1;
            }
        }
    }

    let role = if subagents > 0 && edits == 0 {
        Some("Orchestrator")
    } else if tests > 0 && edits == 0 {
        Some("Tester")
    } else if tests > 0 && edits > 0 {
        Some("Builder · Tests")
    } else if edits == 0 && reads >= 3 {
        Some("Researcher")
    } else if edits > 0 && ui_hits > rust_hits + py_hits + data_hits {
        Some("UI Builder")
    } else if edits > 0 && rust_hits + py_hits + data_hits > ui_hits {
        Some("Backend")
    } else if edits > 0 {
        Some("Builder")
    } else if shell > 0 {
        Some("Runner")
    } else {
        None
    }.map(str::to_string);

    let mut scope_counts = [
        (ui_hits, "UI"),
        (rust_hits, "Rust"),
        (test_file_hits + tests, "Tests"),
        (py_hits, "Python"),
        (docs_hits, "Docs"),
        (data_hits, "Data"),
    ];
    scope_counts.sort_by_key(|a| std::cmp::Reverse(a.0));
    let tags = scope_counts
        .into_iter()
        .filter(|(c, _)| *c > 0)
        .take(2)
        .map(|(_, label)| label.to_string())
        .collect();

    let summary = TranscriptSummary { title: custom.or(first_user), role, tags };
    if let Ok(mut guard) = cache.lock() {
        // chisle: drop all at the cap; an LRU only if rescans show up in profiles
        if guard.len() >= 4096 {
            guard.clear();
        }
        guard.insert(path.to_path_buf(), (mtime, summary.clone()));
    }
    summary
}

impl Launch<'_> {
    /// What the agent is told at launch (`note`): its peers and, only where
    /// the launch really gets the memory server, that shared memory is on
    /// (MCR-783). One that gets no server keeps its own notes, so it isn't told
    fn told(&self) -> String {
        if self.memory && adapter(self.profile).takes_memory() {
            format!("{PEER_NOTE} {}", crate::memory::LAUNCH_NOTE)
        } else {
            PEER_NOTE.to_owned()
        }
    }
}

/// Codex's note carries the memory rules themselves: its model sees only the
/// first line of a server's instructions until a tool search (0.180.0). On one
/// line, as a TOML literal and `cmd.exe` take no line break
fn codex_told(l: &Launch) -> String {
    let told = l.told();
    if l.memory { format!("{told} {}", crate::memory::GUIDE.replace('\n', " ")) } else { told }
}

/// Codex's own memory off for a launch with shared memory (MCR-783). It is
/// off unless the person turned the `memories` feature on; these win over
/// their config.toml, not over a managed policy (0.180.0)
const CODEX_NO_MEMORIES: [&str; 2] = ["memories.use_memories=false", "memories.generate_memories=false"];

/// What a launch needs besides the profile.
#[derive(Default)]
pub struct Launch<'a> {
    pub profile: &'a str,
    pub supervisor: bool,
    pub exe: &'a str,
    /// Claude settings file carrying the hooks
    pub settings: &'a str,
    /// Claude MCP config file carrying the harness tools
    pub mcp: &'a str,
    /// Claude plugin folder carrying the peers skill
    pub plugin: &'a str,
    /// Tell the agent about its peers (`PEER_NOTE`)
    pub note: bool,
    /// A new conversation id chosen by the harness, so the transcript link is exact
    pub agent_session: Option<&'a str>,
    pub resume: Option<&'a str>,
    /// With `resume`: continue a copy of that conversation, under the new id
    /// in `agent_session` where the agent takes one, and leave the original
    /// as it was (MCR-125 S1). Only for an agent whose envelope says
    /// `history.fork`; `command_line` and `windows_args` refuse it otherwise
    pub fork: bool,
    pub task: Option<&'a str>,
    /// Pass the hooks that the agent runs only after the person trusted them
    /// in the agent itself (Codex, MCR-74). Unix only for now: see
    /// docs/WINDOWS_PORT.md, "Not on Windows yet"
    #[cfg_attr(windows, allow(dead_code))]
    pub own_hooks: bool,
    /// The agent profile it is launched with (MCR-126 P2): its fields reach
    /// the command line only through the adapter's fixed mapping
    /// (`profile_words`). None: today's line (a bare launch)
    pub agent: Option<&'a crate::profiles::AgentProfile>,
    /// Set only by the harness after matching an operator-configured root
    /// (MCR-152 for Claude, MCR-162 for Codex).
    pub auto_root: Option<&'a str>,
    /// The MCP servers the operator allows under that root, each name checked
    /// by `auto_mode::matching_root` (MCR-25). Claude Code only
    pub allowed_servers: &'a [String],
    /// The verdict for this launch under a matched root, after checking the
    /// executor's ceiling and Codex's reviewer support. Only fixed reasons
    /// from the harness go into the session's effective mode.
    pub codex_review: Option<Result<(), &'a str>>,
    /// Why the Codex socket profile is not passed although a root matched:
    /// the harness's launch check (`codex_sockets::check`) could not
    /// establish its policy, so the session gets plain workspace-write with
    /// its network explicitly off (MCR-162 reviews 17269 P1, 17282 P1). A
    /// fixed message, never text from the check
    pub sockets_refused: Option<&'a str>,
    /// A positive check for this launch, independent of review under the root.
    pub codex_socket_granted: bool,
    /// With the socket profile: commands may also listen on TCP, because
    /// the macOS firewall was on at the check (owner's decision 17284)
    pub codex_ports: bool,
    /// Exact hostnames from the operator's matched auto-mode root.
    pub codex_domains: &'a [String],
    /// With the socket profile and no ports: the fixed reason why not
    pub ports_refused: Option<&'a str>,
    /// With a refusal: the plain line it falls back to was run under Codex
    /// and showed no network (review 17287 P1). Otherwise Codex's managed
    /// policy decides, as for any plain line, and `effectiveMode` says so
    pub network_off_checked: bool,
    /// Memory is turned on (MCR-246): the launch gets the `mcr-memory`
    /// server and its allow rule. Off, it gets neither, so a person's own
    /// server of that name is never pre-approved (MCR-80)
    pub memory: bool,
    /// Set only by the harness, for an agent whose adapter asks for it
    /// (`Adapter::private_tmpdir`, MCR-243): the session's own `TMPDIR`,
    /// set again right before `exec` (`harness::session_argv`)
    #[cfg_attr(windows, allow(dead_code))]
    pub tmpdir: Option<&'a str>,
    /// Claude starts in plan mode whatever its profile's mode is (MCR-318):
    /// the session plans first and the operator answers its plan. The mode
    /// stays the ceiling for its executors, and a root still applies, so the
    /// session is as without this once the operator leaves plan. Set by the
    /// harness alone; no other adapter reads it
    pub plan_first: bool,
    /// A unit's validator in the operator's own folder (MCR-669), set by the
    /// harness alone. Its profile leaves it reading tools and no configured
    /// MCP server, but `--strict-mcp-config` still lets Claude Code (2.1.358)
    /// load a server of its own that uploads local files: artifacts and
    /// Claude in Chrome are turned off for the launch
    pub reads_only: bool,
    /// The inference endpoint this launch uses and its model (MCR-408),
    /// resolved by the harness from Settings → Inference and the profile
    /// (`inference::Settings::resolve`); none: the agent's own provider.
    /// Its API is one the adapter's envelope lists
    pub inference: Option<&'a Resolved>,
    /// With `inference`: the session's own config home, one for each
    /// endpoint and agent (`harness::endpoint_home`), which none of the
    /// person's agent config reaches (MCR-408 round 4). Shaped as a home:
    /// the agent's config folder is where it is below a home (`.claude`,
    /// `.codex`, `.config`), so whatever finds a conversation, a rollout or
    /// `config.toml` below a home finds the session's below this one.
    /// Required with an endpoint; an ordinary launch has none
    pub home: Option<&'a str>,
    /// Set only by the harness: the session works for a lead that delivers
    /// (MCR-136), and only that lead pushes and merges. Every adapter that
    /// can express the push and merge denies gets them on its line, whatever
    /// its profile says, bare or custom (`line_profile`; MCR-407 review
    /// rounds 3 and 4)
    pub below_delivering_lead: bool,
    /// The session's folder as checked: physical, and text without loss
    /// (`harness::launch_as`). An endpoint line goes into it right before
    /// `env -i`, so a login shell's startup file that changes folder
    /// changes nothing (review of f01330c). Required with an endpoint;
    /// read only on Unix, where endpoint launches run
    #[cfg_attr(windows, allow(dead_code))]
    pub cwd: Option<&'a str>,
}

/// The codes of `willAsk` (docs/PERMISSION_PROMPTS_DESIGN.md, section 1). An
/// answer carries these words only, never a reason, a path or a root
pub const WILL_ASK: [&str; 4] = ["no_root", "trust", "operator_reviews", "sandbox_plain"];

/// What `Launch::will_ask` needs to know besides the launch itself
pub struct AskFacts<'a> {
    pub os: &'a str,
    /// Its role, ceiling and record would let it have automatic review
    pub review_open: bool,
    /// The harness could not record Claude's folder trust for it
    pub trust_failed: bool,
    /// auto-mode.json could not be used, so whether a root covers the folder
    /// is not known: the file needs a repair, not another root
    pub roots_unread: bool,
}

impl<'a> Launch<'a> {
    /// The home of an endpoint launch, which every endpoint launch has
    fn endpoint_home(&self) -> Result<&str, String> {
        self.home.filter(|h| !h.is_empty()).ok_or_else(|| "An endpoint launch needs its own home".to_string())
    }
    /// The endpoint's model: on an endpoint launch the only model on the
    /// line (`line_profile` leaves the profile's out)
    fn endpoint_model(&self) -> Option<&str> {
        self.inference.map(|r| r.model.as_str())
    }
    /// The profile as a line renders it. Every launch goes through one
    /// (MCR-407): a launch without a profile renders its adapter's bare
    /// profile (`profiles::bare`), so the guards a profile line carries
    /// (`config_guard`, the harness's allow rules only) are on the bare line
    /// too; the session is still recorded and shown as bare. None only for
    /// an adapter with no rungs (a terminal). On an endpoint launch without
    /// its model and fallback model: the endpoint's model is the one the
    /// session uses (`Resolved::model`, the profile's when it names that
    /// endpoint), so no vendor model of a role goes to the endpoint, as after
    /// a resume that runs a conversation where it is (review of 0800a02)
    ///
    /// Below a delivering lead (`below_delivering_lead`) it holds the push
    /// and merge denies (`profiles::NO_DELIVERY_DENIES`) wherever the
    /// adapter takes them (`Surface::takes_delivery_denies`: Claude Code,
    /// Qwen Code, OpenCode), bare or from a role (MCR-407 review round 4, P2-5)
    fn line_profile(&self) -> Option<std::borrow::Cow<'a, crate::profiles::AgentProfile>> {
        let mut p = match self.agent {
            Some(p) => std::borrow::Cow::Borrowed(p),
            None => std::borrow::Cow::Owned(crate::profiles::bare(self.profile)?.profile),
        };
        if self.inference.is_some() {
            let p = p.to_mut();
            p.inference.model = None;
            p.inference.fallback_model = None;
        }
        if self.below_delivering_lead && adapter(self.profile).envelope().surface.takes_delivery_denies() {
            let missing: Vec<String> = crate::profiles::NO_DELIVERY_DENIES.iter().filter(|r| !p.tools.deny.iter().any(|d| d == *r)).map(|r| r.to_string()).collect();
            if !missing.is_empty() {
                p.to_mut().tools.deny.extend(missing);
            }
        }
        Some(p)
    }

    /// The rung word the line starts in: the profile's (or the bare
    /// profile's), as the adapter's own static word, never the profile's
    /// text. None when the adapter has no rungs or the word is not one
    fn rung_word(&self) -> Option<&'static str> {
        let surface = adapter(self.profile).envelope().surface;
        let p = self.line_profile()?;
        let rung = surface.rung_of_mode(p.permissions.mode.as_deref())?;
        surface.word(rung)
    }
}

/// Claude Code against an Anthropic-messages endpoint (MCR-408), in its own
/// config home (`CLAUDE_CONFIG_DIR`). The fixed `KEYLESS` word is the
/// credential (`ANTHROPIC_AUTH_TOKEN`), so Claude Code asks for no login.
/// Every model alias names the endpoint's model, so no background request
/// asks it for a Claude model
fn claude_endpoint_env(r: &Resolved, home: &str) -> Vec<(&'static str, String)> {
    let mut env = vec![("CLAUDE_CONFIG_DIR", format!("{home}/{CLAUDE_DIR}")), ("ANTHROPIC_BASE_URL", r.endpoint.base_url.clone()), ("ANTHROPIC_AUTH_TOKEN", KEYLESS.to_owned())];
    for name in ["ANTHROPIC_MODEL", "ANTHROPIC_DEFAULT_OPUS_MODEL", "ANTHROPIC_DEFAULT_SONNET_MODEL", "ANTHROPIC_DEFAULT_HAIKU_MODEL", "CLAUDE_CODE_SUBAGENT_MODEL"] {
        env.push((name, r.model.clone()));
    }
    env.extend([("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".to_owned()), ("CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS", "1".to_owned())]);
    env
}

/// The agents' config folders below an endpoint home (`Launch::home`), as
/// below a home
pub const CLAUDE_DIR: &str = ".claude";
pub const CODEX_DIR: &str = ".codex";

/// What an endpoint session keeps of its login shell's environment
/// (MCR-408 round 4): an allowlist, never a list of what to clear. The
/// terminal, locale and paths, the session's `TMPDIR`, and the harness's
/// own variables; nothing else the login files or the runner set
#[cfg(any(unix, test))]
pub(crate) const KEPT: [&str; 23] = [
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "TERM", "COLORTERM", "TERM_PROGRAM", "TERM_PROGRAM_VERSION",
    "LANG", "LC_ALL", "LC_CTYPE", "LC_COLLATE", "LC_MESSAGES", "LC_MONETARY", "LC_NUMERIC", "LC_TIME", "TZ", "TMPDIR",
    "AGENT_MCR_PROFILE", "AGENT_MCR_SESSION", "AGENT_MCR_HARNESS", "CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION",
];

/// A line for the login shell: steps, each run only after the one before it
/// succeeded (`&&`), then `run`, which replaces the shell. They stay apart
/// until `harness::session_argv` has added the session's `TMPDIR` as the last
/// step: a folder change runs the person's code (a zsh `chpwd` hook), which
/// may set another one (MCR-387)
#[derive(Clone, Debug)]
#[cfg_attr(windows, allow(dead_code))]
pub struct Line {
    steps: Vec<String>,
    run: String,
}

/// A line of no steps: it runs in the folder the shell is in
impl<T: Into<String>> From<T> for Line {
    fn from(run: T) -> Self {
        Self { steps: Vec::new(), run: run.into() }
    }
}

#[cfg_attr(windows, allow(dead_code))]
impl Line {
    /// `step` before everything the line has
    pub(crate) fn after(mut self, step: String) -> Self {
        self.steps.insert(0, step);
        self
    }
    /// Sets a variable as the last step before `run`
    pub(crate) fn set(mut self, name: &str, value: &str) -> Self {
        self.steps.push(format!("export {name}={}", sh(value)));
        self
    }
    /// Nothing to run: a plain shell
    pub(crate) fn is_empty(&self) -> bool {
        self.run.is_empty()
    }
    pub(crate) fn text(&self) -> String {
        self.steps.iter().chain([&self.run]).map(String::as_str).collect::<Vec<_>>().join(" && ")
    }
}

/// A line that runs `words` in the checked folder `cwd`, after the login
/// shell's startup files: for an endpoint session, for a Codex session with
/// automatic review (`launch_line`) and for the check of that review's
/// config. `enter`, then `from_folder`
#[cfg(unix)]
pub(crate) fn in_folder(cwd: &str, words: &str) -> Line {
    Line::from(from_folder(cwd, "") + words).after(enter(cwd))
}

/// The step that goes into `cwd`. `\builtin cd` goes past a `cd` function or
/// alias of the startup files (bash, zsh), `\command cd` where there is no
/// `builtin` (dash; in zsh it runs `/usr/bin/cd`, which changes nothing), and
/// a folder that cannot be entered runs nothing
#[cfg(any(unix, test))]
fn enter(cwd: &str) -> String {
    let q = sh(cwd);
    format!("{{ \\builtin cd -P -- {q} 2>/dev/null || \\command cd -P -- {q}; }}")
}

/// Words that run the program after them from `cwd` only: a `/bin/sh`,
/// started by `env` (empty, or `/usr/bin/env -i ` for one with no variables,
/// so none of the shell's functions), asks `/bin/pwd -P` where it is and
/// starts nothing in any other folder, so not after a `cd` that went
/// elsewhere (review of 603d5fd). A line without `enter` starts only when the
/// shell is in `cwd` already
#[cfg(any(unix, test))]
fn from_folder(cwd: &str, env: &str) -> String {
    format!("exec {env}/bin/sh -c {} {} ", sh(IN_FOLDER), sh(cwd))
}

/// How a Unix line runs its agent: `exec ` for an ordinary launch, its line
/// as it was, and from the checked folder (`from_folder`; `launch_line`
/// enters it) with automatic review, whose config was read there. An
/// endpoint launch runs it under
/// `/usr/bin/env -i`, after the login shell's files, with what `KEPT` names that is set and the
/// adapter's own variables (`set`, its `env` for the launch: the endpoint and
/// the home); a variable `set` names is not kept, and an empty one is left
/// out. So nothing of the person's environment reaches the agent but what
/// is listed here, and the agent reads its config from its own home
#[cfg(any(unix, test))]
pub(crate) fn exec_words(l: &Launch, set: &[(&'static str, String)]) -> Result<String, String> {
    if l.inference.is_none() {
        return Ok(l.entered().map_or_else(|| "exec ".into(), |cwd| from_folder(cwd, "")));
    }
    let cwd = l.entered().ok_or_else(|| "An endpoint launch starts in its checked folder".to_string())?;
    let mut w = vec![from_folder(cwd, "/usr/bin/env -i ") + "/usr/bin/env -i"];
    // `${N+"N=$N"}`: one word when the variable is set, none when not
    w.extend(KEPT.iter().filter(|n| !set.iter().any(|(s, _)| s == *n)).map(|n| format!("${{{n}+\"{n}=${n}\"}}")));
    w.extend(set.iter().filter(|(_, v)| !v.is_empty()).map(|(n, v)| sh(&format!("{n}={v}"))));
    Ok(w.join(" ") + " ")
}

/// What starts the program once its folder is entered (`from_folder`): only
/// when the process is in the checked folder (`$0`). Claude Code too is held
/// to it: it changes no folder of its own on a resume
#[cfg(any(unix, test))]
const IN_FOLDER: &str = "case \"$(/bin/pwd -P)\" in \"$0\") exec \"$@\" ;; esac; echo \"Agent MCR: not started, as the session is not in the folder that was checked\" >&2; exit 1";

/// The provider Codex is given for an endpoint, defined on its command line
/// (`model_providers`; Codex speaks only the Responses API). No `env_key`:
/// Codex sends no key to it. A name of our own, as Codex reserves its
/// built-in ids. One name for every launch, so a stored child agent wakes on
/// it after a restart: a table of that name in the person's config.toml is
/// merged in, and is theirs to keep apart (a known limit, owner 10 Dec 2026)
pub const CODEX_PROVIDER: &str = "agent-mcr";
/// The `-c` words, the same on both systems: TOML literal strings, and no
/// value can hold a quote (`inference::Endpoint::validate`)
fn codex_endpoint_words(l: &Launch) -> Vec<String> {
    let Some(r) = l.inference else { return Vec::new() };
    let mut w = Vec::new();
    let table = format!("model_providers.{CODEX_PROVIDER}={{name='{}',base_url='{}',wire_api='responses'}}", r.endpoint.id, r.endpoint.base_url);
    for kv in [format!("model_provider='{CODEX_PROVIDER}'"), table] {
        w.extend(["-c".to_string(), kv]);
    }
    if let Some(m) = l.endpoint_model() {
        w.extend(["-m".into(), m.to_owned()]);
    }
    // Its folder named: a resume without it may go back to the folder the
    // conversation remembers, whose project layers were never checked
    // (review of 603d5fd)
    if let Some(cwd) = l.cwd {
        w.extend(["--cd".into(), cwd.to_owned()]);
    }
    w
}

/// The only system where the Codex socket profile is passed (MCR-162):
/// verified there against Seatbelt with codex-cli 0.172. Elsewhere a Codex
/// session under a root keeps plain workspace-write.
pub const CODEX_SOCKETS_OS: &str = "macos";

/// The permission profile a Codex session under a root runs in, defined on
/// its command line. A name of our own, so it does not take the operator's;
/// a config file that defines it makes the launch check refuse it.
pub const CODEX_SOCKET_PROFILE: &str = "agent-mcr-sockets";

/// The one folder where a Codex session under a root may bind and connect
/// Unix sockets (MCR-162). The canonical path: Codex refuses `/tmp` for a
/// folder that does not exist yet. The tests put their sockets below it
/// (`ipc::test_socket_dir`), so `cargo test` needs no prompt there. The other
/// sockets in `/tmp` and `$TMPDIR` (a browser's, an agent daemon's, a JVM's)
/// stay closed.
pub const CODEX_SOCKETS: &str = "/private/tmp/agent-mcr-sockets";

/// The build caches a Codex session under a root may write (MCR-205, design
/// 17519), as the profile's filesystem keys: what cargo and sbt write with a
/// warm cache, measured with `codex sandbox --log-denials` on 28 Nov
/// (codex-cli 0.172). The network stays behind the proxy, so a download
/// needs a listed host; these only spare the prompts of a warm cache.
/// Each is code a later build runs outside any sandbox, which the owner
/// weighs in 17519; configuration and executables stay read-only
/// (`CODEX_CACHES_CLOSED`)
pub const CODEX_CACHES: &[&str] = &[
    // cargo: extracted crates, git dependencies, and its locks and tracker
    "~/.cargo/registry",
    "~/.cargo/git",
    "~/.cargo/.package-cache",
    "~/.cargo/.package-cache-mutate",
    "~/.cargo/.global-cache",
    "~/.cargo/.global-cache-journal",
    // sbt: the launcher's lock, the compiler bridge, the compiled global plugins
    "~/.sbt/boot",
    "~/.sbt/1.0/zinc",
    "~/.sbt/1.0/staging",
    // Ivy, as sbt uses it, and Coursier
    "~/.ivy2/cache",
    "~/.ivy2/.sbt.ivy.lock",
    "~/Library/Caches/Coursier",
];

/// Folders next to `CODEX_CACHES` whose writes would change every later
/// build rather than fill a cache: cargo's `bin` (on PATH) and
/// `config.toml`, sbt's global settings, plugins and `repositories`, Ivy's
/// `local` (resolved first) and credentials, and the home folder. The
/// launch check proves each is refused (`codex_sockets`, code
/// `cache-wide`), or the profile is not used. The check is macOS's alone
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const CODEX_CACHES_CLOSED: &[&str] = &["~", "~/.cargo", "~/.cargo/bin", "~/.sbt", "~/.sbt/1.0", "~/.sbt/1.0/plugins", "~/.ivy2", "~/.ivy2/local", "~/Library/Caches"];

/// The one path the socket profile denies to read (MCR-707). Codex runs a
/// command that matches a saved `allow` rule without the sandbox and without
/// asking, unless the profile denies some read: then the rule only spares
/// the question. Any path does that. This one is on every Mac and only root
/// can read it, so nothing needs the read itself; and since anyone may
/// otherwise `stat` it, the launch check can see that the entry is enforced
/// (`codex_sockets`, code `read-open`).
///
/// The price is that an approved escalation stays in a sandbox too, a wider
/// one, with or without a saved rule (codex-cli 0.180,
/// `sandbox_override_for_first_attempt`). `git commit` works there. HTTPS
/// still requires an allowed host even after approval. `ps`, plain
/// `ssh`, a nested sandbox, another program's Unix socket and a server on the
/// local network fail even so, and listening on TCP without `+ ports`. The
/// owner accepted that on 28 Dec 2026. A live switch to Full Access
/// kept the proxy in Codex 0.180.0.
pub const CODEX_DENIED_READ: &str = "/private/etc/master.passwd";

/// What `effectiveMode` says of a Codex session without `CODEX_DENIED_READ`:
/// `--sandbox` can't carry it. The harness doesn't look which rules there
/// are: one can be saved while the session runs, so a file without any, or
/// one that can't be read, would prove nothing (MCR-707)
pub const CODEX_RULES_LEAVE: &str = "saved Codex rules can run commands outside the sandbox";

/// What it says of one with `CODEX_DENIED_READ`: there a command that
/// matches a saved rule can fail without a question, so the operator has to
/// know the way out. "Don't ask again" at a Codex prompt saves such a rule.
/// Removing it brings the question back, not a run without a sandbox: an
/// approved command stays in one too
pub const CODEX_RULES_STAY: &str = "neither a saved Codex rule nor an approval takes a command out of the sandbox: remove the rule and Codex asks again";

impl Launch<'_> {
    fn claude_mode(&self) -> &str {
        let surface = adapter(self.profile).envelope().surface;
        if self.plan_first {
            "plan"
        } else if self.claude_uses_auto() {
            surface.word(Rung::Auto).unwrap_or_default()
        } else {
            self.profile_mode().or(surface.bare_word()).unwrap_or_default()
        }
    }

    /// The agent starts in plan mode: by `plan_first`, or by a profile
    /// whose own mode is plan. What `Tracked.planning` begins as, so a
    /// restart before the first hook that names a mode goes by the start
    /// that was (review of 4e6c87d, 2)
    pub fn starts_in_plan(&self) -> bool {
        adapter(self.profile).expresses().plan_first && self.claude_mode() == "plan"
    }

    /// A root applies to this Claude session: it starts in auto, or with
    /// `plan_first` in plan with the root's allow rules and folder trust
    /// already in place for the mode the operator chooses after the plan.
    /// Declared by `promotes_under_root` (MCR-407); the same as before
    pub fn claude_uses_auto(&self) -> bool {
        self.auto_root.is_some() && self.root_promotes()
    }

    /// Its rung is one a root promotes to auto, whether or not it has a root
    fn root_promotes(&self) -> bool {
        let surface = adapter(self.profile).envelope().surface;
        let rung = self.profile_mode().or(surface.bare_word()).and_then(|m| surface.rung(m));
        rung.is_some_and(|r| surface.promotes_under_root.contains(&r))
    }

    /// A root gives this agent's sandbox Unix sockets (`UnderRoot::Sockets`)
    fn takes_sockets(&self) -> bool {
        adapter(self.profile).envelope().surface.under_root == UnderRoot::Sockets
    }

    /// A Codex session in workspace-write that a root would give Unix
    /// sockets on `os` (MCR-162), before the root is known: the harness reads
    /// auto-mode.json for Codex only then (review 17269 P3). Read-only, the
    /// root Supervisor and other systems keep their line.
    pub fn codex_could_take_sockets(&self, os: &str) -> bool {
        self.takes_sockets() && !self.supervisor && os == CODEX_SOCKETS_OS && self.codex_mode() == "workspace-write"
    }

    /// A Codex session under a root in workspace-write gets Unix sockets
    /// (MCR-162) unless the launch check refused them; read-only keeps its mode
    pub fn codex_sockets(&self) -> bool {
        self.takes_sockets() && !self.supervisor && self.auto_root.is_some() && self.codex_socket_granted && self.sockets_refused.is_none() && self.codex_mode() == "workspace-write"
    }

    /// Before reading the roots or probing Codex, check what the launch can
    /// use. A custom endpoint has no verified reviewer. Codex cannot enforce
    /// the delivery tool denies below a delivering lead.
    pub fn codex_could_auto_review(&self) -> bool {
        self.takes_sockets()
            && self.codex_mode() == "workspace-write"
            && !self.supervisor
            && !self.plan_first
            && self.inference.is_none()
            && !self.below_delivering_lead
            && (self.sockets_refused.is_none() || self.network_off_checked)
    }

    /// The reviewed thread starts or resumes in the checked folder. cmd.exe
    /// can only pass paths accepted by the Windows launch line.
    pub fn codex_review_cwd_supported(&self, os: &str) -> bool {
        self.cwd.is_some_and(|p| !p.is_empty() && !p.contains('\0') && (os != "windows" || !p.chars().any(unsupported_cmd_char)))
    }

    /// The same decision controls the command, its label and what an executor
    /// can inherit from this session.
    pub fn codex_uses_auto_review(&self) -> bool {
        self.auto_root.is_some() && self.codex_review == Some(Ok(())) && self.codex_could_auto_review() && self.codex_review_cwd_supported(host_os())
    }

    /// The checked folder this launch's line enters before it starts the
    /// agent (`launch_line`, `exec_words`): an endpoint session's, and one
    /// with automatic review
    #[cfg(any(unix, test))]
    fn entered(&self) -> Option<&str> {
        self.cwd.filter(|c| !c.is_empty() && (self.inference.is_some() || self.codex_uses_auto_review()))
    }

    /// Pin the reviewer in both directions. The CLI or the person's config
    /// may otherwise select auto-review for a session outside the root or
    /// above the executor's ceiling. Single-quoted TOML works on Windows.
    fn codex_reviewer_word(&self) -> &'static str {
        if self.codex_uses_auto_review() { "approvals_reviewer='auto_review'" } else { "approvals_reviewer='user'" }
    }

    fn codex_mode(&self) -> &str {
        self.profile_mode().unwrap_or("workspace-write")
    }

    /// Whether the socket profile reaches the command line on `os`
    fn codex_sockets_on(&self, os: &str) -> bool {
        self.codex_sockets() && os == CODEX_SOCKETS_OS
    }

    /// What a saved allow rule of the person does in this Codex session: only
    /// the socket profile denies a read (`CODEX_DENIED_READ`)
    fn codex_rules_on(&self, os: &str) -> Option<&'static str> {
        self.takes_sockets().then(|| if self.codex_sockets_on(os) { CODEX_RULES_STAY } else { CODEX_RULES_LEAVE })
    }

    fn profile_mode(&self) -> Option<&str> {
        self.agent.and_then(|p| p.permissions.mode.as_deref())
    }

    /// A root would open automatic review to this Codex session on `os`, as
    /// far as is known without asking Codex
    fn root_could_review(&self, known: &AskFacts) -> bool {
        known.review_open && self.codex_could_auto_review() && self.codex_review_cwd_supported(known.os)
    }

    /// What is known to ask the operator in this session (MCR-703), as codes
    /// of `WILL_ASK` in its order. Only from what the launch decided: this
    /// asks no program and reads no file. Empty promises nothing
    pub fn will_ask(&self, known: &AskFacts) -> Vec<&'static str> {
        // The root Supervisor never has a root
        let may_have_root = !self.supervisor;
        let no_root = self.auto_root.is_none()
            && !known.roots_unread
            && may_have_root
            && (self.root_promotes() || self.codex_could_take_sockets(known.os) || self.root_could_review(known));
        // Codex's approvals come to the operator, and a root for this folder alone would not change that
        let operator_reviews = self.takes_sockets()
            && !self.codex_uses_auto_review()
            && !(self.auto_root.is_none() && may_have_root && self.root_could_review(known));
        // `sandbox_plain`: the check refused the profile. Linux and Windows have no
        // such check and always the plain sandbox, so it is never said there
        let holds = [no_root, known.trust_failed, operator_reviews, self.sockets_refused.is_some()];
        WILL_ASK.into_iter().zip(holds).filter_map(|(code, holds)| holds.then_some(code)).collect()
    }

    pub fn effective_mode(&self, notes: &[String]) -> Option<String> {
        self.effective_mode_on(notes, host_os())
    }

    fn effective_mode_on(&self, notes: &[String], os: &str) -> Option<String> {
        // What the envelope says it starts in: its profile's mode, else its
        // bare line's; under a root what the root makes of it
        let surface = adapter(self.profile).envelope().surface;
        let mode = match surface.under_root {
            _ if !surface.promotes_under_root.is_empty() => self.claude_mode(),
            UnderRoot::Sockets if self.codex_sockets_on(os) && self.codex_ports => "workspace-write + unix sockets + ports",
            UnderRoot::Sockets if self.codex_sockets_on(os) => "workspace-write + unix sockets",
            _ => match (self.profile_mode(), surface.bare_word()) {
                (_, None) => return None,
                (Some(mode), _) => mode,
                (None, Some(bare)) => bare,
            },
        };
        let mut reason = match self.auto_root {
            Some(root) if self.codex_sockets_on(os) && self.codex_ports => format!("root {root}, macOS firewall on at launch"),
            Some(root) if self.codex_sockets_on(os) => format!("root {root}, no ports: {}", self.ports_refused.unwrap_or("not checked")),
            Some(root) if self.claude_uses_auto() => format!("root {root}"),
            Some(root) if self.codex_review.is_some() && self.sockets_refused.is_none() => format!("root {root}"),
            Some(root) if self.codex_sockets() => format!("root {root}, unix sockets are passed on {CODEX_SOCKETS_OS} only"),
            Some(root) if self.takes_sockets() && self.codex_mode() == "workspace-write" && self.sockets_refused.is_some() => {
                let network = if self.network_off_checked { CODEX_OFF_CHECKED } else { CODEX_OFF_UNCHECKED };
                format!("root {root}, {network}, unix sockets refused: {}", self.sockets_refused.unwrap_or(""))
            }
            Some(root) => format!("profile mode kept under root {root}"),
            None if self.profile_mode().is_some() => "profile".into(),
            None => "adapter default".into(),
        };
        // The mode it starts in, not the one it is in later: the operator chooses that at the plan
        if adapter(self.profile).expresses().plan_first && self.plan_first {
            reason = format!("at start, {reason}");
        }
        if self.codex_sockets_on(os) && !self.codex_domains.is_empty() {
            reason.push_str(&format!(", proxy allows {}", self.codex_domains.join(", ")));
        }
        if let Some(rules) = self.codex_rules_on(os) {
            reason.push_str(", ");
            reason.push_str(rules);
        }
        for note in notes {
            reason.push_str(", ");
            reason.push_str(note);
        }
        if self.codex_uses_auto_review() {
            return Some(format!("{mode} · automatic approval review ({reason})"));
        }
        if let Some(Err(why)) = self.codex_review {
            reason.push_str(", ");
            reason.push_str(why);
            return Some(format!("{mode} · operator review requested ({reason}). Codex's managed policy can override this"));
        }
        Some(format!("{mode} ({reason})"))
    }
}

/// Whether a recorded `effective_mode` says that a root put the session in
/// auto mode at its launch (`Launch::claude_uses_auto`). A later change of
/// mode in the agent is not recorded, but for plan
pub fn began_in_auto(effective_mode: &str) -> bool {
    ["auto (root ", "plan (at start, root "].iter().any(|start| effective_mode.starts_with(start))
}

/// What an agent profile may set for a program besides its rung and tool
/// lists, which are its `Surface`'s (MCR-126, MCR-407). Each of these is
/// passed by one fixed flag of the adapter in a later slice; a profile that
/// sets anything the adapter cannot pass is refused, never dropped.
#[derive(Default, Clone, Copy, Debug)]
pub struct Expresses {
    pub model: bool,
    pub fallback_model: bool,
    pub efforts: &'static [&'static str],
    /// It can start in plan mode while its profile names the mode it works
    /// in afterwards, and its hook gives the harness the plan (MCR-318)
    pub plan_first: bool,
}

impl Expresses {
    /// Nothing: a profile may set no field for it
    pub const NONE: Expresses = Expresses { model: false, fallback_model: false, efforts: &[], plan_first: false };
}

/// How the current turn of an agent is stopped.
#[derive(Clone, Copy, Debug)]
pub enum Interrupt {
    /// Typed into the terminal
    Key(&'static str),
    /// Sent to the foreground process
    Signal(&'static str),
}

/// The behaviour of one agent program the harness needs code for. Every fact
/// it decides by is in its `Envelope` and answered by `Facts` (MCR-405)
pub trait Adapter: Sync {
    /// Its contract: what the harness may rely on (`envelope.rs`)
    fn envelope(&self) -> &'static Envelope;
    fn id(&self) -> &'static str { self.envelope().id }
    /// The argument vector of a Windows launch, after `windows_args` made its
    /// checks: no `exec`, no shell line and no free-text task (`task` is the
    /// trimmed task, for an agent that must refuse one)
    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &Launch, task: Option<&str>) -> Result<Vec<String>, String>;
    /// The command run in the login shell, in the folder `launch_line` enters;
    /// `base` is the profile's command (D7)
    #[cfg(any(unix, test))]
    fn command_line(&self, base: &str, l: &Launch) -> Result<String, String>;
    /// Files the launch reads, as paths under the config dir. Written before
    /// every launch, so a restart picks up what a new build wants in them.
    /// `memory`: whether memory is turned on (MCR-246).
    fn files(&self, _exe: &str, _supervisor: bool, _memory: bool) -> Vec<(String, String)> {
        Vec::new()
    }
    /// A role-specific replacement for the shared settings file. Keep the
    /// same directory so the file-tool guard still covers all launch files.
    fn role_settings(&self, _exe: &str, _supervisor: bool, _memory: bool, _reads_only: bool, _inventory: &crate::profiles::Inventory) -> Option<serde_json::Value> {
        None
    }
    /// The two of its files a launch names on its command line, as `files`
    /// names them: the one with the hooks (`Launch::settings`) and the one
    /// with the MCP servers (`Launch::mcp`). Empty for an agent with neither
    fn file_names(&self, _supervisor: bool, _memory: bool) -> (&'static str, &'static str) {
        ("", "")
    }
    /// What the launch adds to the session's environment. For what the
    /// command line cannot carry: on Windows there is no shell line to set
    /// a variable in
    fn env(&self, _l: &Launch) -> Vec<(&'static str, String)> {
        Vec::new()
    }
    /// What it adds when a Supervisor or lead manages the session (or the
    /// session it replaces was managed)
    fn supervised_env(&self) -> Vec<(&'static str, String)> {
        Vec::new()
    }
    /// Files a fresh endpoint home starts with (`Launch::home`), as paths
    /// under it: written when absent, never over what the agent keeps there.
    /// Unix only, as endpoint launches are (MCR-424)
    #[cfg_attr(windows, allow(dead_code))]
    fn home_files(&self) -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }
    /// Folders below an endpoint home the agent needs before it starts, as
    /// its config folder under a home (`.claude`, `.codex`)
    #[cfg_attr(windows, allow(dead_code))]
    fn home_dirs(&self) -> &'static [&'static str] {
        &[]
    }
    /// What the person keeps outside its home that the agent would still
    /// read on an endpoint, which no setting turns off (reviews of af7820e
    /// and c0909b4): an error naming it refuses the endpoint launch. `cwd`
    /// is the session's folder, `own` its endpoint home. Asked with no lock
    /// held
    fn endpoint_refusal(&self, _cwd: &Path, _own: &Path) -> Result<(), String> {
        Ok(())
    }
    /// The input box is on screen (the markers depend on the agent's version).
    /// False when unsure: text typed into a menu would answer it
    fn at_prompt(&self, _screen: &str) -> bool {
        false
    }
    /// Positive proof that the agent's input box is on screen, for a line the
    /// operator's click places there (MCR-97). Stricter than `at_prompt` and
    /// apart from it, so that tasks and notices keep their own rule. False
    /// when unsure: in a menu the characters of a line act as keys
    fn input_box(&self, _screen: &str) -> bool {
        false
    }
    /// Positive proof that the agent's input box is on screen and empty
    /// (MCR-122): a hold for an unsent line that is not there ends. False
    /// when unsure; an agent whose empty box shows suggestions cannot say,
    /// unless it draws them faint and is asked with faint cells marked
    /// (`Signals::faint_placeholder`, MCR-355)
    fn empty_input_box(&self, _screen: &str) -> bool {
        false
    }
    /// The line of the screen the input box's mark is on, counted from the
    /// top, and what the box holds, on a screen with faint cells marked
    /// (`faint_placeholder`, MCR-355): a box the agent drew after the last
    /// input is on the line it was on at that input and differs (reviews
    /// r6, r7). None: no box seen, or an agent that does not say
    fn marked_box_line(&self, _screen: &str) -> Option<(usize, String)> {
        None
    }
    /// The agent's input box is on screen with text in it (MCR-154): an
    /// unsent line, or a suggestion the agent draws there. Only for saying
    /// why a click placed nothing; it never lets anything be typed. False
    /// when unsure
    fn input_box_with_text(&self, _screen: &str) -> bool {
        false
    }
    /// Positive proof from the screen that the input box belongs to a new,
    /// empty conversation in `folder` (as the agent shows it), for an agent
    /// that does not name its conversation, before it has reported one
    /// (MCR-179): the harness types into it only then. Default: no proof
    fn fresh_conversation(&self, _screen: &str, _folder: &str) -> bool {
        false
    }
    /// Whether a launch from this agent profile pushes branches and merges
    /// pull requests without the operator's prompt: its launch pre-approves
    /// the delivery commands (Claude's `--allowedTools` for `push =
    /// "delivery"`). An adapter that keeps its approvals for them (Codex's
    /// `on-request`) asks first. The start menu says so (MCR-251 17755)
    fn delivers_unasked(&self, _p: &crate::profiles::AgentProfile) -> bool {
        false
    }
    /// Whether the terminal title says that the agent waits for the operator's
    /// answer. `None`: its title says nothing about that
    fn title_asks(&self, _title: &str) -> Option<bool> {
        None
    }
    /// Whether the terminal title says that nothing runs, for an agent that
    /// sends no hook for a turn that was interrupted (MCR-695). It says so at
    /// an open prompt as well: `turn_over` must hold too. Default: it never says
    fn title_rests(&self, _title: &str) -> bool {
        false
    }
    /// Positive proof from the screen that the last turn ended: the agent's
    /// own line about that end stands right above its input box. A box alone
    /// proves nothing: it can stand below an open prompt. False when unsure
    fn turn_over(&self, _screen: &str) -> bool {
        false
    }
    /// The question on screen, when the screen ends in one of the agent's own
    /// prompts with numbered answers. Read from the terminal, so a guess: the
    /// wording depends on the agent's version
    fn question(&self, _screen: &str) -> Option<String> {
        None
    }
    /// Whether a text of `question` is this agent's own question at its start
    /// whether to trust the folder, or the hooks, it was started with. For
    /// the prompt ledger only (MCR-702): false where it is not known for sure
    fn trust_question(&self, _question: &str) -> bool {
        false
    }
    /// Whether a notification the agent sent to its terminal says that it
    /// waits for an approval (for agents that report no prompts through hooks)
    fn announces_approval(&self, body: &str) -> bool {
        body.to_lowercase().contains("approv")
    }
    /// Whether the peers note can be passed without displacing the operator's own instructions
    fn takes_note(&self, _home: &Path) -> bool {
        true
    }
    /// A transcript the agent can continue: id, folder and time only
    fn resumable(&self, _path: &Path) -> Option<Resumable> {
        None
    }
    /// The subagents a session started that were active since `since`, from
    /// its files: `transcript` is the path the agent reported, `conversation`
    /// its id. Activity seen in files, not verified liveness.
    fn subagents(&self, _home: &Path, _transcript: Option<&str>, _conversation: Option<&str>, _since: u64) -> Vec<Subagent> {
        Vec::new()
    }
    /// Whether the harness may end a Unit's idle member of this agent by itself
    /// after its last report (MCR-651): only where `subagents` is known to name
    /// every subagent still at work, since nothing else shows one
    fn unit_cleanup(&self) -> bool {
        false
    }
    /// Why the agent would not read one of a profile's deny rules as
    /// written, if it would not: `profiles::check` refuses such a profile,
    /// a lowered one too, so no rule is passed in another shape (MCR-407
    /// P1-6). None for an agent that takes each rule as one word
    fn deny_rule_fault(&self, _rule: &str) -> Option<String> {
        None
    }
    /// The words a profile puts on the command line, through a fixed mapping
    /// of validated fields only (16647 M1): no field passes words through.
    /// They stand where the bare launch has its mode flags. An adapter that
    /// takes nothing from a profile refuses any field that is set, never
    /// dropping one
    fn profile_words(&self, p: &crate::profiles::AgentProfile) -> Result<Vec<String>, String> {
        let i = &p.inference;
        // A model of an endpoint goes with the endpoint (`Launch::inference`)
        let model = i.model.is_some() && i.endpoint.is_none();
        if model || i.fallback_model.is_some() || i.effort.is_some() || p.permissions.mode.is_some() || !p.tools.deny.is_empty() || p.tools.only.is_some() {
            return Err(format!("{} takes no model, effort, mode or tool list from a profile", self.id()));
        }
        Ok(Vec::new())
    }
}

/// The last question on a screen that is followed by numbered answers: the
/// question and what stands between it and the first answer (the command, the
/// reason), on one line. Nothing when no answers follow, as then the agent
/// only quoted the words.
fn asked(screen: &str, is_question: impl Fn(&str) -> bool) -> Option<String> {
    let lines: Vec<&str> = screen.lines().map(|l| l.trim_matches(|c: char| c.is_whitespace() || "\u{2502}\u{2503}|".contains(c))).collect();
    let at = lines.iter().rposition(|l| is_question(l))?;
    let answers = lines[at..].iter().take(40).position(|l| l.trim_start_matches(['\u{203a}', '\u{276f}', '>', ' ']).starts_with("1."))?;
    let text = lines[at..at + answers].iter().filter(|l| !l.is_empty()).copied().collect::<Vec<_>>().join(" ");
    Some(text.chars().filter(|c| !c.is_control()).take(300).collect())
}

/// The event name Codex's own hooks report under (`--harness-hook`); which
/// hook it was is in the payload's `hook_event_name`.
pub const CODEX_HOOK: &str = "codex-hook";

/// The event name OpenCode's plugin reports under (`--harness-hook`): a
/// conversation it started, `{"session_id": "ses_…"}`, and nothing more
pub const OPENCODE_HOOK: &str = "opencode-session";

/// The Codex hooks the harness asks for (Unix launches only, like `own_hooks`).
#[cfg_attr(windows, allow(dead_code))]
pub const CODEX_HOOKS: [&str; 4] = ["SessionStart", "UserPromptSubmit", "PermissionRequest", "PostToolUse"];

/// Claude Code's question at its start whether to trust the folder, in its newer words
const CLAUDE_TRUST: &str = "Is this a project you created or one you trust?";

/// Said with Codex's folder question when its second answer is "Back to Agent
/// Command Center" (codex-cli 0.172, MCR-179).
pub const COMMAND_CENTER_NOTE: &str = "Codex asks to trust this folder: 1 starts this session's task. 2 opens Codex's Agent command center, where Enter opens another task here instead.";

/// Claude Code: hooks from its first moment, its conversation named at
/// launch, the one agent that asks before `terminal_write` (MCR-76).
/// Profiles: `--model`, `--fallback-model`, `--effort`, `--permission-mode`,
/// `--tools` and `--disallowedTools` (Claude Code 2.1.330). Profile authors
/// cannot supply `--allowedTools`: it skips the operator's prompt. The
/// launcher supplies allow rules for the harness tools on every launch
/// (MCR-414), delivery leads (MCR-143) and the servers the operator names for
/// auto-mode roots (MCR-25).
pub static CLAUDE_ENVELOPE: Envelope = Envelope {
    inventory: true,
    id: "claude",
    label: "Claude Code",
    command: "claude --permission-mode acceptEdits",
    kind: Kind::Agent,
    screen: Screen::Own,
    install: Install { docs: Some(crate::agent_install::CLAUDE_DOCS), version: true },
    channel: Channel::Stable,
    signals: Signals { state: State::HooksFromStart, prompt: Prompt::Hooks, conversation: Conversation::AtLaunch, empty_box: true, faint_placeholder: false, child_dialogs_outlive_turn: false, hook_adds_context: true, nested: None, title_prefix: None },
    intake: Intake { mcp: Mcp::File, note: Note::SystemPrompt },
    surface: Surface {
        expresses: Expresses { model: true, fallback_model: true, efforts: &["low", "medium", "high", "xhigh", "max"], plan_first: true },
        // Never `bypassPermissions` or `dontAsk`
        rungs: &[("plan", Rung::ReadOnly), ("manual", Rung::Ask), ("acceptEdits", Rung::Edit), ("auto", Rung::Auto)],
        bare: Some(Rung::Edit),
        tools: Tools { deny: true, only: true },
        mcp_preapprove: true,
        guard: Guard::DenyRules,
        sandbox: false,
        private_tmp: false,
        // The root promotes acceptEdits and manual; plan keeps its mode (MCR-160)
        mode_optional: false,
        promotes_under_root: &[Rung::Ask, Rung::Edit],
        under_root: UnderRoot::Nothing,
        supervision: envelope::Supervision::AskBeforeTerminalWrite,
    },
    inference: &[Api::AnthropicMessages],
    history: History { store: Store::Jsonl { root: ".claude/projects", depth: 1, records: Records::Claude }, resume: true, fork: true },
    stop: Envelope::stop_with(Interrupt::Key("\x1b")),
};

/// Codex: its `notify` ends each turn from the first turn's end on, and only
/// the screen tells before that; its own hooks make a session C3 once the
/// person trusted them (MCR-74). Profiles: `-m`, `-c model_reasoning_effort`
/// and `-s` with `-a on-request` (codex-cli 0.170; `xhigh` is in 0.173). No
/// fallback model and no tool lists: Codex has no flag for them. Its
/// workspace-write sandbox writes `TMPDIR` (MCR-243, `session_tmp`)
pub static CODEX_ENVELOPE: Envelope = Envelope {
    inventory: false,
    id: "codex",
    label: "Codex",
    command: "codex --sandbox workspace-write --ask-for-approval on-request",
    kind: Kind::Agent,
    screen: Screen::Own,
    install: Install { docs: Some(crate::agent_install::CODEX_DOCS), version: true },
    channel: Channel::Stable,
    signals: Signals { state: State::AfterFirstTurn, prompt: Prompt::Screen, conversation: Conversation::Reported, empty_box: true, faint_placeholder: true, child_dialogs_outlive_turn: false, hook_adds_context: false, nested: None, title_prefix: None },
    intake: Intake { mcp: Mcp::Flags, note: Note::Developer },
    surface: Surface {
        expresses: Expresses { model: true, fallback_model: false, efforts: &["low", "medium", "high", "xhigh"], plan_first: false },
        // Its sandboxes, always with `on-request` approvals: no Ask rung of
        // its own, and never `danger-full-access` or approvals `never`
        rungs: &[("read-only", Rung::ReadOnly), ("workspace-write", Rung::Edit)],
        bare: Some(Rung::Edit),
        tools: Tools::NONE,
        // Unchanged: Codex is given no approval for MCP tools
        mcp_preapprove: false,
        guard: Guard::Sandbox,
        sandbox: true,
        private_tmp: true,
        mode_optional: false,
        promotes_under_root: &[],
        under_root: UnderRoot::Sockets,
        supervision: envelope::Supervision::WithoutTerminalWrite,
    },
    inference: &[Api::OpenaiResponses],
    history: History { store: Store::Jsonl { root: ".codex/sessions", depth: 3, records: Records::Codex }, resume: true, fork: true },
    stop: Envelope::stop_with(Interrupt::Signal("INT")),
};

/// Qwen Code (MCR-285): hooks from its first moment through the
/// environment, so a copy its own commands start is marked (`QWEN_CODE`). A
/// background agent's approval waits in its own view, resolved by its owner
/// and call id, while the operator submits in the main view (0.29.2; review
/// 18040). Escape stops a turn only while the input box is empty; Ctrl+C
/// stops a running turn, and at an idle prompt would empty the operator's
/// line. Transcripts: `~/.qwen/projects/<folder>/chats/<id>.jsonl`.
/// Profiles: `--model`, `--fallback-model`, `--approval-mode` (0.29.2) and
/// deny rules through `--exclude-tools` (0.29.4, MCR-407); `auto`, where its
/// classifier approves commands, is its Auto rung, refused until D18a, and
/// `yolo` is never a rung. No only list: its tool names are its own
pub static QWEN_ENVELOPE: Envelope = Envelope {
    inventory: false,
    id: "qwen",
    label: "Qwen Code",
    command: "qwen --approval-mode auto-edit",
    kind: Kind::Agent,
    screen: Screen::Own,
    install: Install { docs: Some(crate::agent_install::QWEN_DOCS), version: true },
    channel: Channel::Beta,
    signals: Signals { state: State::HooksFromStart, prompt: Prompt::Hooks, conversation: Conversation::AtLaunch, empty_box: false, faint_placeholder: false, child_dialogs_outlive_turn: true, hook_adds_context: false, nested: Some(QWEN_NESTED), title_prefix: Some("Qwen - ") },
    intake: Intake { mcp: Mcp::File, note: Note::SystemPrompt },
    surface: Surface {
        expresses: Expresses { model: true, fallback_model: true, efforts: &[], plan_first: false },
        // `auto`, where its classifier approves commands, is its Auto rung;
        // `yolo` is never one
        rungs: &[("plan", Rung::ReadOnly), ("default", Rung::Ask), (QWEN_MODE, Rung::Edit), ("auto", Rung::Auto)],
        bare: Some(Rung::Edit),
        // Deny rules in Claude Code's syntax (`--exclude-tools`, 0.29.4); its
        // only list names tools of its own, which no profile carries
        tools: Tools { deny: true, only: false },
        mcp_preapprove: true,
        guard: Guard::DenyRules,
        sandbox: false,
        private_tmp: false,
        mode_optional: false,
        promotes_under_root: &[],
        under_root: UnderRoot::Nothing,
        supervision: envelope::Supervision::None,
    },
    // No endpoint until Qwen Code can skip the person's home and upward
    // `.env` and settings files (owner, 10 Dec 2026; MCR-428)
    inference: &[],
    history: History { store: Store::Jsonl { root: ".qwen/projects", depth: 2, records: Records::Qwen }, resume: true, fork: true },
    stop: envelope::Stop { idle: Interrupt::Key("\x1b"), working: Interrupt::Key("\x03") },
};

/// A plain terminal: whatever the person runs in it
pub static SHELL_ENVELOPE: Envelope = Envelope {
    inventory: false,
    id: "shell",
    label: "Terminal",
    command: "",
    kind: Kind::Terminal,
    screen: Screen::Shell,
    install: Install { docs: None, version: false },
    channel: Channel::Stable,
    signals: Signals { state: State::None, prompt: Prompt::None, conversation: Conversation::None, empty_box: false, faint_placeholder: false, child_dialogs_outlive_turn: false, hook_adds_context: false, nested: None, title_prefix: None },
    intake: Intake { mcp: Mcp::None, note: Note::Prompt },
    surface: envelope::NO_SURFACE,
    inference: &[],
    history: History { store: Store::None, resume: false, fork: false },
    stop: Envelope::stop_with(Interrupt::Signal("INT")),
};

pub struct Claude;

/// Claude Code's own servers, which `--strict-mcp-config` may still load, and the tool that publishes a file: denied to
/// a `reads_only` launch besides its profile's list, which has a limit. Never `mcp__*`: that takes `mcp__mcr` too
const OWN_SERVERS: [&str; 9] = [
    "Artifact",
    "mcp__claude-artifacts",
    "mcp__claude-in-chrome",
    "mcp__claude-code-remote",
    "mcp__computer-use",
    "mcp__ide",
    // Reserved names in Claude Code's docs; in a rule a space becomes `_`
    "mcp__workspace",
    "mcp__Claude_Preview",
    "mcp__Claude_Browser",
];
pub struct Codex;
pub struct Qwen;
pub struct Shell;

/// Claude Code's empty input box at the bottom of the screen, as recorded on
/// 2026-11-19 from three idle sessions: a rule, the prompt mark alone on its
/// line, a rule, then the mode line. The upper rule may carry the session's
/// name before its last dash; that name is text a session chooses, so it
/// neither makes nor breaks the match. A menu draws no such box, and where
/// it marks its choice with the same mark ("❯ 1. Yes") the last line that
/// starts with the mark is not the mark alone. Output above that only draws
/// a box does not count: the box must be the last thing but two lines. Nor
/// does a box below a request (`claude_request_above`): an Enter there could answer it.
fn claude_input_box(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let Some(last) = lines.iter().rposition(|l| !l.is_empty()) else { return false };
    let lines = &lines[..=last];
    let Some(at) = lines.iter().rposition(|l| l.trim_start().starts_with('\u{276f}')) else { return false };
    let rule = |l: &str| l.chars().count() >= 20 && l.chars().all(|c| c == '\u{2500}');
    let named_rule = |l: &str| l.starts_with("\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}") && l.ends_with('\u{2500}') && l.chars().count() >= 20;
    lines[at] == "\u{276f}" && at >= 1 && named_rule(lines[at - 1]) && lines.get(at + 1).is_some_and(|l| rule(l)) && lines.len() - (at + 2) <= 2
        && !claude_request_above(&lines[..at - 1])
}

/// Whether a request stands, or may stand, above Claude Code's input box
/// (MCR-690). `above` are the rows over the box's upper rule. Claude 2.1.357
/// and later hold a request there while the box has text; for up to a second
/// after the box was emptied both are on screen, then the request takes the
/// keys. A row is told by its columns, as recorded from 2.1.358. A request,
/// like a panel, starts with a rule in the first column, and all it says is
/// indented, a command's own text too. Claude's transcript starts each entry
/// with a mark in the first column, and an answer's own rows have two spaces
/// or more. So the nearest rule or mark above the box decides: a list or a
/// quoted request in an answer stands below its mark. Its hints come first
/// (`claude_hint`): one may stand on a marked row. With no rule, mark or hint
/// on the screen, only its choices or its keys show a request. Other rows are
/// taken for a long answer, so a request drawn in a way not known here is missed.
fn claude_request_above(above: &[&str]) -> bool {
    let above = &above[..above.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |last| last + 1)];
    for l in above.iter().rev() {
        let question = l.starts_with(' ') && !l.starts_with("  ") && l.ends_with('?');
        if claude_hint(l) || question || claude_named_rule(l) {
            return true;
        }
        if claude_entry(l) {
            return false;
        }
    }
    // Neither is on screen: a request or a panel longer than the screen, or a
    // long answer. The answer's own list has two spaces before its numbers
    let choice = |l: &&str| {
        let text = l.trim_start();
        match text.strip_prefix('\u{276f}') {
            Some(marked) => text.len() < l.len() && claude_choice(marked.trim_start()),
            None => l.len() - text.len() == 3 && claude_choice(text),
        }
    };
    let keys = above.last().is_some_and(|l| l.contains("esc to cancel") || l.contains("esc to close"));
    keys || above.iter().rev().take_while(|l| !l.trim().is_empty()).any(choice)
}

/// Whether Claude Code says on this row that a request is open. Its
/// fullscreen mode has texts of its own (recorded from 2.1.357): one alone on
/// a row above the box, before the request is drawn or in its place, and, with
/// the view scrolled up, a label over the last row of the transcript, whatever
/// that row says. The label has a space on each side, and names a key or a
/// click where it has room. The words for a question alone on a row are not
/// recorded: they stand in the program beside those for a permission. An
/// answer whose own row is such a text holds work back until a later entry or
/// the turn's end line stands below it; within a sentence or quotes it does not.
fn claude_hint(l: &str) -> bool {
    let whole = ["  You can answer in a moment", "  Waiting for permission\u{2026}", "  Waiting for your answer\u{2026}"].contains(&l);
    let label = l.match_indices(" Waiting for your answer").any(|(at, words)| {
        let rest = &l[at + words.len()..];
        let rest = rest.strip_prefix(" (").and_then(|key| key.split_once(')')).map_or(rest, |(_, rest)| rest);
        rest.strip_prefix(" \u{2193}").is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    });
    whole || label || l.starts_with("  Send or clear your message to answer")
}

/// Whether a row starts an entry of Claude Code's transcript, or is its
/// spinner or a turn's end line. A prompt that starts like a choice ("\u{276f}
/// 1. Yes") is not taken for one: another layout may mark a choice like that.
fn claude_entry(l: &str) -> bool {
    let mut chars = l.chars();
    let (mark, space) = (chars.next(), chars.next().is_some_and(char::is_whitespace));
    match mark {
        Some('\u{276f}') => space && !claude_choice(chars.as_str().trim_start()),
        Some(mark) => space && "\u{23fa}\u{25cf}\u{273b}\u{273d}\u{2736}\u{2733}\u{2722}\u{b7}\u{2237}".contains(mark),
        None => false,
    }
}

/// `claude_request_above` for a whole screen; no box, no answer
pub(crate) fn claude_box_under_request(screen: &str) -> bool {
    claude_frame_at(screen).is_some_and(|(lines, at, _)| claude_request_above(&lines[..at - 1]))
}

/// The frame of `claude_input_box` with anything in it: the rows between its
/// rules, the first without the prompt mark, and the lines below it. None
/// where another choice mark stands below: that is what an Enter would go to.
fn claude_frame(screen: &str) -> Option<(Vec<&str>, Vec<&str>)> {
    let (lines, at, low) = claude_frame_at(screen)?;
    let mut body = lines[at..low].to_vec();
    body[0] = &body[0]['\u{276f}'.len_utf8()..];
    Some((body, lines[low + 1..].to_vec()))
}

/// The screen's lines, and which of them are the prompt line and the lower rule of `claude_frame`
fn claude_frame_at(screen: &str) -> Option<(Vec<&str>, usize, usize)> {
    let mut lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    lines.truncate(lines.iter().rposition(|l| !l.is_empty())? + 1);
    let rule = |l: &str| l.chars().count() >= 20 && l.chars().all(|c| c == '\u{2500}');
    let low = lines.iter().rposition(|l| rule(l))?;
    let at = lines[..low].iter().rposition(|l| l.starts_with('\u{276f}'))?;
    if at == 0 || !claude_named_rule(lines[at - 1]) || lines[low + 1..].iter().any(|l| l.trim_start().starts_with('\u{276f}')) {
        return None;
    }
    Some((lines, at, low))
}

/// The words Claude Code itself drew into its empty input box (MCR-539): a
/// suggestion or a placeholder. `plain` and `styled` are the same rows of one
/// screen, `styled` with each faint cell as `FAINT_CELL` and each inverse one
/// as `CURSOR_CELL`. By the drawing code of 2.1.337: all of it is faint, but
/// for a first character under the cursor, and the rules and the mark are
/// not. So normal text (typed, or a suggestion that was accepted), a faint
/// completion after it, faint words with the cursor behind them (dictation)
/// and a screen that is faint as a whole are none.
fn claude_faint_text(plain: &str, styled: &str) -> Option<String> {
    let (lines, at, low) = claude_frame_at(plain)?;
    let styled: Vec<&str> = styled.lines().map(str::trim_end).collect();
    if low - at > 8 || lines.len() - (low + 1) > 2 || !claude_named_rule(styled.get(at - 1)?) || styled.get(low)? != &lines[low] {
        return None;
    }
    let body = styled[at].strip_prefix('\u{276f}')?.chars().chain(styled[at + 1..low].iter().flat_map(|l| l.chars()));
    let mut cells = body.filter(|c| !c.is_whitespace()).peekable();
    cells.next_if_eq(&crate::harness::CURSOR_CELL);
    cells.peek()?;
    cells.all(|c| c == crate::harness::FAINT_CELL).then(|| claude_frame(plain).map(|(body, _)| body.join("\n").trim().to_string()))?
}

/// The row of the prompt mark on a whole screen, and the words in the box, as drawn in any style
pub(crate) fn claude_box_words(plain: &str) -> Option<(usize, String)> {
    let at = claude_frame_at(plain)?.1;
    claude_frame(plain).map(|(body, _)| (at, body.join("\n").trim().to_string()))
}

/// Whether the box holds only what `claude_faint_text` proves, and takes a
/// new message of this conversation: not a choice of a menu, not a
/// subagent's view, nor a message about to come back into the box. Not below
/// a request either (`claude_request_above`).
pub(crate) fn claude_suggests(plain: &str, styled: &str) -> bool {
    !claude_box_under_request(plain) && claude_faint_text(plain, styled).is_some_and(|text| !claude_choice(&text) && !text.starts_with("Message @") && !text.starts_with("Taking your message back"))
}

/// Whether `claude_paste_visible`'s words are not the paste but a suggestion of the same words.
pub(crate) fn claude_only_faint(plain: &str, styled: &str) -> bool {
    claude_faint_text(plain, styled).is_some()
}

/// Text that starts like a menu's choice: "1. Yes"
fn claude_choice(text: &str) -> bool {
    text.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn claude_named_rule(l: &str) -> bool {
    l.starts_with("\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}") && l.ends_with('\u{2500}') && l.chars().count() >= 20
}

/// Whether only what belongs to the box stands below it: at most two lines,
/// or the list Claude Code opens for a slash command, where the command in
/// the box comes first, so that Enter runs that one (MCR-539). Any other
/// longer text there may be a question.
fn claude_below(text: &str, below: &[&str]) -> bool {
    let first = below.iter().find(|l| !l.trim().is_empty()).and_then(|l| l.split_whitespace().next());
    below.len() <= 2 || (text.starts_with('/') && first == Some(text))
}

/// Claude Code's input box with text in it (MCR-154): the prompt line has
/// text after the mark, which may wrap onto a few more lines before the lower
/// rule. A menu's choice ("❯ 1. Yes") is not taken for text, as nothing
/// here says who wrote it; `claude_paste_visible` knows the words. It gates
/// the Supervisor's raw input (MCR-539) and words a refused click.
fn claude_input_box_with_text(screen: &str) -> bool {
    let Some((body, below)) = claude_frame(screen) else { return false };
    let text = body[0].trim();
    !text.is_empty() && !claude_choice(text) && body.len() <= 8 && !body[1..].iter().any(|l| claude_named_rule(l)) && claude_below(text, &below)
}

/// Whether Claude Code's turn ended (MCR-695): `claude_end_line` right above
/// its input box, whatever is in the box: after an Esc before any answer the
/// prompt is back there. The box itself proves nothing. With text in it an
/// approval is drawn above it, and a panel such as /status hides an approval
/// and leaves the box empty; both stand between the box and any such line, but
/// for the label of an open request, which can stand on it (`claude_hint`). A
/// text that starts like a menu's choice counts for no box, as in
/// `claude_input_box_with_text`. The footer's "esc to interrupt" says that a
/// turn runs, but it goes as soon as the box has text: its absence proves nothing.
fn claude_turn_over(screen: &str) -> bool {
    let (Some((body, below)), Some((lines, at, _))) = (claude_frame(screen), claude_frame_at(screen)) else { return false };
    let body = body.join("\n");
    let text = body.trim();
    claude_end_line(&lines[..at - 1])
        && !claude_request_above(&lines[..at - 1])
        && !claude_choice(text)
        && !text.lines().any(claude_named_rule)
        && claude_below(text, &below)
        && !below.iter().any(|l| l.contains("esc to interrupt"))
}

/// Whether `above` ends in what Claude Code 2.1.358 writes last for a turn
/// that is over, as recorded: an interrupt, a turn's own end ("... for 7s
/// \u{b7} done 11:02 AM", also after 0 s), an API error or declined questions
/// (either may take more rows), or the start banner, below which nothing has
/// run yet. A turn that runs has its prompt or its output there. Anything
/// else is no proof: another version's words, a slash command's output, a
/// menu, an answer with no end line below it (`showTurnDuration` false)
fn claude_end_line(above: &[&str]) -> bool {
    let Some(last) = above.iter().rposition(|l| !l.trim().is_empty()) else { return false };
    let first = above[..last].iter().rposition(|l| l.trim().is_empty()).map_or(0, |blank| blank + 1);
    let (head, more, last) = (above[first], &above[first + 1..=last], above[last]);
    let interrupted = last.strip_prefix('\u{2237}').or_else(|| last.trim_start().strip_prefix('\u{23bf}')).is_some_and(|l| l.trim() == "Interrupted \u{b7} What should Claude do instead?");
    let done = last.starts_with("\u{273b} ") && last.split_once(" for ").is_some_and(|(_, time)| time.contains(" \u{b7} done "));
    let banner = last.trim_start().starts_with("\u{259d}\u{259d}   \u{259d}\u{259d} ");
    let block = head.starts_with("\u{2237} API Error: ") || head.starts_with("\u{23fa} Declined to answer Claude's questions:");
    interrupted || done || banner || (block && more.iter().all(|l| l.starts_with("  ")))
}

/// After a paste into an empty box, whether Claude Code shows it there: the
/// very words sent, however the terminal wrapped them, or the label of a
/// collapsed paste. The words are compared first and prove the box by
/// themselves: a task may start with "1. " or fill many rows (MCR-539). Not
/// below a request that appeared since the paste (MCR-690).
pub(crate) fn claude_paste_visible(screen: &str, sent: &str) -> bool {
    let Some((body, below)) = claude_frame(screen) else { return false };
    let body = body.join("\n");
    let body = body.trim();
    if body.is_empty() || !claude_below(body, &below) || claude_box_under_request(screen) {
        return false;
    }
    let words = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '\x1b').collect::<String>();
    if words(body) == words(sent) {
        return true;
    }
    let Some(label) = body.strip_prefix("[Pasted text #").and_then(|s| s.strip_suffix(']')) else { return false };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    match label.split_once(" +") {
        None => digits(label),
        Some((id, count)) => digits(id) && count.strip_suffix(" lines").or_else(|| count.strip_suffix(" line")).is_some_and(digits),
    }
}

/// The main checkout of a linked worktree, from its `.git` file: the
/// folder holding the common git folder its `gitdir` names (through
/// `commondir`, as git reads it). None for a `.git` file of another kind (a
/// submodule's). Fails closed: a file that cannot be read or does not
/// name a folder that is there refuses, with why
#[cfg_attr(windows, allow(dead_code))]
fn main_checkout(file: &Path) -> Result<Option<std::path::PathBuf>, String> {
    let refused = |why: String| format!("Codex would read the main checkout of the worktree whose {} cannot be followed ({why}), so this endpoint launch is refused", file.display());
    let meta = std::fs::metadata(file).map_err(|e| refused(e.to_string()))?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return Err(refused("not a small file".into()));
    }
    let text = std::fs::read_to_string(file).map_err(|e| refused(e.to_string()))?;
    let named = text.lines().find_map(|l| l.strip_prefix("gitdir:")).map(str::trim).filter(|g| !g.is_empty()).ok_or_else(|| refused("no gitdir".into()))?;
    let base = file.parent().unwrap_or(Path::new("/"));
    let gitdir = dunce::canonicalize(base.join(named)).map_err(|e| refused(e.to_string()))?;
    let common = match std::fs::read_to_string(gitdir.join("commondir")) {
        Ok(c) => dunce::canonicalize(gitdir.join(c.trim())).map_err(|e| refused(e.to_string()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => gitdir,
        Err(e) => return Err(refused(e.to_string())),
    };
    Ok(match common.file_name().and_then(|n| n.to_str()) {
        Some(".git") => common.parent().map(Path::to_path_buf),
        _ => None,
    })
}

/// A `.codex` in a main checkout's counterpart of a worktree's folder:
/// there, or with any answer but "not there" (a folder of that path that
/// is not there, or a file in its place), reported
#[cfg_attr(windows, allow(dead_code))]
fn counterpart_codex(path: &Path) -> Result<(), Above> {
    match std::fs::symlink_metadata(path) {
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => Ok(()),
        Ok(_) => Err(Above::Found(path.to_path_buf())),
        Err(e) => Err(Above::Unlisted(path.to_path_buf(), e.to_string())),
    }
}

/// What `held_above` found
#[derive(Debug, PartialEq)]
pub(crate) enum Above {
    /// A file or folder the agent would read
    Found(std::path::PathBuf),
    /// A folder above that could not be listed, or a name asked there that
    /// gave no clear answer, with why
    Unlisted(std::path::PathBuf, String),
}

impl Above {
    /// The refusal of an endpoint launch, naming what was found
    pub(crate) fn refusal(&self, agent: &str, what: &str) -> String {
        match self {
            Above::Found(path) => format!("{agent} would read {} on this endpoint: it reads {what} from every folder above the session's. Move or rename it, or start this session without an endpoint", path.display()),
            Above::Unlisted(at, why) => format!("{agent} reads {what} from every folder above the session's, and {} could not be read ({why}), so this endpoint launch is refused", at.display()),
        }
    }
}

/// Whether any folder above `cwd`, up to `/` or to `upto`, holds one of
/// `names`, as the agent opens it: each name asked as written, so a file
/// system that ignores case finds `OPENCODE.JSON` as the agent does, and
/// one that does not leaves it (review of c0909b4). No project root is
/// looked for here: a stale `.git` or another kind of repository would move
/// it. `own`, the endpoint home, is skipped, both sides compared in
/// canonical form (review of f01330c). Fails closed: a folder that cannot
/// be listed to its end, a name asked with any answer but "not there", or
/// a folder that cannot be resolved, is reported
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn held_above(cwd: &Path, names: &[&str], own: &Path, upto: Option<&Path>) -> Result<(), Above> {
    let cwd = dunce::canonicalize(cwd).map_err(|e| Above::Unlisted(cwd.to_path_buf(), e.to_string()))?;
    // An endpoint home that cannot be resolved is skipped nowhere
    let own = dunce::canonicalize(own).ok();
    for dir in cwd.ancestors().skip(1) {
        if own.as_deref() != Some(dir) {
            let listed = std::fs::read_dir(dir).and_then(|entries| entries.into_iter().try_for_each(|e| e.map(drop)));
            if let Err(e) = listed {
                return Err(Above::Unlisted(dir.to_path_buf(), e.to_string()));
            }
            for name in names {
                let path = dir.join(name);
                match std::fs::symlink_metadata(&path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Ok(_) => return Err(Above::Found(path)),
                    Err(e) => return Err(Above::Unlisted(path, e.to_string())),
                }
            }
        }
        if upto == Some(dir) {
            break;
        }
    }
    Ok(())
}

/// The highest folder, from `cwd` up, that holds a `.git` of any kind (a
/// folder, a file, a link, or a name that gives no clear answer): Codex's
/// project root is never above it. None when there is none
#[cfg_attr(windows, allow(dead_code))]
fn outermost_git(cwd: &Path) -> Option<&Path> {
    cwd.ancestors().filter(|d| !matches!(std::fs::symlink_metadata(d.join(".git")), Err(e) if e.kind() == std::io::ErrorKind::NotFound)).last()
}

impl Adapter for Claude {
    fn envelope(&self) -> &'static Envelope {
        &CLAUDE_ENVELOPE
    }
    /// The arguments of a Windows launch (`windows_args`)
    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &Launch, _task: Option<&str>) -> Result<Vec<String>, String> {
        let mut args: Vec<String> = Vec::new();
        args.push("claude".into());
        args.extend(self.launch_words(l, true)?);
        if !l.mcp.is_empty() {
            args.extend(["--mcp-config".into(), l.mcp.to_owned()]);
        }
        args.extend(["--settings".into(), l.settings.to_owned()]);
        if !l.plugin.is_empty() {
            args.extend(["--plugin-dir".into(), l.plugin.to_owned()]);
        }
        if l.note {
            args.extend(["--append-system-prompt".into(), l.told()]);
        }
        args.extend(conversation_words(l));
        Ok(args)
    }
    fn input_box(&self, screen: &str) -> bool {
        claude_input_box(screen)
    }
    /// The prompt mark alone between the rules is an empty box
    fn empty_input_box(&self, screen: &str) -> bool {
        claude_input_box(screen)
    }
    fn input_box_with_text(&self, screen: &str) -> bool {
        claude_input_box_with_text(screen)
    }
    /// Recorded from 2.1.358 (MCR-695): `\u{2733}` at rest, and `\u{25d0}` or
    /// `\u{25d1}` while a turn, a compaction or a background subagent runs, by
    /// a timer that needs no output (with reduced motion the first alone). It
    /// rests after the Stop hooks have ended, and also while a permission
    /// prompt or a question is open, on screen or behind a panel, about 6 s
    /// before the hook that tells of one
    fn title_rests(&self, title: &str) -> bool {
        title.starts_with("\u{2733} ")
    }
    fn turn_over(&self, screen: &str) -> bool {
        claude_turn_over(screen)
    }
    #[cfg(any(unix, test))]
    fn command_line(&self, base: &str, l: &Launch) -> Result<String, String> {
        let exec = exec_words(l, &self.endpoint_env(l)?)?;
        // Every line from a profile, a bare one from the bare profile
        // (MCR-407): its guard and the harness rules (MCR-414) with it
        let mut cmd = format!("{exec}{} {}", base.split(' ').next().unwrap_or(base), self.launch_words(l, false)?.iter().map(|w| sh(w)).collect::<Vec<_>>().join(" "));
        // Its own home holds the user settings; the folder's local settings
        // file is the person's, so it is not read (project settings, policy
        // and `--settings` still are)
        if l.inference.is_some() {
            cmd += &format!(" --setting-sources {}", sh("user,project"));
        }
        if !l.mcp.is_empty() {
            cmd += &format!(" --mcp-config {}", sh(l.mcp));
        }
        cmd += &format!(" --settings {}", sh(l.settings));
        if !l.plugin.is_empty() {
            cmd += &format!(" --plugin-dir {}", sh(l.plugin));
        }
        if l.note {
            cmd += &format!(" --append-system-prompt {}", sh(&l.told()));
        }
        // Fixed flags and ids checked as UUIDs (`command_line`, `conversation_words`): unquoted, as before
        for word in conversation_words(l) {
            cmd += &format!(" {word}");
        }
        if let Some(t) = l.task {
            cmd += &format!(" -- {}", sh(t));
        }
        Ok(cmd)
    }
    fn files(&self, exe: &str, supervisor: bool, memory: bool) -> Vec<(String, String)> {
        let pretty = |v: serde_json::Value| serde_json::to_string_pretty(&v).unwrap_or_default();
        let (hooks, mcp) = claude_file_names(supervisor, memory);
        let mut files = vec![(hooks.to_string(), pretty(claude_settings(exe, supervisor, memory))), (mcp.to_string(), pretty(claude_mcp(exe, supervisor, memory)))];
        files.extend(claude_plugin().into_iter().map(|(name, content)| (format!("claude-plugin/{name}"), content)));
        files
    }
    fn role_settings(&self, exe: &str, supervisor: bool, memory: bool, reads_only: bool, inventory: &crate::profiles::Inventory) -> Option<serde_json::Value> {
        if !reads_only && inventory.skills_off.is_empty() && inventory.plugins_off.is_empty() {
            return None;
        }
        let mut settings = claude_settings(exe, supervisor, memory);
        // Beside the variable of `env`, which a settings file's own `env` could set again
        if reads_only {
            settings["enableArtifact"] = false.into();
        }
        for skill in &inventory.skills_off {
            settings["skillOverrides"][skill] = "off".into();
        }
        for plugin in &inventory.plugins_off {
            settings["enabledPlugins"][plugin] = false.into();
        }
        Some(settings)
    }
    fn delivers_unasked(&self, p: &crate::profiles::AgentProfile) -> bool {
        p.delivers()
    }
    fn question(&self, screen: &str) -> Option<String> {
        asked(screen, |l| l.starts_with("Do you want to") || l.starts_with("Do you trust") || l.contains(CLAUDE_TRUST)).or_else(|| {
            // The folder question at start, whose answers are not numbered in every version
            (screen.contains(CLAUDE_TRUST) && screen.contains("Yes, I trust this folder")).then(|| CLAUDE_TRUST.to_string())
        })
    }
    fn trust_question(&self, question: &str) -> bool {
        question.starts_with("Do you trust") || question.contains(CLAUDE_TRUST)
    }
    fn file_names(&self, supervisor: bool, memory: bool) -> (&'static str, &'static str) {
        claude_file_names(supervisor, memory)
    }
    /// An endpoint's variables (`claude_endpoint_env`); the only ones
    fn env(&self, l: &Launch) -> Vec<(&'static str, String)> {
        let mut env = self.endpoint_env(l).unwrap_or_default();
        if l.reads_only {
            env.push(("CLAUDE_CODE_DISABLE_ARTIFACT", "1".into()));
        }
        env
    }
    /// A fresh home asks no first-run questions: written once, never over
    /// what Claude Code keeps there. Folder trust is not written: Claude Code
    /// asks the operator for each folder
    fn home_files(&self) -> Vec<(&'static str, &'static str)> {
        vec![(".claude/.claude.json", "{\"hasCompletedOnboarding\": true}\n")]
    }
    fn home_dirs(&self) -> &'static [&'static str] {
        &[CLAUDE_DIR]
    }
    /// Claude Code 2.1.341 reads `.mcp.json` in every folder above the
    /// session's and starts its servers (two placed above a git root and
    /// above a folder without git were both started in `-p`), and offers the
    /// agents of `.claude/agents` above a folder without git (its first
    /// request, caught on a local port, 10 Dec 2026). Either can carry
    /// headers, `env` or a personal agent, so one in any folder above the
    /// session's, up to `/`, refuses the endpoint launch (review of
    /// c0909b4). Its `.claude/settings(.local).json` it reads in the
    /// session's folder only (its debug log); `CLAUDE.md` above carries
    /// instructions, a documented limit
    fn endpoint_refusal(&self, cwd: &Path, own: &Path) -> Result<(), String> {
        held_above(cwd, &[".mcp.json", ".claude/agents"], own, None).map_err(|at| at.refusal("Claude Code", "MCP servers and agents"))
    }
    /// MCR-147: Claude's suggested next prompt can be submitted as a separate
    /// turn before the supervisor has assigned its next task
    fn supervised_env(&self) -> Vec<(&'static str, String)> {
        vec![("CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION", "false".into())]
    }
    fn resumable(&self, path: &Path) -> Option<Resumable> {
        let id = path.file_stem()?.to_str()?.to_string();
        if !is_uuid(&id) {
            return None;
        }
        let cwd = head_value(path, "cwd", 1024 * 1024)?;
        let summary = transcript_summary(path, Records::Claude);
        Some(Resumable {
            agent: self.id(),
            id,
            cwd,
            modified: modified_ms(path),
            title: summary.title,
            role: summary.role,
            tags: summary.tags,
        })
    }
    fn subagents(&self, home: &Path, transcript: Option<&str>, _conversation: Option<&str>, since: u64) -> Vec<Subagent> {
        transcript.map(|t| crate::harness::subagents(home, t, since)).unwrap_or_default()
    }
    fn unit_cleanup(&self) -> bool {
        true
    }
    fn profile_words(&self, p: &crate::profiles::AgentProfile) -> Result<Vec<String>, String> {
        Ok(self.profile_launch_words(p, p.permissions.mode.as_deref().unwrap_or("acceptEdits"), false, &[]))
    }
}

/// What keeps a session's file tools out of the app's config folder
/// (MCR-400): roles.yaml, auto-mode.json and the rest are the operator's.
/// Claude Code's own rules for absolute paths (`//`), which Qwen Code 0.29.4
/// reads the same way (`--exclude-tools`, probed in MCR-407). Every launch
/// of an agent that takes deny rules carries it, a bare one too (MCR-407).
/// A shell command that writes there is not caught: it asks the operator,
/// as any command does in the rungs a profile may have. Unix only: on
/// Windows its path rules are not verified (a documented limit). A folder
/// a rule cannot carry refuses the launch (MCR-407 P1-3): the guard is
/// never dropped in silence
pub fn config_guard(config_dir: &Path) -> Result<Vec<String>, String> {
    Ok(guarded_dir(config_dir, CLAUDE_RULE_REFUSED, "Claude Code", false)?.map(|dir| deny_rule(&dir)).into_iter().collect())
}

/// The guard's one rule, in Claude Code's syntax for absolute paths. An
/// `Edit` rule with a path covers every file tool that writes, `Write` and
/// `NotebookEdit` too. Claude Code never matches a `Write` rule with a path
/// and warns of one at each start (MCR-494); Qwen Code 0.29.4 matches one,
/// but its `Edit` covers the same tools (`EDIT_TOOLS`, `rule-parser.ts`)
fn deny_rule(dir: &str) -> String {
    format!("Edit(/{dir}/**)")
}

/// What Claude Code's rule syntax would read as more than a path: the
/// rule's own parentheses, quotes, the escape and the glob characters. The
/// line is shell-quoted, so `%`, spaces and the rest stand as they are
pub const CLAUDE_RULE_REFUSED: &[char] = &['"', '\'', '\\', '*', '?', '[', ']', '{', '}', '(', ')'];
/// Qwen Code 0.29.4 hands the path of a rule to picomatch
/// (`matchesPathPattern`, `rule-parser.ts`), which reads as pattern syntax
/// the glob characters, brackets, braces, parentheses, the escape and `|`
/// (put into its expression as it stands: an alternation); its flag splits
/// a value at a comma (`--exclude-tools`, `config.ts`). Each is refused, as
/// are the rule's own quotes (MCR-407 P1-5, review round 2). `!`, `+` and
/// `@` are syntax only where `qwen_syntax_at` finds them; elsewhere the
/// bundled parser reads them as themselves (review round 3, P2-4)
pub const QWEN_RULE_REFUSED: &[char] = &['"', '\'', '\\', '*', '?', '[', ']', '{', '}', '(', ')', ',', '|'];

/// Where `!`, `+` or `@` starts pattern syntax in picomatch as Qwen Code
/// 0.29.4 bundles it (`parse` in its chunk `H4XSM27B`): any of them before
/// `(` (an extglob), `!` at the pattern's start (a negation), and `+` after
/// `]`, `)` or `}` (a quantifier). Anywhere else it reads `!` and `@` as
/// text and `+` as `\+`, so `/home/team@work/.config` is named as it is.
/// The parentheses, brackets and braces are refused in any case; this
/// holds the positions apart from them (review round 3, P2-4)
pub fn qwen_syntax_at(path: &str) -> Option<usize> {
    let chars: Vec<char> = path.chars().collect();
    chars.iter().enumerate().find_map(|(i, c)| {
        let next = chars.get(i + 1).copied();
        let before = i.checked_sub(1).map(|b| chars[b]);
        let starts = match c {
            '!' => i == 0 || next == Some('('),
            '@' => next == Some('('),
            '+' => next == Some('(') || matches!(before, Some(']' | ')' | '}')),
            _ => false,
        };
        starts.then_some(i)
    })
}

/// The config folder as Qwen Code's guard names it (`guarded_dir`), and
/// refused where `!`, `+` or `@` would start pattern syntax there
fn qwen_guard_dir(config_dir: &Path) -> Result<Option<String>, String> {
    let dir = guarded_dir(config_dir, QWEN_RULE_REFUSED, "Qwen Code", false)?;
    match dir.as_deref().and_then(|d| qwen_syntax_at(d).map(|i| (d, i))) {
        Some((d, i)) => Err(format!(
            "Agent MCR's config folder {d:?} cannot be written as a deny rule for Qwen Code, as its {:?} would start pattern syntax there: the session is not started without that protection. Move the config folder to a path without it",
            d.chars().nth(i).unwrap_or(' ')
        )),
        None => Ok(dir),
    }
}
/// OpenCode 2.4.5's matcher (`util/wildcard.ts`) escapes every regular
/// expression character but its two wildcards, `*` and `?`, which it has no
/// escape for; a `\\` it reads as `/` in the pattern and the path alike, so
/// the deny still names the folder. Only the two wildcards are refused
/// (MCR-407 P2-8, review round 2); `{env:…}` and `{file:…}` are refused for
/// the whole config apart (`opencode::checked`)
pub const OPENCODE_GLOB_REFUSED: &[char] = &['*', '?'];

/// A launch file's path as its line names it (`Launch::settings`). Where
/// the line carries the config folder's guard (`Guard::DenyRules`,
/// `Guard::PermissionBestEffort`; Unix, as the guard), only losslessly: a path that is
/// not UTF-8 would reach the rule under another name, U+FFFD for its bytes,
/// and the guard would miss the folder, so the launch is refused before any
/// rule is built (MCR-407 P2-7, review round 2). Elsewhere as it displays
pub fn launch_path(path: &Path, a: &dyn Adapter) -> Result<String, String> {
    let guard = a.envelope().surface.guard;
    let guarded = host_os() != "windows" && matches!(guard, Guard::DenyRules | Guard::PermissionBestEffort);
    let label = a.envelope().label;
    match path.to_str() {
        Some(text) => Ok(text.to_string()),
        // OpenCode's rule is best-effort, and the error says so (review round 3, P3-7)
        None if guarded && guard == Guard::PermissionBestEffort => Err(format!(
            "Agent MCR's config folder {:?} is not valid UTF-8, so the best-effort deny rule meant to keep {label} out of it (MCR-442) cannot name it: the session is not started without that rule. Move the config folder to a path of UTF-8 characters",
            path.display().to_string()
        )),
        None if guarded => Err(format!(
            "Agent MCR's config folder {:?} is not valid UTF-8, so the deny rule that keeps {label} out of it cannot name it: the session is not started without that protection. Move the config folder to a path of UTF-8 characters",
            path.display().to_string()
        )),
        None => Ok(path.display().to_string()),
    }
}

/// Why Qwen Code 0.29.4 would not read a deny rule as written, if it would
/// not: `--exclude-tools` splits its value at each comma and trims each
/// part (`config.ts`), so a rule with a comma, or with space at either
/// end, would reach it as other rules (MCR-407 P1-6, review round 2). A
/// role or an executor's inherited rules that hold one are refused, never
/// split
pub fn qwen_rule_fault(rule: &str) -> Option<String> {
    if rule.contains(',') {
        return Some(format!("tools.deny: Qwen Code splits {rule:?} at its comma, so it cannot take that rule as written"));
    }
    if rule.trim() != rule || rule.is_empty() || rule.chars().any(char::is_control) {
        return Some(format!("tools.deny: Qwen Code trims or cannot take {rule:?} as written"));
    }
    None
}

/// The config folder as a guard names it in an agent's syntax: absolute,
/// without a trailing `/`. `Ok(None)` on Windows (no guard there, as
/// before) and for a launch with no config folder (no settings file);
/// `Err` when the folder holds what the agent's syntax would read as more
/// than a path (`refused`, or a control character), which refuses the
/// launch: a deny is never dropped in silence (MCR-407 P1-3). `best_effort`:
/// the agent's rule is best-effort (OpenCode, MCR-442), as its errors say
/// (review round 3, P3-7)
pub fn guarded_dir(config_dir: &Path, refused: &[char], agent: &str, best_effort: bool) -> Result<Option<String>, String> {
    if host_os() == "windows" || config_dir.as_os_str().is_empty() {
        return Ok(None);
    }
    // Losslessly, or not at all (MCR-407 P2-7): `launch_path` refuses such a
    // path before the launch is built; this holds for any other caller
    let (rule, without) = if best_effort { ("the best-effort deny rule (MCR-442)", "that rule") } else { ("a deny rule", "that protection") };
    let dir = config_dir.to_str().ok_or_else(|| format!("Agent MCR's config folder {:?} is not valid UTF-8, so it cannot be written as {rule} for {agent}: the session is not started without {without}", config_dir.display().to_string()))?;
    let held: Vec<char> = dir.chars().filter(|c| refused.contains(c) || c.is_control()).collect();
    if !dir.starts_with('/') || !held.is_empty() {
        return Err(format!(
            "Agent MCR's config folder {dir:?} cannot be written as {rule} for {agent}{}: the session is not started without {without}. Move the config folder to a path without {}",
            if held.is_empty() { String::new() } else { format!(", as it holds {:?}", held.iter().collect::<String>()) },
            if held.is_empty() { "a relative part".to_string() } else { "those characters".to_string() }
        ));
    }
    Ok(Some(dir.trim_end_matches('/').to_string()))
}

impl Claude {
    /// The endpoint's variables and the home (`claude_endpoint_env`), none without one
    fn endpoint_env(&self, l: &Launch) -> Result<Vec<(&'static str, String)>, String> {
        match l.inference {
            Some(r) => Ok(claude_endpoint_env(r, l.endpoint_home()?)),
            None => Ok(Vec::new()),
        }
    }
    /// The mode first, in place of the bare `--permission-mode acceptEdits`.
    /// The tool lists are variadic flags: each rule is a word of its own, and
    /// the harness's own flags (`--settings` always) follow them, so nothing
    /// after a list is taken as a rule. A rule never starts with `-`.
    /// `cmd_exe`: the words go through `cmd_line`, which refuses `"`.
    /// `guard`: deny rules every launch with a profile gets besides its own
    /// (`config_guard`)
    fn profile_launch_words(&self, p: &crate::profiles::AgentProfile, mode: &str, cmd_exe: bool, guard: &[String]) -> Vec<String> {
        let mut w = vec!["--permission-mode".into(), mode.into()];
        if p.context.inventory.harness_mcp_only {
            w.push("--strict-mcp-config".into());
        }
        if p.context.inventory.disable_skills {
            w.push("--disable-slash-commands".into());
        }
        let i = &p.inference;
        for (flag, value) in [("--model", &i.model), ("--fallback-model", &i.fallback_model), ("--effort", &i.effort)] {
            if let Some(v) = value {
                w.extend([flag.to_string(), v.clone()]);
            }
        }
        if let Some(only) = &p.tools.only {
            w.push("--tools".into());
            if only.is_empty() {
                w.push(String::new());
            }
            w.extend(only.iter().cloned());
        }
        let delivers = p.delivers();
        if delivers || !p.tools.deny.is_empty() || !guard.is_empty() {
            w.push("--disallowedTools".into());
            w.extend(p.tools.deny.iter().cloned());
            w.extend(guard.iter().filter(|r| !p.tools.deny.contains(r)).cloned());
            // The other spellings of a push and a merge, for a profile denied both (MCR-799)
            w.extend(crate::profiles::more_delivery_denies(p));
            if delivers {
                // Protect the pre-approved commands even with an older pinned profile.
                for rule in [
                    "Bash(gh pr merge --admin*)",
                    "Bash(gh pr merge * --admin*)",
                    "Bash(gh pr merge -F*)",
                    "Bash(gh pr merge * -F*)",
                    "Bash(gh pr merge --body-file*)",
                    "Bash(gh pr merge * --body-file*)",
                    "Bash(git push --receive-pack*)",
                    "Bash(git push * --receive-pack*)",
                    "Bash(git push --exec*)",
                    "Bash(git push * --exec*)",
                    // Git accepts unique long-option prefixes. Keep --end-of-options usable.
                    "Bash(git push --rece*)",
                    "Bash(git push * --rece*)",
                    "Bash(git push --ex*)",
                    "Bash(git push * --ex*)",
                    "Bash(git push --e=*)",
                    "Bash(git push * --e=*)",
                    "Bash(git push --e *)",
                    "Bash(git push * --e *)",
                    // An explicit ext destination names a command when the transport is enabled.
                    // End in two wildcards so Claude keeps both literal colons
                    // instead of treating the last colon and star as `:*`.
                    "Bash(git push ext::**)",
                    "Bash(git push * ext::**)",
                    "Bash(git push --repo=ext::**)",
                    "Bash(git push * --repo=ext::**)",
                    "Bash(git push --rep=ext::**)",
                    "Bash(git push * --rep=ext::**)",
                ]
                .map(String::from)
                .into_iter()
                // A version tag is the owner's, like a release (MCR-254)
                .chain(crate::profiles::lead_push_denies(cmd_exe))
                {
                    if !p.tools.deny.contains(&rule) {
                        w.push(rule);
                    }
                }
            }
        }
        if delivers {
            // The merge wildcard follows the end of option parsing. It can
            // supply a PR selector but cannot supply a flag to gh.
            w.extend(["--allowedTools", "Bash(git push origin *)", "Bash(gh pr merge --merge -- *)"].map(String::from));
        }
        w
    }

    fn launch_words(&self, l: &Launch, cmd_exe: bool) -> Result<Vec<String>, String> {
        let mode = l.claude_mode();
        // Always a profile: the launch's own, or the bare one (`line_profile`)
        let mut words = match l.line_profile() {
            Some(p) => {
                let mut guard = config_guard(Path::new(l.settings).parent().unwrap_or(Path::new("")))?;
                if l.reads_only {
                    guard.extend(OWN_SERVERS.map(String::from));
                }
                self.profile_launch_words(&p, mode, cmd_exe, &guard)
            }
            None => vec!["--permission-mode".into(), mode.into()],
        };
        if l.reads_only {
            words.insert(0, "--no-chrome".into());
        }
        if !l.agent.is_some_and(crate::profiles::AgentProfile::delivers) {
            words.push("--allowedTools".into());
        }
        words.extend(Self::harness_rules(l));
        // A server absent from the strict config must not get an auto grant.
        if l.claude_uses_auto() && !l.agent.is_some_and(|p| p.context.inventory.harness_mcp_only) {
            words.extend(l.allowed_servers.iter().map(|server| format!("mcp__{server}")));
        }
        Ok(words)
    }

    /// The allow rules every launch carries on its command line, whatever its
    /// profile, mode or root (MCR-414): the harness tools, and the memory
    /// server only while it is passed (MCR-246). `claude_settings` allows
    /// them too, but in `auto` and `plan` Claude Code (2.1.341) does not apply
    /// rules read from files to them and asked before each one. The
    /// Supervisor's server is never named here: `terminal_write` asks at each
    /// call (D5, MCR-76)
    fn harness_rules(l: &Launch) -> Vec<String> {
        let mut rules = vec![format!("mcp__{AGENT_SERVER}")];
        if l.memory {
            rules.push(format!("mcp__{}", crate::memory::SERVER));
        }
        rules
    }
}

impl Adapter for Codex {
    fn envelope(&self) -> &'static Envelope {
        &CODEX_ENVELOPE
    }
    /// Against an endpoint, its own home (`CODEX_HOME`): no `config.toml`,
    /// `.env` or login of the person's
    fn env(&self, l: &Launch) -> Vec<(&'static str, String)> {
        match l.inference {
            Some(_) => l.endpoint_home().map(|h| vec![("CODEX_HOME", format!("{h}/{CODEX_DIR}"))]).unwrap_or_default(),
            None => Vec::new(),
        }
    }
    /// The arguments of a Windows launch (`windows_args`)
    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &Launch, _task: Option<&str>) -> Result<Vec<String>, String> {
        let mut args: Vec<String> = Vec::new();
        args.push("codex".into());
        if l.resume.is_some() {
            args.push(if l.fork { "fork" } else { "resume" }.into());
        }
        // The Windows sandbox is not Seatbelt and its managed network is
        // not verified: under a root it keeps plain workspace-write (MCR-162)
        args.extend(self.sandbox_words(l, "windows")?);
        args.extend(codex_endpoint_words(l));
        let exe_lit = toml_literal(l.exe)?;
        args.extend(["-c".into(), format!("notify=[{exe_lit},'--harness-hook','codex-notify']")]);
        args.extend(["-c".into(), "tui.notifications=true".into()]);
        args.extend(["-c".into(), format!("mcp_servers.{AGENT_SERVER}.command={exe_lit}")]);
        args.extend(["-c".into(), format!("mcp_servers.{AGENT_SERVER}.args=['--harness-mcp']")]);
        // The memory server while memory is on, as on the other systems: a program and one flag, no credential
        if l.memory {
            let memory = crate::memory::SERVER;
            args.extend(["-c".into(), format!("mcp_servers.{memory}.command={exe_lit}")]);
            args.extend(["-c".into(), format!("mcp_servers.{memory}.args=['--memory-mcp']")]);
            args.extend(CODEX_NO_MEMORIES.iter().flat_map(|word| ["-c".to_owned(), (*word).to_owned()]));
        }
        args.extend(["-c".into(), l.codex_reviewer_word().into()]);
        if l.codex_uses_auto_review() {
            args.extend(["--cd".into(), l.cwd.unwrap().into()]);
        }
        if l.supervisor {
            args.extend(["-c".into(), format!("mcp_servers.supervisor.command={exe_lit}")]);
            args.extend(["-c".into(), "mcp_servers.supervisor.args=['--supervise']".into()]);
        }
        if l.note {
            args.extend(["-c".into(), format!("developer_instructions={}", toml_literal(&codex_told(l))?)]);
        }
        if let Some(id) = l.resume {
            args.push(id.to_owned());
        }
        Ok(args)
    }
    #[cfg(any(unix, test))]
    fn command_line(&self, base: &str, l: &Launch) -> Result<String, String> {
        let (head, flags) = base.split_once(' ').unwrap_or((base, ""));
        // From the profile; a bare line keeps its command's own words, which
        // are its bare profile's (`CODEX_BARE`, the same argv, MCR-407)
        let worded;
        let flags = if l.agent.is_some() || l.codex_sockets_on(host_os()) || l.sockets_refused.is_some() {
            worded = self.sandbox_words(l, host_os())?.iter().map(|w| sh(w)).collect::<Vec<_>>().join(" ");
            worded.as_str()
        } else {
            flags
        };
        let notify = format!("notify={}", json!([l.exe, "--harness-hook", "codex-notify"]));
        // The harness tools and, while memory is on (MCR-246), the memory server, for this
        // launch only (values are TOML; a JSON string is one)
        let memory = crate::memory::SERVER;
        let mut tools = format!("-c {} -c {}", sh(&format!("mcp_servers.{AGENT_SERVER}.command={}", json!(l.exe))), sh(&format!("mcp_servers.{AGENT_SERVER}.args=[\"--harness-mcp\"]")));
        if l.memory {
            tools += &format!(" -c {} -c {}", sh(&format!("mcp_servers.{memory}.command={}", json!(l.exe))), sh(&format!("mcp_servers.{memory}.args=[\"--memory-mcp\"]")));
            for word in CODEX_NO_MEMORIES {
                tools += &format!(" -c {word}");
            }
        }
        if l.inference.is_some() {
            l.endpoint_home()?;
        }
        let mut cmd = format!("{}{head}", exec_words(l, &self.env(l))?);
        if l.resume.is_some() {
            cmd += if l.fork { " fork" } else { " resume" };
        }
        cmd += &format!(" {flags} -c {} -c tui.notifications=true {tools} -c {}", sh(&notify), sh(l.codex_reviewer_word()));
        if l.codex_uses_auto_review() {
            cmd += &format!(" --cd {}", sh(l.cwd.unwrap()));
        }
        for word in codex_endpoint_words(l) {
            cmd += &format!(" {}", sh(&word));
        }
        // Codex's own hooks (MCR-74). Codex runs them only after the person
        // trusted them in Codex; until then it asks at start, so they are
        // passed only when the person turned them on. No Stop hook: the turn
        // end stays with `notify`, which needs no trust, and must not be
        // reported twice. The trust bypass flag is never passed
        if l.own_hooks {
            let command = json!(format!("{} --harness-hook {CODEX_HOOK}", sh(l.exe)));
            for event in CODEX_HOOKS {
                cmd += &format!(" -c {}", sh(&format!("hooks.{event}=[{{hooks=[{{type=\"command\",command={command},timeout=5}}]}}]")));
            }
        }
        if l.supervisor {
            cmd += &format!(" -c {} -c {}", sh(&format!("mcp_servers.supervisor.command={}", json!(l.exe))), sh("mcp_servers.supervisor.args=[\"--supervise\"]"));
        }
        if l.note {
            cmd += &format!(" -c {}", sh(&format!("developer_instructions={}", json!(codex_told(l)))));
        }
        if let Some(id) = l.resume {
            cmd += &format!(" {id}");
        }
        if let Some(t) = l.task {
            cmd += &format!(" -- {}", sh(t));
        }
        Ok(cmd)
    }
    fn at_prompt(&self, screen: &str) -> bool {
        screen.contains("for shortcuts") && screen.lines().any(|l| l.starts_with('\u{203a}'))
    }
    /// As for a task. Codex shows a suggestion in an empty box: on the plain
    /// screen the line after the mark proves nothing about emptiness
    fn input_box(&self, screen: &str) -> bool {
        self.at_prompt(screen)
    }
    /// Asked of the screen with faint cells marked (`faint_placeholder`,
    /// MCR-355): in the box's frame, the mark and its faint placeholder and
    /// nothing else. Positive proof: Codex draws the placeholder only in an
    /// empty box, and a line of the operator's is never faint (review r2)
    fn empty_input_box(&self, screen: &str) -> bool {
        codex_box_text(screen).is_some_and(|t| t.contains(crate::harness::FAINT_CELL) && t.chars().all(|c| c == crate::harness::FAINT_CELL || c == ' '))
    }
    fn marked_box_line(&self, screen: &str) -> Option<(usize, String)> {
        codex_box_at(screen).map(|(at, text)| (at, text.to_string()))
    }
    /// A new conversation, as codex-cli 0.172 draws it (recorded 2026-11-26):
    /// its banner, nothing said yet, and the line under the input box naming
    /// the model and the folder and no conversation title. A task opened from
    /// the Agent command center shows its history (`›` lines of the person,
    /// `•` items of the agent) and its own folder and title on that line
    fn fresh_conversation(&self, screen: &str, folder: &str) -> bool {
        let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
        if !self.at_prompt(screen) || !lines.iter().any(|l| l.trim_start().starts_with(">_ OpenAI Codex")) {
            return false;
        }
        let marks: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.starts_with('\u{203a}')).map(|(i, _)| i).collect();
        let said = lines.iter().any(|l| l.trim_start().starts_with('\u{2022}') || l.trim_start().starts_with('\u{2514}'));
        let [box_line] = marks[..] else { return false };
        let Some(status) = lines[box_line + 1..].iter().find(|l| !l.trim().is_empty()) else { return false };
        let parts: Vec<&str> = status.trim().split(" \u{b7} ").collect();
        !said && parts.len() == 2 && parts[1] == folder
    }
    /// Codex sets "[ ! ] Action Required" as the title while it waits for an answer
    /// (after a glyph that blinks, before the folder). Nothing else: a
    /// conversation may be titled with these words and more
    fn title_asks(&self, title: &str) -> Option<bool> {
        Some(title.trim_start_matches(|c: char| !c.is_alphanumeric()).split(" | ").next().unwrap_or("").trim() == "Action Required")
    }
    /// The wording of codex-cli 0.170; a turn's last message is announced the
    /// same way and may hold any word
    fn announces_approval(&self, body: &str) -> bool {
        body.starts_with("Approval requested")
    }
    fn question(&self, screen: &str) -> Option<String> {
        let question = self.question_asked(screen)?;
        // codex-cli 0.172's second answer at the folder question opens its
        // Agent command center, where Enter opens any task on the machine in
        // this terminal: the session's own task then never starts (MCR-179)
        // The note comes first: a notification shows only the start of the text
        Some(match question.starts_with("Trust this folder?") && screen.contains("Back to Agent Command Center") {
            true => format!("{COMMAND_CENTER_NOTE} {question}"),
            false => question,
        })
    }
    fn trust_question(&self, question: &str) -> bool {
        let question = question.strip_prefix(COMMAND_CENTER_NOTE).unwrap_or(question).trim_start();
        ["Do you trust", "Trust this folder?", "Hooks need review"].iter().any(|words| question.starts_with(words))
    }
    /// `CODEX_HOME` must be there when Codex starts
    fn home_dirs(&self) -> &'static [&'static str] {
        &[CODEX_DIR]
    }
    /// codex-cli 0.174 reads `.codex/config.toml` (MCP servers, headers,
    /// providers) of a trusted project in every folder from its project root
    /// down to the session's, skipping only the active `CODEX_HOME`; on an
    /// endpoint the trust is answered into the endpoint home. Shown with
    /// `codex mcp list` on fake trees (10 Dec 2026): in a git repository from
    /// its root; without git the session's folder only; with a stale
    /// `~/.git` file from the home, the person's `~/.codex` included (an
    /// empty `.git` folder was no root). Its root is the nearest folder with
    /// a `.git` it accepts, so it is never above the highest folder holding
    /// any `.git`: a `.codex` in any folder from there to the session's
    /// refuses the endpoint launch, by name (review of f01330c). With no
    /// `.git` above, nothing above is read. The whole `.codex` folder, as
    /// its hooks and agents live there too
    fn endpoint_refusal(&self, cwd: &Path, own: &Path) -> Result<(), String> {
        let Ok(cwd) = dunce::canonicalize(cwd) else {
            return Err(format!("{} could not be resolved, so this endpoint launch is refused", cwd.display()));
        };
        let refusal = |at: Above| at.refusal("Codex", "project config (`.codex`)");
        // The session's own layers: from the highest `.git` above down
        if let Some(top) = outermost_git(&cwd) {
            if top != cwd {
                held_above(&cwd, &[".codex"], own, Some(top)).map_err(refusal)?;
            }
            // A linked worktree (a `.git` file) brings in its main checkout:
            // Codex looks for hooks there (config/src/loader, review of
            // 603d5fd), so its `.codex` and those above it to its own
            // highest `.git` are asked too, at a worktree's root as well.
            // Each layer from the worktree's root down to the session's
            // folder is mapped to the same folder below the main checkout
            // (loader/mod.rs:1184, :1878): those are asked too (review of
            // 35b7e39)
            for dir in cwd.ancestors() {
                if std::fs::symlink_metadata(dir.join(".git")).is_ok_and(|m| !m.is_dir()) {
                    if let Some(main) = main_checkout(&dir.join(".git"))? {
                        let upto = outermost_git(&main);
                        held_above(&main.join(".git"), &[".codex"], own, upto).map_err(refusal)?;
                        let below = cwd.strip_prefix(dir).unwrap_or(Path::new(""));
                        for part in below.ancestors().filter(|p| !p.as_os_str().is_empty()) {
                            counterpart_codex(&main.join(part).join(".codex")).map_err(refusal)?;
                        }
                    }
                }
                if dir == top {
                    break;
                }
            }
        }
        Ok(())
    }
    /// Codex takes one `developer_instructions` value: the operator's own, if set, stays
    fn takes_note(&self, home: &Path) -> bool {
        !std::fs::read_to_string(home.join(".codex/config.toml")).is_ok_and(|c| c.lines().any(|l| l.trim_start().starts_with("developer_instructions")))
    }
    fn resumable(&self, path: &Path) -> Option<Resumable> {
        let stem = path.file_stem()?.to_str()?;
        let id = stem.get(stem.len().checked_sub(36)?..)?.to_string();
        if !is_uuid(&id) || !stem.starts_with("rollout-") {
            return None;
        }
        // Sessions started by other agents (subagents) aren't the user's to resume
        if head_value(path, "thread_source", 8192).is_some_and(|s| s != "user") {
            return None;
        }
        let cwd = head_value(path, "cwd", 8192)?;
        let summary = transcript_summary(path, Records::Codex);
        Some(Resumable {
            agent: self.id(),
            id,
            cwd,
            modified: modified_ms(path),
            title: summary.title,
            role: summary.role,
            tags: summary.tags,
        })
    }
    fn subagents(&self, home: &Path, _transcript: Option<&str>, conversation: Option<&str>, since: u64) -> Vec<Subagent> {
        conversation.map(|c| crate::harness::codex_subagents(home, c, since)).unwrap_or_default()
    }
    /// The sandbox with `on-request` in place of the bare pair, then `-m` and
    /// the effort as a TOML literal (`model_reasoning_effort` is a config key
    /// of codex-cli 0.170, and the operator's own config.toml sets it): one
    /// word without `"` or `%`, so it is the same on Windows
    ///
    /// Delivery keeps `on-request` (MCR-143). The launcher chooses the
    /// reviewer for a request. The harness hook only reports a prompt.
    fn profile_words(&self, p: &crate::profiles::AgentProfile) -> Result<Vec<String>, String> {
        if p.inference.fallback_model.is_some() || !p.tools.deny.is_empty() || p.tools.only.is_some() {
            return Err("codex takes no fallback model and no tool lists".into());
        }
        let mode = p.permissions.mode.clone().unwrap_or_else(|| "workspace-write".into());
        let mut w: Vec<String> = vec!["--sandbox".into(), mode, "--ask-for-approval".into(), "on-request".into()];
        if let Some(m) = &p.inference.model {
            w.extend(["-m".into(), m.clone()]);
        }
        if let Some(e) = &p.inference.effort {
            w.extend(["-c".into(), format!("model_reasoning_effort='{e}'")]);
        }
        Ok(w)
    }
}

/// What `effectiveMode` says of the fallback's network: checked under Codex
/// in the same deadline, or left to Codex's managed policy, as for any
/// plain line (review 17287 P1)
pub const CODEX_OFF_CHECKED: &str = "network off (checked)";
pub const CODEX_OFF_UNCHECKED: &str = "network not checked: Codex's managed policy applies";

/// What a refused check adds after `--sandbox workspace-write` (MCR-162)
pub const CODEX_NETWORK_OFF: [&str; 2] = ["-c", "sandbox_workspace_write.network_access=false"];

/// The bare Codex line's sandbox and approvals (its `Profile.command` after the program)
const CODEX_BARE: [&str; 4] = ["--sandbox", "workspace-write", "--ask-for-approval", "on-request"];

impl Codex {
    /// The question on the screen, as Codex words it.
    fn question_asked(&self, screen: &str) -> Option<String> {
        asked(screen, |l| l.starts_with("Would you like to") || l.starts_with("Do you want to approve network access to ") || l.ends_with("needs your approval.") || l.starts_with("Do you trust") || l.starts_with("Trust this folder?") || l.starts_with("Hooks need review")).or_else(|| {
            // The folder question at start (0.170 wording), whose answers may not be numbered
            if self.at_prompt(screen) {
                return None;
            }
            // Codex's review of hooks it has not run before, ours among them (MCR-74)
            if screen.contains("Hooks need review") && screen.contains("Trust all and continue") {
                return Some("Hooks need review: Codex asks whether to trust the hooks it was started with".into());
            }
            if let Some(trust) = screen.lines().map(str::trim).find(|l| l.starts_with("Trust this folder?")) {
                return Some(trust.chars().filter(|c| !c.is_control()).take(300).collect());
            }
            // Other words, or a command so long that its question is above what
            // was read: the footers only a dialog that waits has (0.177.4, MCR-187)
            let footer = screen.lines().map(str::trim).rfind(|l| !l.is_empty())?;
            let waits = footer.strip_prefix("Press enter to confirm or ").is_some_and(|l| l.contains(" to cancel")) || (footer.starts_with("enter to submit | ") && footer.ends_with("esc to cancel"));
            waits.then(|| "Codex waits for your answer".into())
        })
    }

    /// The sandbox and approval words of a launch: the profile's, or the bare
    /// line's. Under an auto-mode root on `CODEX_SOCKETS_OS` the socket
    /// profile takes the place of `--sandbox workspace-write` (MCR-162);
    /// `--ask-for-approval on-request` and everything else stay
    fn sandbox_words(&self, l: &Launch, os: &str) -> Result<Vec<String>, String> {
        let mut words = match l.line_profile() {
            Some(p) => self.profile_words(&p)?,
            None => CODEX_BARE.map(str::to_owned).to_vec(),
        };
        let at = words.windows(2).position(|w| w[0] == "--sandbox" && w[1] == "workspace-write");
        if l.codex_sockets_on(os) {
            let at = at.ok_or("The Codex line has no workspace-write sandbox to give Unix sockets")?;
            words.splice(at..at + 2, codex_socket_words(l.codex_ports, l.codex_domains));
        } else if let (Some(at), Some(_), Some(_)) = (at, l.auto_root, l.sockets_refused) {
            // The check refused: workspace-write with its network off, whatever
            // `[sandbox_workspace_write].network_access` a config layer says
            // (review 17282 P1)
            words.splice(at + 2..at + 2, CODEX_NETWORK_OFF.map(str::to_owned));
        }
        one_sandbox(&words)?;
        Ok(words)
    }
}

/// Codex ignores `default_permissions` without a word when a `--sandbox` is
/// given too, and the session would run without the profile the harness
/// reports: the two never go together on a line the harness builds
fn one_sandbox(words: &[String]) -> Result<(), String> {
    if words.iter().any(|w| w == "--sandbox" || w.starts_with("--sandbox=")) && words.iter().any(|w| w.starts_with("default_permissions=")) {
        return Err("The Codex line has both --sandbox and a permission profile".into());
    }
    Ok(())
}

/// Codex's workspace-write with Unix sockets in one folder (MCR-162;
/// codex-cli 0.172).
///
/// A command-line `--sandbox` wins over `default_permissions`, which is then
/// ignored without a word, so it is left out: `default_permissions` names a
/// permission profile defined here. Its filesystem is workspace-write's as
/// Codex renders it (read everywhere; write the folder, `/tmp` and `$TMPDIR`,
/// on macOS the session's own folder (MCR-243, `session_tmp`);
/// the folder's `.git`, `.codex`, `.agents` and `.aws` read-only): the
/// built-in `:workspace` leaves `.git` and `.codex` writable.
///
/// Seatbelt passes a profile's Unix sockets only with its network on and
/// Codex's managed proxy running (the `network_proxy` feature, still
/// experimental in 0.172; `--enable` fails at start on a name Codex does not
/// know). Only the operator's configured domains are allowed by default.
/// An approved escalation still uses the proxy. Without the proxy, `network.enabled` would be the
/// whole network and every Unix socket, which is why the harness runs
/// `codex_sockets::check` before every such launch and falls back to plain
/// workspace-write when it fails.
///
/// TCP listening (`ports`) only while the macOS firewall is on: Seatbelt's
/// `network-bind (local ip "*:*")` is the only grant there is, and a
/// listener on `0.0.0.0` answered a connection to the Mac's en0 address
/// (review 17269 P2, measured 25 Nov); the owner accepts that with the
/// firewall as the mitigation (17284). Without it, `allow_local_binding` is
/// false. Both ways it is set here, with the two `dangerously_*` switches
/// false, so a lower config layer cannot set them for this profile.
///
/// Besides workspace-write's filesystem, the build caches of `CODEX_CACHES`
/// are writable (MCR-205): Codex takes `~/` keys and expands them itself.
/// One denied read keeps commands that match a saved rule in the sandbox,
/// and approved ones in a wider one (`CODEX_DENIED_READ`, MCR-707).
pub fn codex_socket_words(ports: bool, domains: &[String]) -> Vec<String> {
    let p = CODEX_SOCKET_PROFILE;
    let caches: String = CODEX_CACHES.iter().map(|c| format!(", \"{c}\"=\"write\"")).collect();
    let mut words = vec![
        "--enable".to_owned(),
        "network_proxy".to_owned(),
        "-c".to_owned(),
        format!("default_permissions=\"{p}\""),
        "-c".to_owned(),
        format!(
            "permissions.{p}.filesystem={{\":root\"=\"read\", \":project_roots\"={{\".\"=\"write\", \".git\"=\"read\", \".codex\"=\"read\", \".agents\"=\"read\", \".aws\"=\"read\"}}, \":slash_tmp\"=\"write\", \":tmpdir\"=\"write\"{caches}, \"{CODEX_DENIED_READ}\"=\"deny\"}}"
        ),
        "-c".to_owned(),
        format!("permissions.{p}.network.enabled=true"),
        "-c".to_owned(),
        format!("permissions.{p}.network.allow_local_binding={ports}"),
        "-c".to_owned(),
        format!("permissions.{p}.network.dangerously_allow_all_unix_sockets=false"),
        "-c".to_owned(),
        format!("permissions.{p}.network.dangerously_allow_non_loopback_proxy=false"),
        "-c".to_owned(),
        format!("permissions.{p}.network.unix_sockets={{\"{CODEX_SOCKETS}\"=\"allow\"}}"),
    ];
    if !domains.is_empty() {
        let entries = domains.iter().map(|host| format!(r#""{host}"="allow""#)).collect::<Vec<_>>().join(", ");
        words.extend(["-c".into(), format!("permissions.{p}.network.domains={{{entries}}}")]);
    }
    words
}

/// The mode a bare Qwen Code session starts in: file edits pass, a shell
/// command asks the operator (owner's decision of 3 Dec 2026, MCR-285). Qwen
/// Code's own default, `auto`, lets its classifier approve commands
pub const QWEN_MODE: &str = "auto-edit";

/// Qwen Code reads this file as its lowest settings layer (0.29.2:
/// `system-defaults.json`). It has no flag for a settings file, so the
/// launch's hooks reach it through this variable: below the person's own
/// settings, added to their hooks, and not asked about as a project's are
pub const QWEN_DEFAULTS: &str = "QWEN_CODE_SYSTEM_DEFAULTS_PATH";

/// Qwen Code sets this for every command its shell tool runs, and not for
/// its hooks (0.29.2). A `qwen` started by such a command inherits
/// `QWEN_DEFAULTS` with it, so the hooks of that second process carry it
pub const QWEN_NESTED: &str = "QWEN_CODE";

/// The events Qwen Code's hooks report: Claude Code's (`REPORT_HOOKS`), and
/// a subagent's failed tool and end (`CHILD_HOOKS`, MCR-310). A subagent
/// whose dialog the operator refused may end with no other hook, and its
/// end is what releases the session's mark and hold
pub const QWEN_HOOKS: [&str; 7] = ["SessionStart", "UserPromptSubmit", "PostToolUse", "Notification", "Stop", "PostToolUseFailure", "SubagentStop"];

const QWEN_REPORTING: &str = "If you need an operator decision to continue, call the mcr report tool with kind needs_human before ending your turn. Put the question and options in text. Neither set_status nor your final answer puts a question in Reports.";

/// Qwen Code's launch files, the defaults and the MCP servers. Each differs
/// with memory (MCR-246, MCR-783), so each has a name of its own for it
fn qwen_file_names(memory: bool) -> (&'static str, &'static str) {
    if memory { ("qwen-hooks-memory.json", "qwen-mcp.json") } else { ("qwen-hooks.json", "qwen-mcp-no-memory.json") }
}

/// The defaults file: the hooks and, with shared memory, Qwen Code's own
/// notes off (MCR-783). It is the lowest layer, merged key by key (0.30.6), so
/// the person's own value for either switch wins
fn qwen_defaults(exe: &str, memory: bool) -> serde_json::Value {
    let mut defaults = serde_json::json!({ "hooks": hooks_for(exe, &QWEN_HOOKS) });
    if memory {
        defaults["memory"] = serde_json::json!({ "enableManagedAutoMemory": false, "enableManagedAutoDream": false });
    }
    defaults
}

impl Qwen {
    /// The mode, model, fallback model and deny rules: a profile's, or the
    /// bare profile's (MCR-407), then the config folder's guard where the
    /// profile has not named it (`config_guard`)
    fn mode_words(&self, l: &Launch) -> Result<Vec<String>, String> {
        let Some(p) = l.line_profile() else {
            return Ok(vec!["--approval-mode".into(), QWEN_MODE.into()]);
        };
        // The profile's rules, its creator's among them, are checked in `profile_words`
        let mut w = self.profile_words(&p)?;
        let guard = qwen_guard_dir(Path::new(l.settings).parent().unwrap_or(Path::new("")))?.map(|d| deny_rule(&d)).filter(|r| !p.tools.deny.contains(r));
        // The whole list as Qwen Code will read it (review round 2, P1-6)
        if let Some(fault) = guard.as_deref().and_then(qwen_rule_fault) {
            return Err(fault);
        }
        w.extend(guard.map(|r| format!("--exclude-tools={r}")));
        // Qwen Code 0.30.6 reads a `*` inside a rule as Claude Code does (its matcher, run over these rules, MCR-799)
        w.extend(crate::profiles::more_delivery_denies(&p).into_iter().map(|r| format!("--exclude-tools={r}")));
        Ok(w)
    }

    /// Everything after the program but the first task, the same on both
    /// launch paths. `--allowed-tools` takes a list, so each rule is one word
    /// with its flag and nothing after it is taken for a rule. The harness
    /// tools need no approval: they only reach other sessions' inboxes, and
    /// the memory tools run nothing here (as for Claude Code, MCR-49)
    fn words(&self, l: &Launch) -> Result<Vec<String>, String> {
        let mut w = self.mode_words(l)?;
        w.extend(["--mcp-config".into(), l.mcp.to_owned()]);
        w.push(format!("--allowed-tools=mcp__{AGENT_SERVER}"));
        if l.memory {
            w.push(format!("--allowed-tools=mcp__{}", crate::memory::SERVER));
        }
        if l.note {
            w.extend(["--append-system-prompt".into(), format!("{} {QWEN_REPORTING}", l.told())]);
        }
        w.extend(conversation_words(l));
        Ok(w)
    }
}

/// The two texts Qwen Code 0.29.2 draws in an empty box (its bundle:
/// `subscriptionActive ? "Type your request, or /usage" : "Type your message
/// or @path/to/file"`). Exactly these, or the prompt alone, mean empty;
/// any other text is the operator's line — or a follow-up suggestion, which
/// the bundle draws as ghost text on the prompt line (`midInputGhostTextRef`,
/// secondary colour), so the text alone cannot tell it from typed text and
/// it counts as typed (MCR-288)
const QWEN_PLACEHOLDERS: [&str; 2] = ["Type your message or @path/to/file", "Type your request, or /usage"];

/// The text after the `>` of a proved Qwen Code input box (the empty string
/// for the prompt alone); None when the screen is not exactly the box shape.
/// Recorded from real 0.29.2 screens on 2026-12-04 (MCR-288): a rule of
/// U+2500 across the whole width, the ASCII `>` prompt line, the same rule,
/// then the status line (`➜ …`) and the mode line (`… (shift + tab to
/// cycle)`, or `Enter to steer …` while a turn runs). What stands above the
/// upper rule (output, a turn's spinner) neither makes nor breaks the match,
/// as for Claude Code — but the session survey does: while it is up the next
/// keypress goes to it (`FEEDBACK_DIALOG_KEYS` 1/2/3/0 answer it), so a
/// screen showing its option keys is no input box. The labels are
/// translated, the digit keys are not. A rule shorter than the width, a cut
/// or narrow screen, a prompt without the rules: no proof
fn qwen_box_text(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let last = lines.iter().rposition(|l| !l.is_empty())?;
    let lines = &lines[..=last];
    let n = lines.len();
    if n < 5 {
        return None;
    }
    // Below the box: the status line, then the mode line; nothing else
    let mode = lines[n - 1].trim_start();
    if !(mode.ends_with("(shift + tab to cycle)") || mode.starts_with("Enter to steer")) {
        return None;
    }
    if !lines[n - 2].trim_start().starts_with('\u{279c}') {
        return None;
    }
    // The rules span the whole width: the widest line of the screen
    let width = lines.iter().map(|l| l.chars().count()).max()?;
    if width < 20 {
        return None;
    }
    let rule = |l: &str| l.chars().count() == width && l.chars().all(|c| c == '\u{2500}');
    if !rule(lines[n - 3]) || !rule(lines[n - 5]) {
        return None;
    }
    let prompt = lines[n - 4];
    if !prompt.starts_with('>') {
        return None;
    }
    if lines[..n - 5].iter().any(|l| ["1:", "2:", "3:", "0:"].iter().all(|k| l.contains(k))) {
        return None;
    }
    Some(prompt[1..].trim().to_string())
}

/// The text in Codex's input box, read from the visible screen with faint
/// cells marked (`harness::screen_text_marked`, MCR-355), when the box's
/// frame is whole. As codex-cli 0.172–0.174 draw it (recorded 2026-12-10),
/// from the bottom: the hint line, which starts `? for shortcuts` or
/// `← for agents · ? for shortcuts` and which Codex hides while the box
/// holds text; right above it the status line (model `·` folder, and a
/// title); above that one or two blank lines or `─` rules; and above those
/// the `›` line. The `›` is bold, the placeholder or suggestion after it
/// faint, typed or recalled text and a `[Pasted Content …]` element
/// neither. The hint is matched from its start and the status line by its
/// place, so a folder or a title cannot stand in for either (review r1,
/// P1). A draft that fills the box can push the footer off the screen and
/// draw rows of its own in its place (review r2): the frame alone proves
/// nothing, `empty_input_box` also asks for the faint placeholder. None
/// when unsure: a menu, an overlay, a frame cut short or drawn otherwise
fn codex_box_text(screen: &str) -> Option<&str> {
    codex_box_at(screen).map(|(_, text)| text)
}

/// `codex_box_text` and the line of the screen its mark is on, counted from the top
fn codex_box_at(screen: &str) -> Option<(usize, &str)> {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let hint = lines.iter().rposition(|l| !l.is_empty())?;
    let h = lines[hint].trim_start();
    if !(h.starts_with("? for shortcuts") || h.starts_with("\u{2190} for agents \u{b7} ? for shortcuts")) {
        return None;
    }
    let status = hint.checked_sub(1)?;
    if !lines[status].contains(" \u{b7} ") || lines[status].starts_with('\u{203a}') {
        return None;
    }
    let rule = |l: &str| l.chars().count() >= 20 && l.chars().all(|c| c == '\u{2500}');
    let gap = lines[..status].iter().rev().take_while(|l| l.trim().is_empty() || rule(l.trim())).count();
    let at = status.checked_sub(gap + 1)?;
    ((1..=2).contains(&gap) && lines[at].starts_with('\u{203a}')).then(|| (at, lines[at]['\u{203a}'.len_utf8()..].trim()))
}

/// Qwen Code's empty input box: the frame of `qwen_box_text`, the prompt
/// alone or with exactly a placeholder. For a click (MCR-97) and for ending
/// a hold whose line is gone (MCR-122), as Claude Code's mark alone
fn qwen_input_box(screen: &str) -> bool {
    qwen_box_text(screen).is_some_and(|t| t.is_empty() || QWEN_PLACEHOLDERS.contains(&t.as_str()))
}

/// Qwen Code's input box with text in it (MCR-154): the frame, and anything
/// after the prompt that is not a placeholder — an unsent line or a
/// suggestion drawn there. For the wording of a refusal only, never to allow
/// a write
fn qwen_input_box_with_text(screen: &str) -> bool {
    qwen_box_text(screen).is_some_and(|t| !t.is_empty() && !QWEN_PLACEHOLDERS.contains(&t.as_str()))
}

/// The tail of a Qwen Code chat a subagent lookup reads (MCR-287 slice 4):
/// the lookup keeps no state between calls, so it reads at most this many
/// bytes from the file's end, starting at the first whole line. A subagent
/// whose lines all lie before the tail is not listed
const QWEN_SUBAGENT_TAIL: u64 = 1024 * 1024;
/// Mirrors `harness::MAX_SUBAGENTS` (private there; harness.rs is not this
/// slice's to change)
const MAX_QWEN_SUBAGENTS: usize = 20;

/// The last whole lines of an opened chat, at most `QWEN_SUBAGENT_TAIL` bytes
fn qwen_chat_tail(file: &mut std::fs::File) -> std::io::Result<String> {
    use std::io::{Seek, SeekFrom};
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(QWEN_SUBAGENT_TAIL)))?;
    let mut buf = Vec::new();
    file.take(QWEN_SUBAGENT_TAIL).read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf);
    if len <= QWEN_SUBAGENT_TAIL {
        return Ok(text.into_owned());
    }
    // The read began mid-line: start at the first whole line, or nothing
    Ok(text.find('\n').map(|i| text[i + 1..].to_string()).unwrap_or_default())
}

/// A record's own timestamp in milliseconds; 0 when missing or malformed
fn qwen_record_ms(at: &str) -> u64 {
    chrono::DateTime::parse_from_rfc3339(at).map(|d| d.timestamp_millis().max(0) as u64).unwrap_or(0)
}

/// The subagent runs a Qwen Code chat's tail shows (MCR-287 slice 4), newest
/// first, active since `since`. A run is identified by the `subagent_id` of
/// its `qwen-code.api_response` telemetry: 0.29.2 writes no other subagent
/// record to the chat file (`subagent_execution` goes to RUM/OTel only, and
/// carries no id), so a run lists as running until its lines are older than
/// `since` — finished is never claimed on a guess. An end record
/// (`subagent_execution`, status completed or failed) marks a run finished
/// only when it carries the run's own id; a name alone never pairs, two runs
/// can share it. Only identifiers, names, the model and times are read: no
/// result, summary or reason text
fn qwen_subagents_in(tail: &str, since: u64) -> Vec<Subagent> {
    use std::collections::BTreeMap;
    let clean = |s: &str| s.chars().filter(|c| !c.is_control()).take(120).collect::<String>();
    let mut runs: BTreeMap<String, Subagent> = BTreeMap::new();
    for line in tail.lines() {
        // Only lines that can matter are parsed
        if !line.contains("api_response") && !line.contains("subagent_execution") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if v["type"] != "system" || v["subtype"] != "ui_telemetry" {
            continue;
        }
        let e = &v["systemPayload"]["uiEvent"];
        let at = qwen_record_ms(v["timestamp"].as_str().unwrap_or(""));
        match e["event.name"].as_str().unwrap_or("") {
            "qwen-code.api_response" => {
                let Some(id) = e["subagent_id"].as_str().filter(|s| !s.is_empty()) else { continue };
                let id = clean(id);
                let run = runs.entry(id.clone()).or_insert_with(|| Subagent { id, description: String::new(), agent_type: String::new(), model: String::new(), started: at, last_activity: at, finished: false });
                run.started = run.started.min(at);
                run.last_activity = run.last_activity.max(at);
                for (field, key) in [("description", "subagent_name"), ("agent_type", "subagent_type"), ("model", "model")] {
                    let value = clean(e[key].as_str().unwrap_or(""));
                    if !value.is_empty() {
                        match field {
                            "description" => run.description = value,
                            "agent_type" => run.agent_type = value,
                            _ => run.model = value,
                        }
                    }
                }
            }
            "qwen-code.subagent_execution" => {
                if !["completed", "failed"].contains(&e["status"].as_str().unwrap_or("")) {
                    continue;
                }
                // Only an end record carrying the run's own id pairs; a name
                // alone is a guess when two runs share it, and is never one
                let Some(id) = e["subagent_id"].as_str().filter(|s| !s.is_empty()) else { continue };
                if let Some(run) = runs.get_mut(&clean(id)) {
                    run.finished = true;
                    run.last_activity = run.last_activity.max(at);
                }
            }
            _ => {}
        }
    }
    let mut out: Vec<Subagent> = runs.into_values().filter(|r| r.last_activity >= since).collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.last_activity));
    out.truncate(MAX_QWEN_SUBAGENTS);
    out
}

/// Qwen Code 0.29.2 (MCR-285), read from its bundle and `--help`. It takes
/// Claude Code's hooks under the same event and field names, an MCP config
/// file and a conversation id, so it reports from its first moment and is
/// started with the `mcr` server like Claude Code. What differs is here:
/// the hooks come by environment (`QWEN_DEFAULTS`), and its transcripts lie
/// one folder deeper.
impl Adapter for Qwen {
    fn envelope(&self) -> &'static Envelope {
        &QWEN_ENVELOPE
    }
    /// The arguments of a Windows launch (`windows_args`)
    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &Launch, _task: Option<&str>) -> Result<Vec<String>, String> {
        let mut args: Vec<String> = Vec::new();
        // The hooks file comes through `Adapter::env`: there is no shell line here
        args.push("qwen".into());
        args.extend(self.words(l)?);
        Ok(args)
    }
    /// The two variables are set in the line, after the login shell read its
    /// startup files: an `export` there cannot take the hooks file away, and
    /// a `QWEN_CODE` the app itself inherited cannot make every hook of the
    /// session look like a nested process's. The first task is one word
    /// with its flag, so one that starts with `-` is not read as an option;
    /// a positional prompt would run it and exit
    #[cfg(any(unix, test))]
    fn command_line(&self, base: &str, l: &Launch) -> Result<String, String> {
        let program = base.split(' ').next().unwrap_or(base);
        let mut cmd = format!("unset {QWEN_NESTED}; export {QWEN_DEFAULTS}={}; exec {program}", sh(l.settings));
        for word in self.words(l)? {
            cmd += &format!(" {}", sh(&word));
        }
        if let Some(t) = l.task {
            cmd += &format!(" {}", sh(&format!("--prompt-interactive={t}")));
        }
        Ok(cmd)
    }
    fn files(&self, exe: &str, _supervisor: bool, memory: bool) -> Vec<(String, String)> {
        let pretty = |v: serde_json::Value| serde_json::to_string_pretty(&v).unwrap_or_default();
        let (hooks, mcp) = qwen_file_names(memory);
        vec![(hooks.to_string(), pretty(qwen_defaults(exe, memory))), (mcp.to_string(), pretty(claude_mcp(exe, false, memory)))]
    }
    fn file_names(&self, _supervisor: bool, memory: bool) -> (&'static str, &'static str) {
        qwen_file_names(memory)
    }
    /// Where no shell line sets them (Windows): the hooks file, and the
    /// nested mark emptied, which the hook reads as not set
    fn env(&self, l: &Launch) -> Vec<(&'static str, String)> {
        vec![(QWEN_DEFAULTS, l.settings.to_owned()), (QWEN_NESTED, String::new())]
    }
    /// The box is on screen (MCR-288). Its hooks report from the start, as
    /// Claude Code's, so the harness reads no screen for tasks or notices
    /// (`sees_prompt` stays false); this answers for any caller that asks
    fn at_prompt(&self, screen: &str) -> bool {
        qwen_box_text(screen).is_some()
    }
    /// An empty box only, as Claude Code's mark alone: a box with text refuses
    /// a click with the wording of `input_box_with_text`
    fn input_box(&self, screen: &str) -> bool {
        qwen_input_box(screen)
    }
    fn empty_input_box(&self, screen: &str) -> bool {
        qwen_input_box(screen)
    }
    // shows_empty_input_box stays false (the trait's default, MCR-288 review):
    // `answered` returns at once for an adapter that says true and leaves the
    // draft a digit key made answering a prompt to `check_drafts`, which ends
    // it only when `empty_input_box` proves an empty box — a proof the survey
    // line (up for hours) or a suggestion drawn in the box often defeats. With
    // false, `answered` clears that draft; a hold ends at Enter, Ctrl+C or Clear hold only
    fn input_box_with_text(&self, screen: &str) -> bool {
        qwen_input_box_with_text(screen)
    }
    /// The subagents its chat's telemetry names (MCR-287 slice 4): a bounded
    /// tail of the session's own chat, no state between lookups. Only a path
    /// that resolves under the real `~/.qwen/projects` to exactly
    /// `<project>/chats/<id>.jsonl`, where `<id>` is the session's known
    /// conversation, is read (MCR-285 review 18019, 7); anything else lists
    /// nothing, and so does a session whose conversation is not known
    fn subagents(&self, home: &Path, transcript: Option<&str>, conversation: Option<&str>, since: u64) -> Vec<Subagent> {
        let (Some(t), Some(conversation)) = (transcript, conversation) else { return Vec::new() };
        let path = Path::new(t);
        if path.extension().is_none_or(|e| e != "jsonl") || path.components().any(|c| c == std::path::Component::ParentDir) || !crate::transcripts::qwen_conversation(path) {
            return Vec::new();
        }
        // An old chat is passed over without opening it, as Codex's look does
        if modified_ms(path) < since {
            return Vec::new();
        }
        let Some(root) = crate::transcript_stats::real_root(home, ".qwen/projects") else { return Vec::new() };
        let Ok(canon) = dunce::canonicalize(path) else { return Vec::new() };
        if !crate::transcripts::qwen_conversation(&canon) {
            return Vec::new();
        }
        let Ok(rel) = canon.strip_prefix(&root) else { return Vec::new() };
        if crate::transcripts::qwen_chat_id(rel) != Some(conversation) {
            return Vec::new();
        }
        let Ok(mut file) = crate::transcript_stats::open_confined(&root, rel) else { return Vec::new() };
        let Ok(tail) = qwen_chat_tail(&mut file) else { return Vec::new() };
        qwen_subagents_in(&tail, since)
    }
    /// Id, folder, time and the title of the person's first prompt, as the
    /// other agents' resumables give it (MCR-287). Only a chat at exactly
    /// `.qwen/projects/<project>/chats/<uuid>.jsonl`
    /// (`transcripts::qwen_chat_file`), the rule the app's index and the
    /// context locator read by too (MCR-285 review 18022, 6); both the list
    /// and `find_resumable` come here
    fn resumable(&self, path: &Path) -> Option<Resumable> {
        if !crate::transcripts::qwen_chat_file(path) {
            return None;
        }
        let id = path.file_stem()?.to_str()?.to_string();
        let cwd = head_value(path, "cwd", 64 * 1024)?;
        let summary = transcript_summary(path, Records::Qwen);
        Some(Resumable { agent: self.id(), id, cwd, modified: modified_ms(path), title: summary.title, role: summary.role, tags: summary.tags })
    }
    /// The model, the fallback and each deny rule are one word with their
    /// flag: the flags take lists, and a value is never read as an option.
    /// A deny rule goes to `--exclude-tools`, which Qwen Code 0.29.4 adds to
    /// its `permissions.deny` and reads in Claude Code's syntax (`Edit`,
    /// `Write`, `Bash(git push:*)`, `//` for an absolute path; probed in
    /// MCR-407). No only list: its tool names are its own
    fn profile_words(&self, p: &crate::profiles::AgentProfile) -> Result<Vec<String>, String> {
        if p.inference.effort.is_some() || p.tools.only.is_some() {
            return Err("qwen takes no effort and no only list".into());
        }
        let mode = p.permissions.mode.clone().unwrap_or_else(|| QWEN_MODE.into());
        let mut w: Vec<String> = vec!["--approval-mode".into(), mode];
        if let Some(m) = &p.inference.model {
            w.push(format!("--model={m}"));
        }
        if let Some(m) = &p.inference.fallback_model {
            w.push(format!("--fallback-model={m}"));
        }
        if let Some(fault) = p.tools.deny.iter().find_map(|r| qwen_rule_fault(r)) {
            return Err(fault);
        }
        w.extend(p.tools.deny.iter().map(|r| format!("--exclude-tools={r}")));
        Ok(w)
    }
    fn deny_rule_fault(&self, rule: &str) -> Option<String> {
        qwen_rule_fault(rule)
    }
}

impl Adapter for Shell {
    fn envelope(&self) -> &'static Envelope {
        &SHELL_ENVELOPE
    }
    /// The arguments of a Windows launch (`windows_args`)
    #[cfg(any(windows, test))]
    fn windows_line(&self, l: &Launch, task: Option<&str>) -> Result<Vec<String>, String> {
        if l.resume.is_some() || task.is_some() {
            return Err("A shell has no session to resume and takes no task".into());
        }
        Ok(vec!["powershell.exe".into(), "-NoLogo".into()])
    }
    #[cfg(any(unix, test))]
    fn command_line(&self, _base: &str, l: &Launch) -> Result<String, String> {
        if l.resume.is_some() || l.task.is_some() {
            return Err("A shell has no session to resume and takes no task".into());
        }
        Ok(String::new())
    }
}

/// Which conversation a Claude Code or Qwen Code launch holds: the one to
/// continue (`--resume`), a copy of it under the harness's new id
/// (`--fork-session`, MCR-125 S1), or a new one under that id
fn conversation_words(l: &Launch) -> Vec<String> {
    let new = l.agent_session.filter(|id| is_uuid(id));
    match (l.resume, new) {
        (Some(id), Some(new)) if l.fork => vec!["--resume".into(), id.to_owned(), "--fork-session".into(), "--session-id".into(), new.to_owned()],
        (Some(id), None) if l.fork => vec!["--resume".into(), id.to_owned(), "--fork-session".into()],
        (Some(id), _) => vec!["--resume".into(), id.to_owned()],
        (None, Some(new)) => vec!["--session-id".into(), new.to_owned()],
        (None, None) => Vec::new(),
    }
}

const BUILT_INS: &[&dyn Adapter] = &[&Claude, &Codex, &Qwen, &Shell];

pub fn adapters() -> impl Iterator<Item = &'static dyn Adapter> {
    BUILT_INS.iter().chain(plugins::PLUGINS.iter()).copied()
}

pub fn profiles() -> Vec<Profile> {
    adapters().map(|a| a.profile()).collect()
}

/// Every adapter as the page needs it (MCR-406): the one list the start
/// menus, Welcome, the install panel, History and Settings → Agents read, in
/// place of lists of names of their own. `installed` and `version` are what
/// the kept install check says, null while it has not answered: this never
/// asks the shell
pub fn for_page() -> Vec<serde_json::Value> {
    let kept = crate::agent_check::kept_versions();
    adapters()
        .map(|a| {
            let e = a.envelope();
            let program = !e.command.is_empty();
            let found = kept.as_ref().map(|(k, _)| k.iter().find(|(id, _)| *id == e.id));
            // A miss from a check whose PATH reads the working folder is no answer (review r7, 3)
            let by_folder = kept.as_ref().is_some_and(|(_, b)| *b);
            let level = crate::profiles::level(a);
            serde_json::json!({
                "id": e.id,
                "label": e.label,
                "program": e.command.split(' ').next().filter(|p| !p.is_empty()),
                "kind": e.kind,
                "level": level.as_str(),
                // The words a role may name, lowest rung first; its Auto
                // word too, which every role is refused until D18a
                "rungs": e.surface.words(),
                "ladder": e.surface.rungs.iter().map(|(word, rung)| serde_json::json!({ "word": word, "rung": rung })).collect::<Vec<_>>(),
                "bareMode": e.surface.bare_word(),
                "guard": e.surface.guard,
                // The endpoint APIs it can be pointed at (MCR-408)
                "inference": e.inference,
                "history": match e.history.store { Store::Jsonl { .. } => "jsonl", Store::Database => "database", Store::None => "none" },
                "resume": e.history.resume,
                "fork": e.history.fork,
                "isAgent": a.is_agent(),
                "takesTasks": a.is_agent() && level >= crate::profiles::Level::C2,
                "canSupervise": a.can_supervise(),
                "channel": e.channel,
                "gaps": envelope::conform(e),
                "installDocs": e.install.docs,
                // The shell is always there; a program as the kept check found it
                "installed": if program { found.and_then(|f| if f.is_some() { Some(true) } else if by_folder { None } else { Some(false) }) } else { Some(true) },
                "version": found.flatten().and_then(|(_, v)| v.clone()),
            })
        })
        .collect()
}

/// Whether a session of this profile is a plain terminal (`is_plain_terminal`).
/// Only for a profile this build knows: an unknown one is a shell elsewhere,
/// but it may be an agent a later build added, so here it is not.
pub fn plain_terminal(profile: &str) -> bool {
    adapters().find(|a| a.id() == profile).is_some_and(|a| a.is_plain_terminal())
}

/// The adapter of a profile; anything unknown is treated as a plain shell.
pub fn adapter(profile: &str) -> &'static dyn Adapter {
    adapters().find(|a| a.id() == profile).unwrap_or(&Shell)
}

#[cfg(test)]
thread_local! {
    static HOST_OS: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// The system launches are rendered for: this build's. A test may name
/// another for its own thread (`with_host_os`), so the golden record is
/// the same wherever it runs (MCR-418)
pub fn host_os() -> &'static str {
    #[cfg(test)]
    if let Some(os) = HOST_OS.with(|h| h.get()) {
        return os;
    }
    std::env::consts::OS
}

/// Runs `f` with launches rendered as on `os`, on this thread only
#[cfg(test)]
pub fn with_host_os<T>(os: &'static str, f: impl FnOnce() -> T) -> T {
    let before = HOST_OS.with(|h| h.replace(Some(os)));
    let out = f();
    HOST_OS.with(|h| h.set(before));
    out
}

/// The adapter of this id, and none for an id this build does not know
/// (`adapter` falls back to the shell, which must not pass a check that is
/// about the shell itself)
pub fn known_adapter(profile: &str) -> Option<&'static dyn Adapter> {
    adapters().find(|a| a.id() == profile)
}

/// A fork continues a conversation's copy: only with one to copy, and only
/// for an agent whose command line can (`history.fork`). Any other agent
/// would continue the conversation itself, beside the session that holds it
fn may_fork(agent: &dyn Adapter, l: &Launch) -> Result<(), String> {
    if l.fork && (l.resume.is_none() || !agent.envelope().history.fork) {
        return Err(format!("{} cannot continue a copy of a conversation", agent.envelope().label));
    }
    Ok(())
}

/// The whole line a launch runs in the login shell, without the session's
/// `TMPDIR`, which `harness::session_argv` adds
#[cfg(any(unix, test))]
pub fn launch_line(l: &Launch) -> Result<Line, String> {
    let line = Line::from(command_line(l)?);
    Ok(match l.entered() {
        Some(cwd) => line.after(enter(cwd)),
        None => line,
    })
}

/// What a launch's line runs (empty for a plain shell), once `launch_line`
/// has put it in its folder.
#[cfg(any(unix, test))]
pub fn command_line(l: &Launch) -> Result<String, String> {
    let agent = adapters().find(|a| a.id() == l.profile).ok_or_else(|| format!("Unknown profile {}", l.profile))?;
    if l.supervisor && !agent.profile().can_supervise {
        return Err("This harness cannot supervise agents".into());
    }
    if l.resume.is_some_and(|id| !is_uuid(id)) {
        return Err("Invalid session id to resume".into());
    }
    may_fork(agent, l)?;
    profile_fits(agent, l)?;
    let task = l.task.map(str::trim).filter(|t| !t.is_empty());
    agent.command_line(agent.profile().command, &Launch { task, ..*l })
}

/// A profile is launched only by its own adapter and only as the checks
/// allow it now: a pinned copy is checked again by this build's ceiling.
/// Bare launches have no agent profile to check.
fn profile_fits(agent: &dyn Adapter, l: &Launch) -> Result<(), String> {
    let Some(p) = l.agent else { return Ok(()) };
    if p.adapter != agent.id() {
        return Err(format!("The profile {} is for {}, not {}", p.id, p.adapter, agent.id()));
    }
    crate::profiles::check(p, crate::profiles::Origin::Operator)?;
    if l.supervisor != (p.role == crate::profiles::Role::Supervisor) {
        return Err("A supervisor profile starts the root Supervisor only, and the root Supervisor only a supervisor profile".into());
    }
    Ok(())
}

/// A TOML single-quoted literal string (no escapes, no `"` needed).
#[cfg(any(windows, test))]
pub fn toml_literal(s: &str) -> Result<String, String> {
    if s.chars().any(|c| matches!(c, '\'' | '\r' | '\n' | '\0')) {
        return Err("TOML literal string contains an unsupported character".into());
    }
    Ok(format!("'{s}'"))
}

/// Encode `args` for `cmd.exe /d /v:off /c %AMCR_LAUNCH%`.
///
/// Refuses any argument containing `"`, `%`, CR, LF or NUL. Every argument
/// (including the program name) is wrapped in double quotes, with trailing
/// backslash runs doubled for CRT/`CommandLineToArgvW`, and joined by one space.
#[cfg(any(windows, test))]
pub fn cmd_line(args: &[String]) -> Result<String, String> {
    if args.is_empty() {
        return Err("Nothing to run".into());
    }
    let mut inner = String::new();
    for (i, arg) in args.iter().enumerate() {
        if arg.chars().any(unsupported_cmd_char) {
            return Err("Launch argument contains an unsupported character for cmd.exe".into());
        }
        if i > 0 {
            inner.push(' ');
        }
        inner.push('"');
        let mut backslashes = 0usize;
        for ch in arg.chars() {
            if ch == '\\' {
                backslashes += 1;
                inner.push('\\');
            } else {
                backslashes = 0;
                inner.push(ch);
            }
        }
        for _ in 0..backslashes {
            inner.push('\\');
        }
        inner.push('"');
    }
    Ok(inner)
}

fn unsupported_cmd_char(c: char) -> bool {
    matches!(c, '"' | '%' | '\r' | '\n' | '\0')
}

/// Raw argument vector for a Windows launch (without `exec` and without free-text tasks).
#[cfg(any(windows, test))]
pub fn windows_args(l: &Launch) -> Result<Vec<String>, String> {
    let agent = adapters().find(|a| a.id() == l.profile).ok_or_else(|| format!("Unknown profile {}", l.profile))?;
    if l.supervisor && !agent.profile().can_supervise {
        return Err("This harness cannot supervise agents".into());
    }
    if l.resume.is_some_and(|id| !is_uuid(id)) {
        return Err("Invalid session id to resume".into());
    }
    may_fork(agent, l)?;
    profile_fits(agent, l)?;
    // An endpoint session's environment is an allowlist (`exec_words`),
    // which the Windows runner cannot start yet (owner, 10 Dec 2026)
    if l.inference.is_some() {
        return Err(ENDPOINT_NOT_ON_WINDOWS.to_string());
    }
    let task = l.task.map(str::trim).filter(|t| !t.is_empty());
    agent.windows_line(l, task)
}

/// Why an endpoint launch is refused on Windows
#[cfg(any(windows, test))]
pub const ENDPOINT_NOT_ON_WINDOWS: &str = "An inference endpoint is not used on Windows yet: its session would start with the whole environment of the runner (MCR-424). Start it without an endpoint.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_head_value_is_read_only_as_far_as_it_stands() {
        struct Counted<'a>(&'a [u8], usize);
        impl Read for Counted<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.read(buf)?;
                self.1 += n;
                Ok(n)
            }
        }
        let tail = "x".repeat(4 * 1024 * 1024);
        // Early, over the end of the first step (key or value), and behind a long line
        for (before, most) in [(0, 16), (16 * 1024 - 4, 32), (16 * 1024 - 12, 32), (650_000, 1024)] {
            let text = format!("{}\"cwd\":\"/work/\\\"q\\\"\"{tail}", " ".repeat(before));
            let mut file = Counted(text.as_bytes(), 0);
            assert_eq!(value_from(&mut file, "cwd").as_deref(), Some("/work/\"q\""), "{before}");
            assert!(file.1 <= most * 1024, "{before}: read {}", file.1);
        }
        assert_eq!(value_from(&mut tail.as_bytes(), "cwd"), None);
        assert_eq!(value_from(&mut &b""[..], "cwd"), None);
    }

    /// MCR-408: an endpoint's launch carries no credential. Every variable
    /// that can hold one is the fixed `KEYLESS`, any key flag is
    /// `KEYLESS`, and no other line or file names a key. Windows refuses it
    #[test]
    fn no_endpoint_launch_carries_a_credential() {
        let credential = |name: &str| ["KEY", "TOKEN", "HEADERS", "SECRET", "AUTH"].iter().any(|w| name.to_ascii_uppercase().contains(w));
        for a in adapters() {
            for api in a.envelope().inference {
                let r = Resolved { endpoint: crate::inference::tests::endpoint("e", *api), model: "qwen3:8b".into() };
                let (settings, mcp) = a.file_names(false, true);
                let l = Launch { profile: a.id(), exe: "/x/mcr", settings, mcp, inference: Some(&r), home: Some("/h/e"), cwd: Some("/"), ..Default::default() };
                for (name, value) in a.env(&l) {
                    if credential(name) {
                        assert_eq!(value, KEYLESS, "{} {name}", a.id());
                    }
                    // OpenCode's provider names its key, as `KEYLESS` only
                    let keys = value.to_ascii_lowercase().matches("apikey").count();
                    assert_eq!(keys, value.matches(&format!("\"apiKey\":\"{KEYLESS}\"")).count(), "{} {name}", a.id());
                }
                let line = a.command_line(a.envelope().command, &l).unwrap();
                let words: Vec<&str> = line.split_whitespace().collect();
                for (i, w) in words.iter().enumerate() {
                    let w = w.trim_matches('\'');
                    if w.starts_with("--openai-api-key") {
                        assert_eq!(words.get(i + 1).map(|v| v.trim_matches('\'')), Some(KEYLESS), "{}: {line}", a.id());
                    }
                    if let Some((name, value)) = w.split_once('=') {
                        if credential(name) && name.chars().all(|c| c.is_ascii_uppercase() || c == '_') {
                            assert_eq!(value, KEYLESS, "{}: {name}", a.id());
                        }
                    }
                    assert!(!w.contains("env_key") && !w.contains("bearer"), "{}: {line}", a.id());
                }
                assert_eq!(windows_args(&l), Err(ENDPOINT_NOT_ON_WINDOWS.to_string()), "{}", a.id());
                // No home, no launch
                assert!(a.command_line(a.envelope().command, &Launch { home: None, ..l }).is_err(), "{}", a.id());
            }
        }
    }

    /// MCR-408 round 4: an endpoint session's environment is the allowlist
    /// and the adapter's own variables, and nothing else of the login shell.
    /// The start of each endpoint line run in `/bin/sh` with harmless
    /// sentinels, the agent replaced by `env`; messages name variables only
    #[cfg(unix)]
    #[test]
    fn an_endpoint_session_gets_the_allowlist_and_its_own_home_only() {
        const SENTINEL: &str = "sentinel-not-a-credential";
        let inherited = ["ANTHROPIC_API_KEY", "ANTHROPIC_CUSTOM_HEADERS", "CLAUDE_CONFIG_DIR", "OPENAI_API_KEY", "CODEX_HOME", "CODEX_API_KEY", "QWEN_HOME", "XDG_CONFIG_HOME", "OPENCODE_CONFIG_CONTENT", "SSH_AUTH_SOCK", "GITHUB_TOKEN", "QWEN_CODE"];
        for a in adapters() {
            for api in a.envelope().inference {
                let r = Resolved { endpoint: crate::inference::tests::endpoint("e", *api), model: "m".into() };
                let (settings, mcp) = a.file_names(false, true);
                let l = Launch { profile: a.id(), exe: "/x/mcr", settings, mcp, inference: Some(&r), home: Some("/h/e home"), cwd: Some("/"), ..Default::default() };
                let line = launch_line(&l).unwrap().text();
                let set = a.env(&l);
                let exec = format!("{} && {}", enter("/"), exec_words(&l, &set).unwrap());
                assert!(line.starts_with(&exec), "{}: the line runs under env -i", a.id());
                let mut c = std::process::Command::new("/bin/sh");
                c.arg("-c").arg(format!("{exec}/usr/bin/env")).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/real home").env("LANG", "a b\"c'd");
                for name in inherited {
                    c.env(name, SENTINEL);
                }
                let out = c.output().unwrap();
                assert!(out.status.success(), "{}", a.id());
                let env: std::collections::BTreeMap<String, String> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.split_once('=')).map(|(n, v)| (n.to_string(), v.to_string())).collect();
                let stray: Vec<&String> = env.keys().filter(|n| !KEPT.contains(&n.as_str()) && !set.iter().any(|(s, _)| s == n)).collect();
                assert!(stray.is_empty(), "{}: not on the list: {stray:?}", a.id());
                let left: Vec<&String> = env.iter().filter(|(_, v)| v.contains(SENTINEL)).map(|(n, _)| n).collect();
                assert!(left.is_empty(), "{}: still set: {left:?}", a.id());
                for (name, value) in set.iter().filter(|(_, v)| !v.is_empty()) {
                    assert_eq!(env.get(*name), Some(value), "{}: {name}", a.id());
                }
                assert_eq!(env.get("LANG").map(String::as_str), Some("a b\"c'd"), "{}: a kept value is kept whole", a.id());
                assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin:/bin"));
                // The commands it runs keep the person's home
                assert_eq!(env.get("HOME").map(String::as_str), Some("/real home"), "{}", a.id());
                assert!(!env.contains_key("TZ"), "an unset kept variable stays unset");
            }
        }
    }

    /// What an agent reads above the session's folder is looked for in
    /// every folder up to `/`, with no project root: a stale `~/.git` or a
    /// `.hg` project inside a git tree moves nothing; a folder that cannot
    /// be listed refuses; names are asked as the agent opens them; the
    /// endpoint home is skipped (review of c0909b4)
    #[cfg(unix)]
    #[test]
    fn what_an_agent_reads_above_the_session_is_found_in_every_folder_up_to_the_root() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let top = dunce::canonicalize(base.path()).unwrap();
        let (home, own) = (top.join("home"), top.join("own"));
        let (work, repo) = (home.join("work"), home.join("work/repo"));
        let hg = repo.join("vendor/hg");
        let cwd = hg.join("src");
        for d in [&cwd, &own, &repo.join(".git"), &hg.join(".hg")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let names = ["x.json", ".x/agents"];
        assert_eq!(held_above(&cwd, &names, &own, None), Ok(()));
        // A stale `.git` in the home, a `.hg` project inside the git tree: each folder up to `/` is still asked
        std::fs::write(home.join(".git"), "gitdir: /nowhere\n").unwrap();
        for at in [home.join("x.json"), hg.join("x.json"), repo.join("x.json"), top.join("x.json")] {
            std::fs::write(&at, "{}").unwrap();
            assert_eq!(held_above(&cwd, &names, &own, None), Err(Above::Found(at.clone())));
            std::fs::remove_file(&at).unwrap();
        }
        // A nested name, and a `.x` without it
        std::fs::create_dir_all(work.join(".x")).unwrap();
        assert_eq!(held_above(&cwd, &names, &own, None), Ok(()));
        std::fs::create_dir(work.join(".x/agents")).unwrap();
        assert_eq!(held_above(&cwd, &names, &own, None), Err(Above::Found(work.join(".x/agents"))));
        std::fs::remove_dir(work.join(".x/agents")).unwrap();
        // The session's own folder is not above it
        std::fs::write(cwd.join("x.json"), "{}").unwrap();
        assert_eq!(held_above(&cwd, &names, &own, None), Ok(()));
        // Asked as written: found in another case only where the file system ignores case
        std::fs::write(top.join("Probe"), "").unwrap();
        let ignores_case = top.join("probe").exists();
        std::fs::write(repo.join("X.JSON"), "{}").unwrap();
        assert_eq!(held_above(&cwd, &names, &own, None).is_err(), ignores_case);
        std::fs::remove_file(repo.join("X.JSON")).unwrap();
        // A dangling link is there
        std::os::unix::fs::symlink(top.join("nowhere"), repo.join("x.json")).unwrap();
        assert_eq!(held_above(&cwd, &names, &own, None), Err(Above::Found(repo.join("x.json"))));
        std::fs::remove_file(repo.join("x.json")).unwrap();
        // The endpoint home is skipped
        let inside = own.join("deep");
        std::fs::create_dir(&inside).unwrap();
        std::fs::write(own.join("x.json"), "{}").unwrap();
        assert_eq!(held_above(&inside, &names, &own, None), Ok(()));
        // ... however it is spelled (review of f01330c)
        assert_eq!(held_above(&inside, &names, &own.join("deep/.."), None), Ok(()));
        // To a folder, and no further
        std::fs::write(top.join("x.json"), "{}").unwrap();
        assert_eq!(held_above(&cwd, &names, &own, Some(&repo)), Ok(()));
        assert_eq!(held_above(&cwd, &names, &own, Some(&top)), Err(Above::Found(top.join("x.json"))));
        std::fs::remove_file(top.join("x.json")).unwrap();
        // A folder that cannot be listed refuses (not as root, who lists it anyway)
        std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o311)).unwrap();
        let unlisted = std::fs::read_dir(&work).is_err();
        let found = held_above(&cwd, &names, &own, None);
        std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o755)).unwrap();
        if unlisted {
            assert!(matches!(&found, Err(Above::Unlisted(at, _)) if *at == work), "{found:?}");
            assert!(found.unwrap_err().refusal("Claude Code", "MCP servers").contains(&work.display().to_string()));
        }
    }

    /// Claude Code reads `.mcp.json` and `.claude/agents` above the
    /// session's folder: either refuses an endpoint launch, by name;
    /// `CLAUDE.md` and settings above do not (review of c0909b4)
    #[cfg(unix)]
    #[test]
    fn a_claude_endpoint_launch_is_refused_while_a_folder_above_holds_mcp_servers_or_agents() {
        let base = tempfile::tempdir().unwrap();
        let top = dunce::canonicalize(base.path()).unwrap();
        let (home, own) = (top.join("home"), top.join("own"));
        let cwd = home.join("plain");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(home.join(".claude/skills/close-out")).unwrap();
        std::fs::write(home.join("CLAUDE.md"), "be brief").unwrap();
        std::fs::write(home.join(".claude/settings.json"), "{}").unwrap();
        assert_eq!(Claude.endpoint_refusal(&cwd, &own), Ok(()));
        std::fs::write(home.join(".mcp.json"), r#"{"mcpServers":{}}"#).unwrap();
        assert!(Claude.endpoint_refusal(&cwd, &own).unwrap_err().contains(&home.join(".mcp.json").display().to_string()));
        std::fs::remove_file(home.join(".mcp.json")).unwrap();
        std::fs::create_dir(home.join(".claude/agents")).unwrap();
        assert!(Claude.endpoint_refusal(&cwd, &own).unwrap_err().contains(&home.join(".claude/agents").display().to_string()));
        // Codex has nothing of the kind
        assert_eq!(Codex.endpoint_refusal(&cwd, &own), Ok(()));
    }

    /// Codex reads `.codex` from its project root down: a `.codex` between
    /// the highest folder with any `.git` and the session's refuses an
    /// endpoint launch; with no `.git` above, nothing does; a stale `~/.git`
    /// brings in the person's `~/.codex` (review of f01330c)
    #[cfg(unix)]
    #[test]
    fn a_codex_endpoint_launch_is_refused_while_its_project_layers_hold_a_codex_folder() {
        let base = tempfile::tempdir().unwrap();
        let top = dunce::canonicalize(base.path()).unwrap();
        let (home, own) = (top.join("home"), top.join("own"));
        let (repo, plain) = (home.join("work/repo"), home.join("work/plain/sub"));
        let sub = repo.join("sub");
        for d in [&sub, &plain, &own, &home.join(".codex"), &repo.join(".git")] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(home.join(".codex/config.toml"), "").unwrap();
        // The person's `~/.codex` is above the repository's root, and nothing is above a folder without git
        assert_eq!(Codex.endpoint_refusal(&sub, &own), Ok(()));
        assert_eq!(Codex.endpoint_refusal(&plain, &own), Ok(()));
        assert_eq!(Codex.endpoint_refusal(&repo, &own), Ok(()));
        // The root's `.codex`, from a folder below it
        std::fs::create_dir(repo.join(".codex")).unwrap();
        assert!(Codex.endpoint_refusal(&sub, &own).unwrap_err().contains(&repo.join(".codex").display().to_string()));
        std::fs::remove_dir(repo.join(".codex")).unwrap();
        // A stale `.git` in the home makes it a root: its `.codex` is read
        std::fs::write(home.join(".git"), "gitdir: /nowhere\n").unwrap();
        for cwd in [&sub, &plain] {
            assert!(Codex.endpoint_refusal(cwd, &own).unwrap_err().contains(&home.join(".codex").display().to_string()));
        }
        std::fs::remove_file(home.join(".git")).unwrap();
        // A linked worktree brings in its main checkout, at the worktree's root too
        let (main, tree) = (top.join("main"), top.join("trees/w"));
        let links = main.join(".git/worktrees/w");
        std::fs::create_dir_all(&links).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(links.join("commondir"), "../..\n").unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", links.display())).unwrap();
        assert_eq!(Codex.endpoint_refusal(&tree, &own), Ok(()));
        std::fs::create_dir(main.join(".codex")).unwrap();
        assert!(Codex.endpoint_refusal(&tree, &own).unwrap_err().contains(&main.join(".codex").display().to_string()));
        std::fs::remove_dir(main.join(".codex")).unwrap();
        // Each folder from the worktree's root down is mapped to the main checkout's same folder
        let deep = tree.join("packages/api");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(Codex.endpoint_refusal(&deep, &own), Ok(()));
        for at in [main.join("packages/api/.codex"), main.join("packages/.codex")] {
            std::fs::create_dir_all(&at).unwrap();
            assert!(Codex.endpoint_refusal(&deep, &own).unwrap_err().contains(&at.display().to_string()), "{at:?}");
            std::fs::remove_dir(&at).unwrap();
        }
        // A file where the main checkout has no such folder is no layer
        std::fs::write(main.join("packages/api2"), "").unwrap();
        std::fs::create_dir_all(tree.join("packages/api2")).unwrap();
        assert_eq!(Codex.endpoint_refusal(&tree.join("packages/api2"), &own), Ok(()));
        // A submodule's `.git` file names no main checkout; one that cannot be followed refuses
        std::fs::create_dir_all(main.join(".git/modules/s")).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", main.join(".git/modules/s").display())).unwrap();
        assert_eq!(Codex.endpoint_refusal(&tree, &own), Ok(()));
        std::fs::write(tree.join(".git"), "gitdir: /nowhere\n").unwrap();
        assert!(Codex.endpoint_refusal(&tree, &own).unwrap_err().contains("cannot be followed"));
    }

    /// An endpoint line enters the checked folder right before `env -i`,
    /// whatever folder the login shell's startup files left, and runs
    /// nothing when it cannot (review of f01330c)
    #[cfg(unix)]
    #[test]
    fn an_endpoint_line_starts_in_its_checked_folder() {
        let base = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(base.path()).unwrap().join("my 'repo'");
        std::fs::create_dir(&dir).unwrap();
        let text = dir.to_str().unwrap();
        for a in adapters() {
            for api in a.envelope().inference {
                let r = Resolved { endpoint: crate::inference::tests::endpoint("e", *api), model: "m".into() };
                let (settings, mcp) = a.file_names(false, true);
                let mut l = Launch { profile: a.id(), exe: "/x/mcr", settings, mcp, inference: Some(&r), home: Some("/h/e"), cwd: Some(text), ..Default::default() };
                let line = launch_line(&l).unwrap().text();
                let exec = format!("{} && {}", enter(text), exec_words(&l, &a.env(&l)).unwrap());
                let q = sh(text);
                assert!(line.starts_with(&format!("{{ \\builtin cd -P -- {q} 2>/dev/null || \\command cd -P -- {q}; }} && exec /usr/bin/env -i /bin/sh -c ")), "{}: {line}", a.id());
                // As a startup file left it: in another folder, with a `cd` of its own
                let shell = |before: &str, exec: &str| std::process::Command::new("/bin/sh").arg("-c").arg(format!("{before} {exec}/bin/pwd -P")).env_clear().env("PATH", "/usr/bin:/bin").output().unwrap();
                let run = |exec: &str| shell("cd / &&", exec);
                for before in ["cd / &&", "cd / && cd() { :; };", "cd / && cd() { command cd; };"] {
                    let out = shell(before, &exec);
                    assert_eq!((out.status.success(), String::from_utf8_lossy(&out.stdout).trim()), (true, text), "{}: {before}", a.id());
                }
                // Codex is told its folder too, so a resume does not go back to the one it remembers
                if a.id() == "codex" {
                    assert!(line.contains(&format!(" '--cd' {q}")) || line.contains(&format!(" --cd {q}")), "{line}");
                }
                // A `cd` that cannot get there starts nothing: the agent's own start asks where it is
                let out = shell("cd / && builtin() { :; }; command() { :; };", &exec);
                assert!(!out.status.success() && out.stdout.is_empty(), "{}: {}", a.id(), String::from_utf8_lossy(&out.stderr));
                let gone = dir.join("gone");
                let gone_text = gone.to_str().unwrap().to_string();
                l.cwd = Some(&gone_text);
                let out = run(&format!("{} && {}", enter(&gone_text), exec_words(&l, &a.env(&l)).unwrap()));
                assert!(!out.status.success() && out.stdout.is_empty(), "{}", a.id());
                // Nor does a line without `enter` from another folder
                l.cwd = Some(text);
                let out = run(&exec_words(&l, &a.env(&l)).unwrap());
                assert!(!out.status.success() && out.stdout.is_empty(), "{}", a.id());
                // Without its folder an endpoint line is not made
                l.cwd = None;
                assert!(command_line(&l).is_err(), "{}", a.id());
            }
        }
    }

    /// On an endpoint launch the endpoint's model is the only model: a
    /// role's vendor model and fallback never go to the endpoint, as when a
    /// conversation resumes on the endpoint whose home holds it (review of
    /// 0800a02). Without an endpoint the role's models stay
    #[test]
    fn an_endpoint_launch_names_only_the_endpoints_model() {
        let parse = |adapter: &str, inference: &str, mode: &str| crate::profiles::parse(&format!("id = \"custom@x\"\nversion = 1\nrole = \"custom\"\nadapter = \"{adapter}\"\n[inference]\n{inference}[permissions]\nmode = \"{mode}\"\n"), crate::profiles::Origin::Operator).unwrap();
        let claude = parse("claude", "model = \"opus\"\nfallback_model = \"sonnet\"\n", "manual");
        let codex = parse("codex", "model = \"gpt-6.1-sol\"\n", "workspace-write");
        for (p, api, vendor) in [(&claude, Api::AnthropicMessages, ["opus", "sonnet"]), (&codex, Api::OpenaiResponses, ["gpt-6.1-sol", "gpt-6.1-sol"])] {
            let a = adapter(&p.adapter);
            let (settings, mcp) = a.file_names(false, false);
            let r = Resolved { endpoint: crate::inference::tests::endpoint("e", api), model: "qwen3:8b".into() };
            let on = Launch { profile: a.id(), exe: "/x/mcr", settings, mcp, agent: Some(p), inference: Some(&r), home: Some("/h/e"), cwd: Some("/"), ..Default::default() };
            let line = command_line(&on).unwrap();
            let env: Vec<String> = a.env(&on).into_iter().map(|(n, v)| format!("{n}={v}")).collect();
            for m in vendor {
                assert!(!line.contains(&format!("'{m}'")) && !line.contains(&format!(" {m} ")) && env.iter().all(|e| !e.ends_with(&format!("={m}"))), "{}: {line}", a.id());
            }
            assert!(line.contains("qwen3:8b") || env.iter().any(|e| e.ends_with("=qwen3:8b")), "{}: {line}", a.id());
            let off = Launch { inference: None, home: None, ..on };
            assert!(command_line(&off).unwrap().contains(vendor[0]), "{}", a.id());
        }
    }

    /// An ordinary launch keeps its line: no `env -i`, no home (the golden
    /// record holds each line whole)
    #[test]
    fn a_launch_without_an_endpoint_keeps_its_line() {
        for a in adapters().filter(|a| !a.envelope().inference.is_empty()) {
            let (settings, mcp) = a.file_names(false, true);
            let l = Launch { profile: a.id(), exe: "/x/mcr", settings, mcp, home: Some("/h/e"), ..Default::default() };
            let line = command_line(&l).unwrap();
            assert!(!line.contains("env -i") && !line.contains("/h/e") && !line.contains("--setting-sources"), "{}: {line}", a.id());
            assert!(a.env(&l).iter().all(|(_, v)| !v.contains("/h/e")), "{}", a.id());
        }
    }

    #[test]
    fn claude_enter_needs_the_paste_in_a_bottom_frame() {
        let rule = "─".repeat(80);
        let frame = |body: &str| format!("{rule}\n❯ {body}\n{rule}\nmode\n");
        assert!(claude_paste_visible(&frame("run the\n  tests"), "run the tests"));
        assert!(claude_paste_visible(&frame("[Pasted text #2 +12 lines]"), &"check\n".repeat(12)));
        assert!(claude_paste_visible(&frame("[Pasted text #2 +1 line]"), &format!("{}\nend", "word ".repeat(200))));
        for body in ["", "another draft", "1. Yes", "[Pasted text #x]", "[Pasted text #1] extra"] {
            assert!(!claude_paste_visible(&frame(body), "run the tests"), "{body}");
        }
        // The sent words prove the box themselves: a numbered task is no menu, a long line has many rows
        assert!(claude_paste_visible(&frame("1. Fix the test\n  2. Run it"), "1. Fix the test\n2. Run it"));
        assert!(!claude_paste_visible(&frame("1. Yes\n  2. No"), "1. Fix the test"));
        let long = "word ".repeat(150);
        let wrapped = vec!["word ".repeat(15); 10].join("\n  ");
        assert!(claude_paste_visible(&frame(&wrapped), long.trim()));
        assert!(!claude_paste_visible(&frame(&wrapped), &format!("{long}more")));
        // The list Claude Code opens under a slash command, which starts with that command
        let listed = |body: &str, below: &str| format!("{rule}\n❯ {body}\n{rule}\n{below}\n");
        let list = "  /compact   Clear the history but keep a summary\n  /config    Open the settings\n  /cost      Show the cost\n  /context   Show the context";
        assert!(claude_paste_visible(&listed("/compact", list), "/compact"));
        // Another command first, a list under ordinary words, or a choice below: nothing proves the Enter
        assert!(!claude_paste_visible(&listed("/co", list), "/co"));
        assert!(!claude_paste_visible(&listed("run", list), "run"));
        assert!(!claude_paste_visible(&listed("/compact", &format!("{list}\n❯ 1. Yes")), "/compact"));
        assert!(!claude_paste_visible(&listed("run", " one\n two\n three"), "run"));
        assert!(!claude_paste_visible(&format!("{}❯ 1. Yes\n", frame("run")), "run"));
        assert!(!claude_paste_visible("❯ run", "run"));
    }

    #[test]
    fn claudes_input_box_is_proved_by_its_frame_at_the_bottom_and_by_nothing_else() {
        let rule = "\u{2500}".repeat(80);
        let named = |name: &str| format!("{} {name} \u{2500}", "\u{2500}".repeat(76 - name.chars().count()));
        let mode = "  \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)";
        let idle = |upper: &str| format!("(text)\n\u{273b} Brewed for 34s \u{b7} done 4:37 PM\n\n                                        \u{2714} Update installed \u{b7} /restart to apply\n{upper}\n\u{276f}\n{rule}\n{mode}\n");
        // As recorded from three idle sessions on 2026-11-19: with and without a name in the upper rule
        for upper in [rule.clone(), named("EVSE fix"), named("TEOB Rust Workspace")] {
            assert!(claude_input_box(&idle(&upper)), "{upper}");
            assert!(Claude.input_box(&idle(&upper)));
        }
        // A name a session chose cannot make a box where there is none, or hide one
        assert!(claude_input_box(&idle(&named("\u{276f} 1. Yes"))));
        // Text in the box, or a suggestion drawn in it: not an empty box
        assert!(!claude_input_box(&idle(&rule).replace("\n\u{276f}\n", "\n\u{276f} half a line\n")));
        // A menu: its choice carries the same mark
        let menu = format!("(text)\n{rule}\n Bash command\n   cargo test\n Do you want to proceed?\n \u{276f} 1. Yes\n   2. No\n\n Esc to cancel\n");
        assert!(!claude_input_box(&menu));
        // Output that draws a box, with a menu under it
        assert!(!claude_input_box(&format!("{rule}\n\u{276f}\n{rule}\n{menu}")));
        // Output that draws a box, with more than the mode line under it
        assert!(!claude_input_box(&format!("{rule}\n\u{276f}\n{rule}\n one\n two\n three\n")));
        // No rules, a short rule, another mark, nothing
        assert!(!claude_input_box("\u{276f}\n"));
        assert!(!claude_input_box(&format!("{}\n\u{276f}\n{}\n", "\u{2500}".repeat(5), "\u{2500}".repeat(5))));
        assert!(!claude_input_box(&idle(&rule).replace('\u{276f}', ">")));
        assert!(!claude_input_box(""));
        // Other programs: Codex by its own marks, a shell never
        assert!(Codex.input_box("\u{203a} Ask Codex to do anything\n\n  ? for shortcuts\n") && !Codex.input_box(&idle(&rule)));
        assert!(!Shell.input_box(&idle(&rule)) && !adapter("agy").input_box(&idle(&rule)));
    }

    /// MCR-690: `above` over Claude Code's box with `inside` in it, by the
    /// columns recorded from 2.1.358
    fn claude_below_rows(above: &str, inside: &str) -> String {
        let rule = "\u{2500}".repeat(80);
        format!("{above}\n{rule}\n\u{276f}{inside}\n{rule}\n  \u{23f8} manual mode on\n")
    }

    #[test]
    fn claudes_input_box_below_a_request_is_not_empty() {
        let (rule, dots) = ("\u{2500}".repeat(80), "\u{254c}".repeat(80));
        let turn = "\u{276f} Create a.txt\n\n\u{23fa} Write(a.txt)\n\n";
        let choices = "   1. Yes\n   2. Yes, and switch to accept edits\n   3. No";
        // As recorded between the line that was cleared and the request that takes the keys
        let recorded = format!("{turn}{rule}\n Create file\n a.txt\n\n{dots}\n  1 hi\n{dots}\n\n Do you want to create a.txt?\n{choices}\n\n  You can answer in a moment\n");
        // What a command says cannot look like an entry of the transcript: it is indented
        let forged = format!("{turn}{rule}\n Bash command\n\n{dots}\n \u{23fa} ok\n \u{273b} Brewed for 1s \u{b7} done\n \u{276f} hi\n{dots}\n\n");
        let (label, notice) = ("Waiting for your answer (click) \u{2193}", format!("{:70}ctrl+y to paste deleted text", ""));
        let requests = [
            ("recorded", recorded.clone()),
            ("its choice has the pointer", recorded.replace("   1. Yes", " \u{276f} 1. Yes")),
            ("the operator's text was there a moment ago", recorded.replace("You can answer in a moment", "Send or clear your message to answer \u{b7} ctrl+s to stash")),
            // Each sign alone
            ("the hint", "\u{23fa} ok\n\n  You can answer in a moment\n".into()),
            ("the other hint", "\u{23fa} ok\n\n  Send or clear your message to answer\n".into()),
            ("the question", format!("\u{23fa} ok\n\n Do you want to proceed?\n{choices}\n")),
            ("the rule", format!("\u{23fa} ok\n\n{rule}\n Bash command\n")),
            ("the choices, longer than the screen", format!("  the end of a long plan\n\n{choices}\n")),
            ("the choices with the pointer", "  the end of a long plan\n\n  \u{276f} 1. Yes\n    2. No\n".into()),
            ("the pointer in the first column", "\u{276f} 1. Yes\n  2. No\n\n  You can answer in a moment\n".into()),
            ("the same with no sign but its rule", format!("\u{23fa} ok\n\n{rule}\n Bash command\n\u{276f} 1. Yes\n  2. No\n")),
            ("a command that draws a transcript", forged.clone()),
            ("the same with its choices", format!("{forged} Do you want to proceed?\n{choices}\n")),
            // Fullscreen mode, as recorded from 2.1.357: before the request is drawn, and with the view scrolled up
            ("waiting for permission", format!("{turn}\n\n{notice}\n\n  Waiting for permission\u{2026}")),
            ("the same after a stash", format!("{turn}  Waiting for permission\u{2026}\n  \u{203a} Stashed (auto-restores after submit)")),
            ("a label below an answer's rows", format!("\u{276f} hi\n  The last paragraph.\n{:34}{label}\n{notice}", "")),
            ("a label on a row with a mark", format!("\u{23fa} One is done, now the next.      {label}\n{notice}")),
            ("a label over the middle of a long row", format!("\u{23fa} One is done, and now the next {label} of them all")),
            ("a label on a turn's end line", format!("\u{273b} Brewed for 1s \u{b7} done 4:37 PM {label}")),
            ("a label without room for its key", "\u{23fa} One\n   Waiting for your answer \u{2193}\n  ctrl+y to paste deleted t\u{2026}".into()),
            // By the program's texts, not recorded
            ("a label that names a key", format!("\u{23fa} One   {}", label.replace("click", "ctrl+end"))),
            ("waiting for an answer", format!("{turn}  Waiting for your answer\u{2026}")),
            // Not a request, but one may stand behind it
            ("a panel", format!("{turn}{rule}\n  Settings  Status\n\n  Version: 2.1.358\n\n\n")),
            ("a panel that fills the screen", "  Version: 2.1.358\n\n  \u{2190}/\u{2192} to switch \u{b7} esc to close\n\n\n".into()),
            ("a dialog that fills the screen", "  one\n\n  enter to confirm \u{b7} esc to cancel\n".into()),
        ];
        for (what, above) in requests {
            let empty = claude_below_rows(&above, "");
            assert!(!Claude.input_box(&empty) && !Claude.empty_input_box(&empty), "{what}");
            assert!(claude_box_under_request(&empty), "{what}");
            // Nor are the harness's own words there proof that an Enter would send them
            let typed = claude_below_rows(&above, " run the tests");
            assert!(!claude_paste_visible(&typed, "run the tests"), "{what}");
            assert!(claude_box_under_request(&typed) && Claude.input_box_with_text(&typed), "{what}");
            assert!(!Claude.turn_over(&empty) && !Claude.turn_over(&typed), "{what}");
        }
    }

    /// MCR-690: words that only look like a request, in the transcript, block nothing
    #[test]
    fn claudes_input_box_below_ordinary_output_is_still_empty() {
        let rule = "\u{2500}".repeat(80);
        let done = "\n\u{273b} Brewed for 34s \u{b7} done 4:37 PM\n";
        let quoted = "    Do you want to proceed?\n     \u{276f} 1. Yes\n       2. No\n\n    You can answer in a moment\n    esc to cancel\n";
        let request = format!("{rule}\n Bash command\n\n Do you want to proceed?\n \u{276f} 1. Yes\n   2. No\n\n  You can answer in a moment\n");
        let output = [
            ("a new conversation", " \u{2590}\u{259b}\u{2588}\u{259b}\u{2588}   Claude Code v2.1.358\n\u{259d}\u{259c}\u{2588}\u{2588}\u{2588}\u{2580}  Haiku 5.5\n \u{259d}\u{259d}   \u{259d}\u{259d}   ~/work\n\n".to_string()),
            ("nothing above", String::new()),
            ("a list ends the answer", "\u{23fa} Which one?\n\n  1. Yes\n  2. No\n     1. Not now\n     2. Never\n".into()),
            ("the answer is a list", "\u{23fa} 1. Yes\n  2. No\n".into()),
            ("a question ends the answer", "\u{23fa} I can do both.\n\n  Do you want to proceed?\n".into()),
            ("a quoted request", format!("\u{23fa} It says:\n\n{quoted}")),
            ("a quoted request, and the turn's end", format!("\u{23fa} It says:\n\n{quoted}{done}")),
            ("a real screen in the answer's first column, and the turn's end", format!("{request}{done}")),
            ("an answered request higher up", format!("{request}\n\u{23fa} Bash(ls)\n  \u{23bf} \u{a0}ok\n")),
            ("the operator quoted one", format!("\u{276f} what is this\n{quoted}")),
            ("a list longer than the screen", "  1. one\n  2. two\n  3. three\n".into()),
            ("the hints within an answer's rows", "\u{23fa} Waiting for permission\u{2026}\n\n  I am Waiting for permission\u{2026}\n  Waiting for permission\n     Waiting for permission\u{2026}\n  Waiting for your answer.\n  It says \"Waiting for your answer (click) \u{2193}\" there\n".into()),
            ("an answer that is the hints, and the turn's end", format!("\u{23fa} ok\n\n  Waiting for permission\u{2026}\n  Waiting for your answer (click) \u{2193}\n{done}")),
            ("a running turn", format!("{quoted}\n\u{273d} Baking\u{2026} (12s \u{b7} esc to interrupt)\n")),
        ];
        for (what, above) in output {
            let empty = claude_below_rows(&above, "");
            assert!(Claude.input_box(&empty) && Claude.empty_input_box(&empty), "{what}");
            assert!(claude_paste_visible(&claude_below_rows(&above, " run the tests"), "run the tests"), "{what}");
        }
    }

    #[test]
    fn claudes_input_box_with_text_is_told_apart_from_an_empty_box_and_a_menu() {
        let rule = "\u{2500}".repeat(80);
        let named = format!("{} Lead \u{2500}", "\u{2500}".repeat(72));
        let mode = "  \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)";
        let boxed = |upper: &str, inside: &str| format!("(text)\n\u{273b} Worked for 29s\n{upper}\n{inside}\n{rule}\n{mode}\n");
        // A placed line, one that wrapped, under a named rule
        for (upper, inside) in [
            (rule.as_str(), "\u{276f} Decision mcr148-relaunch: Holds survive a relaunch"),
            (rule.as_str(), "\u{276f} a long line that the terminal\n  wrapped onto a second one"),
            (named.as_str(), "\u{276f}\u{a0}half a line"),
        ] {
            let screen = boxed(upper, inside);
            assert!(Claude.input_box_with_text(&screen), "{screen}");
            assert!(!Claude.input_box(&screen) && !Claude.empty_input_box(&screen));
        }
        // The empty box is not a box with text, and neither is a menu or no box at all
        assert!(!Claude.input_box_with_text(&boxed(&rule, "\u{276f}")));
        let menu = format!("(text)\n{rule}\n Bash command\n   cargo test\n Do you want to proceed?\n \u{276f} 1. Yes\n   2. No\n\n Esc to cancel\n");
        assert!(!Claude.input_box_with_text(&menu));
        assert!(!Claude.input_box_with_text(&boxed(&rule, "\u{276f} 1. Yes\n  2. No")));
        assert!(!Claude.input_box_with_text(&format!("{rule}\n\u{276f} text\n{rule}\n one\n two\n three\n")));
        assert!(!Claude.input_box_with_text("\u{276f} text\n") && !Claude.input_box_with_text(""));
        // Other programs cannot say
        assert!(!Codex.input_box_with_text("\u{203a} some text\n\n  ? for shortcuts\n") && !Shell.input_box_with_text(&boxed(&rule, "\u{276f} x")));
    }

    /// MCR-288: Qwen Code 0.29.2's box, from real screens read through the
    /// harness on 2026-12-04 (the words here are synthetic). Every rule fails
    /// closed: a screen that is not exactly a proved shape says no
    #[test]
    fn qwens_input_box_is_proved_by_its_frame_at_the_bottom_and_by_nothing_else() {
        let rule = "\u{2500}".repeat(80);
        let status = "  \u{279c} my-app \u{b7} git:(main) \u{b7} qwen4-max high \u{b7} 1.0m Context 36.6% used";
        let mode = "  auto-accept edits (shift + tab to cycle)";
        let placeholder = ">   Type your message or @path/to/file";
        let idle = |above: &str, prompt: &str| format!("{above}{rule}\n{prompt}\n{rule}\n{status}\n{mode}\n");
        // (a) idle, empty box: the prompt alone or with exactly a placeholder
        for prompt in [">", placeholder, ">   Type your request, or /usage"] {
            let screen = idle("(text)\n", prompt);
            assert!(Qwen.input_box(&screen) && Qwen.empty_input_box(&screen) && Qwen.at_prompt(&screen), "{prompt}");
            assert!(!Qwen.input_box_with_text(&screen));
        }
        assert!(Qwen.input_box(&idle("", placeholder)));
        // The mode line varies; "Auto mode" was seen too
        assert!(Qwen.input_box(&idle("", placeholder).replace(mode, "  Auto mode (shift + tab to cycle)")));
        // (b) text in the box: the operator's line, or a suggestion drawn
        // there as ghost text — the text alone cannot tell them apart
        for inside in ["> review slice 2", "> run the gates again"] {
            let screen = idle("", inside);
            assert!(!Qwen.input_box(&screen) && !Qwen.empty_input_box(&screen));
            assert!(Qwen.input_box_with_text(&screen) && Qwen.at_prompt(&screen));
        }
        // (c) a turn running: the spinner above changes nothing; the frame at
        // the bottom proves the box, and the steering line is the mode line
        let turning = format!("  \u{2826} (11s \u{b7} esc to cancel)\n{rule}\n{placeholder}\n{rule}\n{status}\n  Enter to steer \u{b7} Ctrl+Q to queue \u{b7} type to add context\n");
        assert!(Qwen.input_box(&turning) && Qwen.empty_input_box(&turning));
        // The survey takes the next keypress while it is up (digits answer
        // it): no input box, in any wording. Its labels are translated, its
        // digit keys are not
        let survey = "  \u{25cf}\u{fe0e} How is Qwen doing this session? (optional)\n\n  1: Good 2: Bad 3: Fine 0: Dismiss\n\n";
        for prompt in [placeholder, "> review slice 2"] {
            let screen = idle(survey, prompt);
            assert!(!Qwen.input_box(&screen) && !Qwen.empty_input_box(&screen) && !Qwen.input_box_with_text(&screen) && !Qwen.at_prompt(&screen));
        }
        // (d) a permission dialog: no box and no rules; an unsent line below
        // it is plain text, not a box
        let dialog = "   Allow execution of: 'grep'?\n\n   \u{203a} 1. Yes, allow once\n     2. Yes, allow always\n     3. No, suggest changes\n\n  \u{280f} Waiting for user confirmation...\n";
        assert!(!Qwen.input_box(dialog) && !Qwen.empty_input_box(dialog) && !Qwen.input_box_with_text(dialog) && !Qwen.at_prompt(dialog));
        let dialog_line = format!("{dialog}review slice 2\n");
        assert!(!Qwen.input_box(&dialog_line) && !Qwen.input_box_with_text(&dialog_line));
        // Anything below the box other than the status and mode lines: no
        assert!(!Qwen.input_box(&format!("{rule}\n{placeholder}\n{rule}\n{status}\n{mode}\n extra\n")));
        assert!(!Qwen.input_box(&format!("{rule}\n{placeholder}\n{rule}\n{mode}\n")));
        assert!(!Qwen.input_box(&format!("{rule}\n{placeholder}\n{rule}\n{status}\n anything else\n")));
        // A rule shorter than the width, a narrow screen, a cut screen
        assert!(!Qwen.input_box(&idle("", placeholder).replace(&rule, &"\u{2500}".repeat(60))));
        let narrow = format!("{}\n>\n{}\n  \u{279c} x\n  y (shift + tab to cycle)\n", "\u{2500}".repeat(15), "\u{2500}".repeat(15));
        assert!(!Qwen.input_box(&narrow));
        let cut: String = idle("", placeholder).lines().map(|l| l.chars().take(40).collect::<String>() + "\n").collect();
        assert!(!Qwen.input_box(&cut));
        // A prompt without rules, another agent's mark, an empty screen
        assert!(!Qwen.input_box(">\n") && !Qwen.input_box(placeholder));
        assert!(!Qwen.input_box(&idle("", placeholder).replace('>', "\u{276f}")));
        assert!(!Qwen.input_box("") && !Qwen.input_box_with_text(""));
        // Other adapters are unchanged: Claude by its own mark, Codex by its
        // own, a shell and the optional terminals never
        let claude_box = format!("{rule}\n\u{276f}\n{rule}\n{mode}\n");
        assert!(Claude.input_box(&claude_box) && !Qwen.input_box(&claude_box));
        assert!(!Claude.input_box(&idle("", placeholder)) && !Codex.input_box(&idle("", placeholder)));
        assert!(!Shell.input_box(&idle("", placeholder)) && !Shell.empty_input_box(&idle("", placeholder)) && !Shell.shows_empty_input_box());
        for p in ["agy", "opencode", "pi"] {
            let a = adapter(p);
            assert!(!a.input_box(&idle("", placeholder)) && !a.empty_input_box(&idle("", placeholder)) && !a.shows_empty_input_box() && !a.at_prompt(&idle("", placeholder)), "{p}");
        }
        // Qwen's hooks report from the start, as Claude Code's: no screen is
        // read for tasks or notices. shows_empty_input_box stays false: the
        // empty-box proof is often defeated (the survey line up for hours, a
        // suggestion in the box), so `answered` must clear the draft a digit
        // key made answering a prompt, not leave it to check_drafts
        assert!(!Qwen.sees_prompt() && !Qwen.shows_empty_input_box());
    }

    /// MCR-287 slice 4: synthetic telemetry lines with the keys 0.29.2 writes
    fn qsub_resp(id: &str, name: &str, at: &str) -> String {
        format!("{{\"type\":\"system\",\"subtype\":\"ui_telemetry\",\"timestamp\":\"{at}\",\"systemPayload\":{{\"uiEvent\":{{\"event.name\":\"qwen-code.api_response\",\"subagent_id\":\"{id}\",\"subagent_name\":\"{name}\",\"subagent_type\":\"{name}\",\"model\":\"qwen4-max\",\"response_text\":\"words never kept\"}}}}}}\n")
    }
    fn qsub_end(id: Option<&str>, name: &str, status: &str, at: &str) -> String {
        let idfield = id.map(|i| format!(",\"subagent_id\":\"{i}\"")).unwrap_or_default();
        format!("{{\"type\":\"system\",\"subtype\":\"ui_telemetry\",\"timestamp\":\"{at}\",\"systemPayload\":{{\"uiEvent\":{{\"event.name\":\"qwen-code.subagent_execution\",\"subagent_name\":\"{name}\",\"status\":\"{status}\"{idfield},\"result\":\"words never kept\",\"execution_summary\":\"words never kept\",\"terminate_reason\":\"words never kept\"}}}}}}\n")
    }

    #[test]
    fn qwen_subagents_come_from_the_chat_telemetry_by_id() {
        // A running run, a finished one and a failed one (end records carrying
        // the run's id); two runs share the name and stay apart by id
        let tail = format!("{}{}{}{}{}{}",
            qsub_resp("run-1", "worker", "2026-12-04T12:00:00Z"),
            qsub_resp("run-1", "worker", "2026-12-04T12:01:00Z"),
            qsub_end(Some("run-1"), "worker", "completed", "2026-12-04T12:02:00Z"),
            qsub_resp("run-2", "worker", "2026-12-04T12:03:00Z"),
            qsub_end(Some("run-2"), "worker", "failed", "2026-12-04T12:04:00Z"),
            qsub_resp("run-3", "other", "2026-12-04T12:05:00Z"));
        let list = qwen_subagents_in(&tail, 0);
        assert_eq!(list.len(), 3);
        // Newest first
        assert_eq!(list.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["run-3", "run-2", "run-1"]);
        assert!(!list[0].finished && list[1].finished && list[2].finished);
        assert_eq!((list[2].description.as_str(), list[2].agent_type.as_str(), list[2].model.as_str()), ("worker", "worker", "qwen4-max"));
        assert_eq!(list[2].started, qwen_record_ms("2026-12-04T12:00:00Z"));
        assert_eq!(list[2].last_activity, qwen_record_ms("2026-12-04T12:02:00Z"));
        // No text field reaches the result
        let kept = serde_json::to_string(&list).unwrap();
        assert!(!kept.contains("words never kept"), "{kept}");
        // At most MAX_SUBAGENTS, the newest kept
        let many: String = (0..25).map(|i| qsub_resp(&format!("r{i:02}"), "worker", &format!("2026-12-04T12:{i:02}:00Z"))).collect();
        let capped = qwen_subagents_in(&many, 0);
        assert_eq!(capped.len(), 20);
        assert_eq!(capped[0].id, "r24");
    }

    #[test]
    fn qwen_subagent_ends_without_an_id_never_guess() {
        // 0.29.2's execution events carry no id (and reach no chat file): a
        // name alone never marks a run finished, even the only run of that
        // name; two runs sharing a name both stay running
        let one = format!("{}{}", qsub_resp("run-1", "worker", "2026-12-04T12:00:00Z"), qsub_end(None, "worker", "completed", "2026-12-04T12:01:00Z"));
        let list = qwen_subagents_in(&one, 0);
        assert_eq!(list.len(), 1);
        assert!(!list[0].finished, "a name-only end is a guess");
        let two = format!("{}{}{}{}", qsub_resp("run-1", "worker", "2026-12-04T12:00:00Z"), qsub_resp("run-2", "worker", "2026-12-04T12:01:00Z"), qsub_end(None, "worker", "completed", "2026-12-04T12:02:00Z"), qsub_end(None, "worker", "failed", "2026-12-04T12:03:00Z"));
        assert!(qwen_subagents_in(&two, 0).iter().all(|s| !s.finished));
        // An end for an id the tail never saw names nothing
        let unknown = format!("{}{}", qsub_resp("run-1", "worker", "2026-12-04T12:00:00Z"), qsub_end(Some("run-gone"), "worker", "completed", "2026-12-04T12:01:00Z"));
        let list = qwen_subagents_in(&unknown, 0);
        assert_eq!(list.len(), 1);
        assert!(!list[0].finished);
    }

    #[test]
    fn qwen_subagents_older_than_since_are_not_listed() {
        let since = qwen_record_ms("2026-12-04T12:00:00Z");
        let tail = format!("{}{}", qsub_resp("old", "worker", "2026-12-04T11:00:00Z"), qsub_resp("new", "worker", "2026-12-04T12:00:00Z"));
        let list = qwen_subagents_in(&tail, since);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "new");
        // A main-chain response (no subagent_id), other events, an empty tail: nothing
        let main = "{\"type\":\"system\",\"subtype\":\"ui_telemetry\",\"timestamp\":\"2026-12-04T12:00:00Z\",\"systemPayload\":{\"uiEvent\":{\"event.name\":\"qwen-code.api_response\",\"model\":\"m\"}}}\n";
        assert!(qwen_subagents_in(main, 0).is_empty());
        assert!(qwen_subagents_in("{\"type\":\"assistant\",\"message\":{\"parts\":[{\"text\":\"api_response subagent_execution\"}]}}\n", 0).is_empty());
        assert!(qwen_subagents_in("", 0).is_empty());
    }

    /// MCR-287 slice 4: the lookup reads only the session's own chat, confined
    /// to the real `~/.qwen/projects`, and at most a bounded tail of it
    #[cfg(unix)]
    #[test]
    fn qwen_subagents_read_only_the_session_own_chat_tail() {
        let home = std::env::temp_dir().join(format!("amcr-qwen-subs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let chats = home.join(".qwen/projects/-w-app/chats");
        std::fs::create_dir_all(&chats).unwrap();
        let path = chats.join("3b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl");
        std::fs::write(&path, qsub_resp("run-1", "worker", "2026-12-04T12:00:00Z")).unwrap();
        let own = Some("3b8c9630-d8ae-4b6f-a765-44266a0929e0");
        assert_eq!(Qwen.subagents(&home, Some(path.to_str().unwrap()), own, 0).len(), 1);
        assert!(Qwen.subagents(&home, None, own, 0).is_empty());
        // MCR-285 review 18019, 7: only the session's own conversation, at
        // exactly <project>/chats/<id>.jsonl. Not without a known
        // conversation, not a sibling chat of the same folder, not a chat
        // nested deeper under the project (a memory archive)
        assert!(Qwen.subagents(&home, Some(path.to_str().unwrap()), None, 0).is_empty());
        let sibling = chats.join("8b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl");
        std::fs::write(&sibling, qsub_resp("run-b", "worker", "2026-12-04T12:00:00Z")).unwrap();
        assert!(Qwen.subagents(&home, Some(sibling.to_str().unwrap()), own, 0).is_empty());
        assert_eq!(Qwen.subagents(&home, Some(sibling.to_str().unwrap()), Some("8b8c9630-d8ae-4b6f-a765-44266a0929e0"), 0)[0].id, "run-b");
        let archive = home.join(".qwen/projects/-w-app/memory/archive/chats");
        std::fs::create_dir_all(&archive).unwrap();
        let archived = archive.join("3b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl");
        std::fs::write(&archived, qsub_resp("run-x", "worker", "2026-12-04T12:00:00Z")).unwrap();
        assert!(Qwen.subagents(&home, Some(archived.to_str().unwrap()), own, 0).is_empty());
        // Outside the agent's folder, a name qwen_conversation refuses, a deeper file
        assert!(Qwen.subagents(&home, Some("/elsewhere/3b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl"), None, 0).is_empty());
        std::fs::write(chats.join("notes.jsonl"), qsub_resp("run-x", "worker", "2026-12-04T12:00:00Z")).unwrap();
        assert!(Qwen.subagents(&home, Some(chats.join("notes.jsonl").to_str().unwrap()), None, 0).is_empty());
        let deep = chats.join("subagents/3b8c9630-d8ae-4b6f-a765-44266a0929e0");
        std::fs::create_dir_all(&deep).unwrap();
        let deep_file = deep.join("4b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl");
        std::fs::write(&deep_file, qsub_resp("run-x", "worker", "2026-12-04T12:00:00Z")).unwrap();
        assert!(Qwen.subagents(&home, Some(deep_file.to_str().unwrap()), None, 0).is_empty());
        // A link out of the folder leads nowhere
        let target = home.join("elsewhere.jsonl");
        std::fs::write(&target, qsub_resp("run-x", "worker", "2026-12-04T12:00:00Z")).unwrap();
        let link = chats.join("5b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(Qwen.subagents(&home, Some(link.to_str().unwrap()), None, 0).is_empty());
        // A file larger than the tail: the read stays bounded — a run whose
        // lines all lie before the tail is not seen, the late one is
        let filler = format!("{{\"type\":\"system\",\"subtype\":\"ui_telemetry\",\"padding\":\"{}\"}}\n", "x".repeat(999));
        let big = chats.join("6b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl");
        let mut content = qsub_resp("run-early", "worker", "2026-12-04T11:00:00Z");
        while content.len() < 2 * 1024 * 1024 {
            content.push_str(&filler);
        }
        content.push_str(&qsub_resp("run-late", "worker", "2026-12-04T12:00:00Z"));
        std::fs::write(&big, content).unwrap();
        let list = Qwen.subagents(&home, Some(big.to_str().unwrap()), Some("6b8c9630-d8ae-4b6f-a765-44266a0929e0"), 0);
        assert_eq!(list.len(), 1, "the early run lies before the tail");
        assert_eq!(list[0].id, "run-late");
        // A start before the tail with later lines: listed, started is the
        // first line the tail holds, not the true start
        let big2 = chats.join("7b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl");
        let mut content2 = qsub_resp("run-long", "worker", "2026-12-04T10:00:00Z");
        while content2.len() < 2 * 1024 * 1024 {
            content2.push_str(&filler);
        }
        content2.push_str(&qsub_resp("run-long", "worker", "2026-12-04T12:00:00Z"));
        std::fs::write(&big2, content2).unwrap();
        let list2 = Qwen.subagents(&home, Some(big2.to_str().unwrap()), Some("7b8c9630-d8ae-4b6f-a765-44266a0929e0"), 0);
        assert_eq!(list2.len(), 1);
        assert_eq!(list2[0].started, qwen_record_ms("2026-12-04T12:00:00Z"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn transcript_summary_takes_title_role_and_tags_from_the_head() {
        let dir = std::env::temp_dir().join(format!("mcr-summary-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let claude = dir.join("c.jsonl");
        std::fs::write(&claude, concat!(
            "{\"type\":\"user\",\"message\":{\"content\":\"<command-name>x</command-name>\"}}\n",
            "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"Fix   the login bug\"}]}}\n",
            "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\",\"name\":\"Edit\",\"input\":{\"file_path\":\"src/a.rs\"}}]}}\n",
        )).unwrap();
        let s = transcript_summary(&claude, Records::Claude);
        assert_eq!(s.title.as_deref(), Some("Fix the login bug"), "markup is skipped, spaces collapse");
        assert_eq!(s.role.as_deref(), Some("Backend"));
        assert_eq!(s.tags, vec!["Rust".to_string()]);
        let codex = dir.join("x.jsonl");
        std::fs::write(&codex, "{\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"Write the docs\"}}\n").unwrap();
        let s = transcript_summary(&codex, Records::Codex);
        assert_eq!((s.title.as_deref(), s.role, s.tags.len()), (Some("Write the docs"), None, 0));
        assert!(transcript_summary(&dir.join("missing.jsonl"), Records::Claude).title.is_none());
        // Qwen Code (MCR-287): the title is the person's first text part; a
        // thought part is the model's reasoning, never the title. Words are synthetic
        let qwen = dir.join("q.jsonl");
        std::fs::write(&qwen, concat!(
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"parts\":[{\"text\":\"reasoning only\",\"thought\":true}]}}\n",
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"parts\":[{\"text\":\"Fix   the login bug\"}]}}\n",
            "{\"type\":\"assistant\",\"message\":{\"role\":\"model\",\"parts\":[{\"functionCall\":{\"name\":\"edit\",\"args\":{\"file_path\":\"src/a.rs\"},\"id\":\"c1\"}}]}}\n",
        )).unwrap();
        let s = transcript_summary(&qwen, Records::Qwen);
        assert_eq!(s.title.as_deref(), Some("Fix the login bug"));
        assert_eq!(s.role.as_deref(), Some("Backend"));
        assert_eq!(s.tags, vec!["Rust".to_string()]);
        // MCR-285 review 18019, 8: a notification Qwen records as a `user`
        // record with `provenance: system` is never the title
        let noticed = dir.join("n.jsonl");
        std::fs::write(&noticed, concat!(
            "{\"type\":\"user\",\"provenance\":\"system\",\"message\":{\"role\":\"user\",\"parts\":[{\"text\":\"Background work completed\"}]}}\n",
            "{\"type\":\"user\",\"provenance\":\"real_user\",\"message\":{\"role\":\"user\",\"parts\":[{\"text\":\"Fix the login bug\"}]}}\n",
        )).unwrap();
        assert_eq!(transcript_summary(&noticed, Records::Qwen).title.as_deref(), Some("Fix the login bug"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_profile_has_an_adapter_and_only_agents_take_prompts() {
        for p in profiles() {
            assert_eq!(adapter(p.id).id(), p.id);
        }
        assert_eq!(adapter("something new").id(), "shell", "an unknown profile is never typed into as an agent");
        assert!(adapter("claude").is_agent() && adapter("codex").is_agent() && adapter("antigravity").is_agent() && !adapter("shell").is_agent());
        // Claude reports through hooks from the start; Codex only once a turn has ended
        assert!(adapter("claude").reports_from_start() && !adapter("claude").silent_until_first_turn());
        assert!(adapter("codex").silent_until_first_turn() && !adapter("codex").reports_from_start());
        assert!(adapter("codex").at_prompt("\u{203a} Explain this codebase\n\n  ? for shortcuts"));
        assert!(!adapter("codex").at_prompt("Do you trust the files in this folder?"));
        assert!(matches!(adapter("claude").interrupt_in("idle"), Interrupt::Key("\x1b")));
        assert!(matches!(adapter("codex").interrupt_in("idle"), Interrupt::Signal("INT")));
    }

    #[test]
    fn a_new_codex_conversation_is_told_from_one_opened_from_the_command_center() {
        // MCR-179 review 17342 (1): before Codex reports its conversation, the
        // harness types into it only on positive proof that it is a new one
        let codex = Codex;
        let banner = "  >_ OpenAI Codex (v0.172.0)\n     ~/work/infra/wt/infra-253-skills\n\n";
        let fresh = format!("{banner}\u{203a} Ask Codex to do anything\n  GPT-6.2-Sol high \u{b7} ~/work/infra/wt/infra-253-skills\n  \u{2190} for agents \u{b7} ? for shortcuts\n");
        assert!(codex.fresh_conversation(&fresh, "~/work/infra/wt/infra-253-skills"));
        // Another folder on the line under the box: not this session's conversation
        assert!(!codex.fresh_conversation(&fresh, "~/work/infra/wt/infra-252-skills"));
        // The task of 26 Nov as mcr:45bb49adeb2b showed it: its history, its folder and its title
        let opened = "\u{203a} resume\n    1733\n\u{2022} Ran git status --porcelain\n  \u{2514} (no output)\n\n\u{25a0} Conversation interrupted\n\n\u{203a} Ask Codex to do anything\n\n  GPT-6.2-Sol high \u{b7} ~/work/teob-cc/teob-rust \u{b7} Validate CORE-850 round 2 at the exact commit 3a0e726 (loca\u{2026}\n  \u{2190} for agents \u{b7} ? for shortcuts\n";
        assert!(!codex.fresh_conversation(opened, "~/work/teob-cc/teob-rust"));
        // The same task with its history scrolled away still names itself on that line
        let titled = format!("{banner}\u{203a} Ask Codex to do anything\n  GPT-6.2-Sol high \u{b7} ~/work/infra/wt/infra-253-skills \u{b7} Validate INFRA-253\n  ? for shortcuts\n");
        assert!(!codex.fresh_conversation(&titled, "~/work/infra/wt/infra-253-skills"));
        // Something said already, or a menu on screen, or no banner: no proof
        let said = format!("{banner}\u{2022} Explored\n\u{203a} Ask Codex to do anything\n  GPT-6.2-Sol high \u{b7} ~/work/infra/wt/infra-253-skills\n  ? for shortcuts\n");
        assert!(!codex.fresh_conversation(&said, "~/work/infra/wt/infra-253-skills"));
        let menu = "\u{203a} 1. Trust and continue\n  2. Back to Agent Command Center\n  ? for shortcuts\n";
        assert!(!codex.fresh_conversation(menu, "~/work/infra/wt/infra-253-skills"));
        assert!(!Claude.fresh_conversation(&fresh, "~/work/infra/wt/infra-253-skills"));
    }

    #[test]
    fn codexs_empty_input_box_is_proved_by_its_faint_placeholder_on_the_marked_screen() {
        // MCR-355: codex-cli 0.174 as recorded on 10 Dec, rows 4-8 of a 10x100 screen.
        // The mark bold, the placeholder faint (SGR 2), the model and folder in colour
        let codex = adapter("codex");
        assert!(codex.shows_empty_input_box() && codex.faint_placeholder());
        assert!(!Claude.faint_placeholder() && !Qwen.faint_placeholder() && !Shell.faint_placeholder());
        let rule = "\u{2500}".repeat(100);
        let hint = "\x1b[8;3H\x1b[1m\x1b[39;49m\u{2190}\x1b[22m for agents \u{b7} \x1b[1m?\x1b[22m for shortcuts";
        let frame = |boxed: &str, hint: &str| {
            let bytes = format!(
                "\x1b[2J\x1b[1;1H\x1b[1m\u{2022}\x1b[22m Done.\x1b[4;1H\x1b[38;2;128;128;128;49m{rule}\x1b[5;1H\x1b[1m\x1b[39;49m\u{203a}\x1b[22m {boxed}\x1b[0m\x1b[6;1H\x1b[38;2;128;128;128;49m{rule}\x1b[7;1H\x1b[39;49m  \x1b[38;2;246;226;183;49mGPT-6.2-Astra high\x1b[39;49m \u{b7} \x1b[38;2;171;223;167;49m~/work/repo\x1b[0m{hint}\x1b[0m"
            );
            (crate::harness::screen_text(bytes.as_bytes(), 10, 100, 60), crate::harness::screen_text_marked(bytes.as_bytes(), 10, 100, 60))
        };
        let faint = |n: usize| crate::harness::FAINT_CELL.to_string().repeat(n);
        // The placeholder (or another suggestion) alone: empty, read on the marked screen only
        for suggestion in ["Ask Codex to do anything", "Explain this codebase"] {
            let (plain, marked) = frame(&format!("\x1b[2m{suggestion}"), hint);
            assert!(plain.contains(suggestion) && marked.contains(&format!("\u{203a} {}\n", faint(suggestion.len()))), "{marked}");
            assert!(codex.input_box(&marked) && codex.empty_input_box(&marked), "{marked}");
            assert!(!codex.empty_input_box(&plain));
        }
        // The older layout (0.172): a blank line where the rule is
        let older = format!("\u{203a} {}\n\n  GPT-6.2-Sol high \u{b7} ~/work/repo\n  \u{2190} for agents \u{b7} ? for shortcuts\n", faint(24));
        assert!(codex.empty_input_box(&older));
        // Review r2: the frame alone proves nothing. Without the placeholder, a draft that fills the box
        // and pushes the footer off the screen can draw its own rows where the frame stands
        assert!(!codex.empty_input_box(&older.replace(&faint(24), "")));
        assert!(!codex.empty_input_box("\u{203a}\n\n  a \u{b7} b\n  ? for shortcuts\n"));
        // Text of the operator's beside a faint suggestion, or the mark that only a faint cell may make
        let (_, marked) = frame("\x1b[0mfix \x1b[2mthe tests", hint);
        assert!(marked.contains(&faint(9)) && !codex.empty_input_box(&marked), "{marked}");
        let (_, marked) = frame("\x1b[0m\u{e000}\u{e000}", hint);
        assert!(!marked.contains(crate::harness::FAINT_CELL) && !codex.empty_input_box(&marked), "{marked}");
        // Text that is the operator's is never faint: typed, recalled, a pasted block
        for text in ["\x1b[0mhello", "\x1b[0mreview slice 2", "\x1b[38;5;6;49m[Pasted Content 3000 chars]"] {
            // Codex hides the hint while the box holds text; with it or without, no proof
            for h in [hint, ""] {
                let (_, marked) = frame(text, h);
                assert!(!codex.empty_input_box(&marked), "{marked}");
            }
        }
        // The frame's own guards (review r3, P2): each screen below carries the faint placeholder after
        // the mark, so only the frame can refuse it. First the frame whole, at the very top of the screen
        let r = "\u{2500}".repeat(40);
        let ph = format!("\u{203a} {}", faint(24));
        let status = "  GPT-6.2 high \u{b7} ~/work/repo";
        assert!(codex.empty_input_box(&format!("{ph}\n{r}\n{status}\n  ? for shortcuts\n")));
        assert!(codex.empty_input_box(&format!("{ph}\n\n{r}\n{status}\n  ? for shortcuts\n")));
        // A line between the mark and the rule; three gap lines; none; a frame cut short; nothing
        assert!(!codex.empty_input_box(&format!("{ph}\n  second line\n{r}\n{status}\n  ? for shortcuts\n")));
        assert!(!codex.empty_input_box(&format!("{ph}\n\n{r}\n\n{status}\n  ? for shortcuts\n")));
        assert!(!codex.empty_input_box(&format!("{ph}\n{status}\n  ? for shortcuts\n")));
        assert!(!codex.empty_input_box(&format!("{ph}\n")) && !codex.empty_input_box(&format!("{ph}\n{r}\n{status}\n")));
        assert!(!codex.empty_input_box(&format!("{r}\n{status}\n  ? for shortcuts\n")) && !codex.empty_input_box(""));
        // No status line: a menu's second choice, an overlay, a draft's second line in its place
        assert!(!codex.empty_input_box(&format!("{ph}\n{r}\n  2. Back to Agent Command Center\n  ? for shortcuts\n")));
        assert!(!codex.empty_input_box(&format!("{ph}\n{r}\n  second line\n  ? for shortcuts\n")));
        assert!(!codex.empty_input_box(&format!("{ph}\n{r}\n{status}\n  /  for commands     !  for shell commands\n  esc again to edit previous message\n")));
        // Review r1, P1: a folder or a title that says "for shortcuts" is no hint (the hint hidden, as
        // Codex hides it while the box holds text), and the hint is matched from its start
        for title in ["~/work/for shortcuts", "~/work/repo \u{b7} ? for shortcuts", "~/work/repo \u{b7} \u{2190} for agents \u{b7} ? for shortcuts"] {
            assert!(!codex.empty_input_box(&format!("{ph}\n{r}\n  GPT-6.2 high \u{b7} {title}\n")), "{title}");
            assert!(!codex.empty_input_box(&format!("{ph}\n  second line\n{r}\n  GPT-6.2 high \u{b7} {title}\n")), "{title}");
        }
        assert!(!codex.empty_input_box(&format!("{ph}\n{r}\n{status}\n  press ? for shortcuts\n")));
        assert!(codex.empty_input_box(&format!("{ph}\n{r}\n{status}\n  \u{2190} for agents \u{b7} ? for shortcuts      \u{26a0} 2 warnings \u{b7} f2 to view\n")));
        // A menu choice that carries the mark itself
        assert!(!codex.empty_input_box(&format!("\u{203a} 1. Trust and continue\n{r}\n{status}\n  ? for shortcuts\n")));
    }

    #[test]
    fn a_prompt_is_recognised_from_the_title_and_the_screen() {
        let codex = adapter("codex");
        assert_eq!(codex.title_asks("[ ! ] Action Required | teob-ai"), Some(true));
        assert_eq!(codex.title_asks("[ . ] Action Required | teob-ai"), Some(true));
        // As recorded on 2026-11-18: the conversation's title stands between the words and the folder
        assert_eq!(codex.title_asks("[ ! ] Action Required | Run ls and touch probe.txt | folder"), Some(true));
        assert_eq!(codex.title_asks("\u{280f} Run ls and touch probe.txt | folder"), Some(false));
        assert_eq!(codex.title_asks("\u{2807} Memory answer grounding | teob-ai"), Some(false));
        // A conversation's own title may hold the words
        assert_eq!(codex.title_asks("Action Required review | teob-ai"), Some(false));
        assert_eq!(codex.title_asks("Review of Action Required"), Some(false));
        assert_eq!(codex.title_asks("Action Required"), Some(true));
        // What Codex announces to its terminal: an approval by its form, never by a word in a last message
        assert!(codex.announces_approval("Approval requested: git push") && codex.announces_approval("Approval requested by reviewer"));
        assert!(!codex.announces_approval("Done. The change is approved and merged.") && !codex.announces_approval("Agent turn complete"));
        assert!(adapter("antigravity").announces_approval("Needs your approval"));
        // Claude Code's title says nothing about prompts: its hooks do
        assert_eq!(adapter("claude").title_asks("\u{2733} Action Required"), None);
        assert_eq!(adapter("shell").title_asks("Action Required"), None);

        let screen = "\u{2022} I will rebase first.\n\n  Would you like to run the following command?\n\n  Reason: the branch is behind\n\n  $ git rebase origin/main\n\n\u{203a} 1. Yes, proceed (y)\n  2. Yes, and don't ask again for commands that start with `git rebase` (p)\n  3. No, and tell Codex what to do differently (esc)\n";
        assert_eq!(codex.question(screen).as_deref(), Some("Would you like to run the following command? Reason: the branch is behind $ git rebase origin/main"));
        // Network access, and dialogs known only by their footer (0.177.4, MCR-187)
        assert_eq!(codex.question("  Do you want to approve network access to \"example.com\"?\n\n  Reason: network request blocked\n\n\u{203a} 1. Yes, just this once (y)\n").as_deref(), Some("Do you want to approve network access to \"example.com\"? Reason: network request blocked"));
        for footer in ["Press enter to confirm or esc to cancel", "Press enter to confirm or esc to cancel or o to open thread", "enter to submit | esc to cancel", "enter to submit | f6 to decline | esc to cancel"] {
            assert_eq!(codex.question(&format!("  print(41)\n\n\u{203a} 1. Yes\n  2. No\n\n  {footer}\n\n")).as_deref(), Some("Codex waits for your answer"), "{footer}");
            assert_eq!(codex.question(&format!("\u{2022} It ends in:\n  {footer}\n\n\u{203a} Explain this codebase\n\n  ? for shortcuts")), None, "quoted above the input box");
            assert_eq!(codex.question(&format!("\u{203a} Explain this codebase\n\n  ? for shortcuts\n\n  {footer}\n")), None, "below the input box: {footer}");
        }
        // Not an open question, nor a menu the person opened
        for footer in ["enter submit   \u{2303}] skip   \u{21e7}\u{2192} main prompt", "Press enter to confirm or esc to go back"] {
            assert_eq!(codex.question(&format!("  Second\n\n  \u{203a} 1. Yes\n    2. No\n\n  {footer}\n")), None, "{footer}");
        }
        // Words the agent only quoted, with no answers under them, are not a prompt
        assert_eq!(codex.question("\u{2022} Earlier I asked: Would you like to run the following command?\n\n\u{203a} Explain this codebase\n\n  ? for shortcuts"), None);
        assert_eq!(codex.question("  Would you like to run the following command?\n  $ ls\n"), None);
        assert_eq!(codex.question("\u{203a} Explain this codebase\n\n  ? for shortcuts"), None);
        // The folder question at start, in the newer and the older wording
        assert_eq!(codex.question("  Trust this folder? Codex can read, edit, and run files here.\n\n  Yes, continue\n  No, quit\n").as_deref(), Some("Trust this folder? Codex can read, edit, and run files here."));
        assert_eq!(codex.question("Do you trust the contents of this directory?\n\n\u{203a} 1. Yes, continue\n  2. No, quit").as_deref(), Some("Do you trust the contents of this directory?"));
        // As seen on 2026-11-18 (codex-cli 0.170): numbered answers
        // Its second answer opens the Agent command center, where Enter opens another
        // task in this terminal (MCR-179): the question says so
        let note = format!("{COMMAND_CENTER_NOTE} Trust this folder? Codex can read, edit, and run files here.");
        assert_eq!(codex.question("  Trust this folder? Codex can read, edit, and run files here.\n\n\u{203a} 1. Trust and continue\n  2. Back to Agent Command Center\n").as_deref(), Some(note.as_str()));
        // As mcr:45bb49adeb2b showed it on 2026-11-26 (codex-cli 0.172), in a worktree of an untrusted repository
        let worktree = "  Folder access\n  /Users/x/work/infra/wt/infra-253-skills\n\n  Note: You\u{2019}re in a subdirectory of a Git project. Trusting will apply to the repository root:\n  /Users/x/work/infra/infra-skills\n\n  Trust this folder? Codex can read, edit, and run files here, subject to your permission settings. Folder settings can run code\n  automatically, even without a model request. Continue only if you trust these files. Your trust decision will be saved.\n\n\u{203a} 1. Trust and continue\n  2. Back to Agent Command Center\n\n  enter continue \u{b7} esc back\n";
        let asked = codex.question(worktree).unwrap();
        assert!(asked.starts_with(COMMAND_CENTER_NOTE) && asked.contains("Trust this folder? Codex can read, edit, and run files here, subject to"), "{asked}");
        // A notification shows 200 characters of "Seen in its terminal: <question>" (`notify_user`): the whole note fits (review 17342, 6)
        let shown: String = format!("Seen in its terminal: {asked}").chars().take(200).collect();
        assert!(shown.contains(COMMAND_CENTER_NOTE), "{shown}");
        assert_eq!(codex.question("\u{2022} Trust this folder? was asked before\n\u{203a} Explain this codebase\n\n  ? for shortcuts"), None);
        // Codex's own review of hooks, as recorded on 2026-11-18 (it does not set the title)
        let review = "  Hooks need review\n  4 hooks are new or changed.\n  Hooks can run outside the sandbox after you trust them.\n\n\u{203a} 1. Review hooks\n  2. Trust all and continue\n  3. Continue without trusting (hooks won't run)\n";
        assert_eq!(codex.question(review).as_deref(), Some("Hooks need review 4 hooks are new or changed. Hooks can run outside the sandbox after you trust them."));
        // Long commands are cut, and control characters never get into a notice
        let long = format!("Would you like to run the following command?\n$ echo {}\u{7}\n1. Yes, proceed (y)", "x".repeat(600));
        let text = codex.question(&long).unwrap();
        assert!(text.chars().count() == 300 && !text.contains('\u{7}'));

        let claude = adapter("claude");
        let trust = "\u{256d}\u{2500}\u{2500}\u{256e}\n\u{2502} Do you trust the files in this folder?   \u{2502}\n\u{2502} /Users/x/work                            \u{2502}\n\u{2502} \u{276f} 1. Yes, proceed                        \u{2502}\n\u{2502}   2. No, exit                            \u{2502}\n";
        assert_eq!(claude.question(trust).as_deref(), Some("Do you trust the files in this folder? /Users/x/work"));
        let edit = "Do you want to make this edit to main.rs?\n\u{276f} 1. Yes\n  2. Yes, allow all edits during this session\n  3. No";
        assert_eq!(claude.question(edit).as_deref(), Some("Do you want to make this edit to main.rs?"));
        assert_eq!(claude.question("> Do you want to know more?\n"), None);
        // The folder question at start as seen on 2026-11-18, with and without numbers
        let safety = "Quick safety check: Is this a project you created or one you trust?\n\n/Users/x/work\n\n\u{276f} 1. Yes, I trust this folder\n  2. No, exit\n";
        assert_eq!(claude.question(safety).as_deref(), Some("Quick safety check: Is this a project you created or one you trust? /Users/x/work"));
        assert_eq!(claude.question("Quick safety check: Is this a project you created or one you trust?\n\n  No, exit\n\u{276f} Yes, I trust this folder\n").as_deref(), Some("Is this a project you created or one you trust?"));
        assert_eq!(claude.question("\u{23fa} I asked: Is this a project you created or one you trust?\n"), None);
        assert_eq!(adapter("shell").question(screen), None);
        assert!(matches!(adapter("antigravity").interrupt_in("idle"), Interrupt::Key("\x1b")));
        let agy_cmd = command_line(&Launch { profile: "antigravity", task: Some("hi"), ..Default::default() }).unwrap();
        assert!(agy_cmd.starts_with("exec agy ") && agy_cmd.contains("--prompt-interactive 'hi'"));
    }

    #[test]
    fn registry_describes_built_ins_and_plugins() {
        let all = profiles();
        let ids: std::collections::BTreeSet<_> = all.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), all.len(), "each adapter is registered once");
        // Every agent is on (MCR-406): no adapter is optional
        assert_eq!(all.iter().map(|p| p.id).collect::<Vec<_>>(), ["claude", "codex", "qwen", "shell", "antigravity", "pi", "opencode"]);
        assert!(all.iter().all(|p| serde_json::to_value(p).unwrap().get("optional").is_none()));
        for p in all {
            assert_eq!(p.task_tracking, adapter(p.id).is_agent());
            let serialized = serde_json::to_value(&p).unwrap();
            assert_eq!(serialized["canSupervise"], p.can_supervise);
            assert_eq!(serialized["taskTracking"], p.task_tracking);
        }
        assert!(command_line(&Launch { profile: "shell", supervisor: true, ..Default::default() }).is_err());
        // Only the shell is a plain terminal: every agent, with state tracking or without, is a screen
        // with an input box, and a profile this build does not know may be one (MCR-115)
        assert_eq!(profiles().iter().filter(|p| plain_terminal(p.id)).map(|p| p.id).collect::<Vec<_>>(), ["shell"]);
        assert!(!plain_terminal("an-agent-of-a-later-build") && !plain_terminal(""));
    }

    #[test]
    fn claude_launch_files_are_written_under_the_config_dir() {
        let names: Vec<String> = Claude.files("/x/agent-mcr", false, true).into_iter().map(|(name, _)| name).collect();
        assert!(names.starts_with(&["claude-hooks.json".to_string(), "claude-mcp.json".to_string()]));
        assert!(names.iter().skip(2).all(|n| n.starts_with("claude-plugin/")));
        assert!(Claude.files("/x/agent-mcr", true, true)[0].0.contains("supervisor"));
        assert!(Codex.files("/x/agent-mcr", false, true).is_empty() && Shell.files("/x", false, true).is_empty());
        // Without memory (MCR-246) the files have names of their own, and no memory server in them
        let off = Claude.files("/x/agent-mcr", false, false);
        assert_eq!((off[0].0.as_str(), off[1].0.as_str()), ("claude-hooks-no-memory.json", "claude-mcp-no-memory.json"));
        assert!(off.iter().all(|(_, content)| !content.contains("mcr-memory")));
        let off = Claude.files("/x/agent-mcr", true, false);
        assert_eq!((off[0].0.as_str(), off[1].0.as_str()), ("claude-supervisor-hooks-no-memory.json", "claude-supervisor-mcp-no-memory.json"));
    }

    /// MCR-783: a launch says that shared memory is on, and turns the agent's
    /// own notes off, exactly when it gets the `mcr-memory` server. An agent
    /// that gets none (Antigravity, Pi) keeps its notes and is told nothing.
    /// Without memory nothing of it is in any launch
    #[test]
    fn shared_memory_is_told_and_own_notes_are_off_only_with_the_server() {
        const SWITCHES: [&str; 4] = ["autoMemoryEnabled", "enableManagedAutoMemory", "enableManagedAutoDream", "memories."];
        let told = crate::memory::LAUNCH_NOTE;
        let mut with_server = Vec::new();
        for a in adapters().filter(|a| !a.is_shell()) {
            for (os, memory) in [("macos", false), ("macos", true), ("windows", false), ("windows", true)] {
                with_host_os(os, || {
                    let (settings, mcp) = a.file_names(false, memory);
                    let (settings, mcp) = (format!("/cfg/{settings}"), format!("/cfg/{mcp}"));
                    let l = Launch { profile: a.id(), exe: "/x/mcr", settings: &settings, mcp: &mcp, note: true, memory, ..Default::default() };
                    let line = match os {
                        "windows" => match windows_args(&l) {
                            Ok(args) => {
                                // cmd.exe takes 8,191 characters
                                assert!(cmd_line(&args).unwrap().len() < 8191, "{}", a.id());
                                args.join(" ")
                            }
                            Err(_) => return, // not started on Windows
                        },
                        _ => command_line(&l).unwrap(),
                    };
                    let files: String = a.files("/x/mcr", false, memory).into_iter().filter(|(name, _)| !name.contains("plugin")).map(|(_, text)| text).collect();
                    let all = format!("{line} {files} {:?}", a.env(&l));
                    let server = all.contains("--memory-mcp");
                    assert_eq!(server, memory && a.takes_memory(), "{} {os} memory={memory}", a.id());
                    // OpenCode has no launch note on Windows; it shows its model the server's instructions
                    let noted = line.contains(PEER_NOTE);
                    assert!(noted || !server || (os, a.id()) == ("windows", "opencode"), "{} {os}: {line}", a.id());
                    assert_eq!(line.contains(told), server && noted, "{} {os} memory={memory}: {line}", a.id());
                    if !server {
                        assert!(SWITCHES.iter().all(|s| !all.contains(s)), "{} {os}: {all}", a.id());
                    } else if os == "macos" {
                        with_server.push(a.id());
                    }
                });
            }
        }
        with_server.sort_unstable();
        assert_eq!(with_server, ["claude", "codex", "opencode", "qwen"]);
    }

    /// MCR-799: a role denied push and merge gets every other spelling on its
    /// line, and the line still fits into cmd.exe with all a launch may add
    #[test]
    fn a_windows_line_with_the_delivery_denies_fits_cmd_exe() {
        const DIR: &str = "C:\\Users\\firstname.lastname\\AppData\\Roaming\\agent-mcr";
        let claude = crate::profiles::choose(Path::new("/nonexistent-config-dir"), "implementer@claude-opus").unwrap().profile;
        let mut qwen = crate::profiles::bare("qwen").unwrap().profile;
        crate::profiles::with_delivery_denies(&mut qwen);
        qwen.inference.model = Some("qwen3-coder-plus".into());
        let lead = crate::profiles::choose(Path::new("/nonexistent-config-dir"), "lead@claude-opus").unwrap().profile;
        for p in [claude, qwen, lead] {
            let (settings, mcp) = adapter(&p.adapter).file_names(false, true);
            let (settings, mcp, plugin) = (format!("{DIR}\\{settings}"), format!("{DIR}\\{mcp}"), format!("{DIR}\\claude-plugin-implementer"));
            let l = Launch { profile: &p.adapter, agent: Some(&p), exe: "C:\\Program Files\\Agent MCR\\agent-mcr.exe", settings: &settings, mcp: &mcp, plugin: &plugin, note: true, memory: true, agent_session: Some(QWEN_ID), ..Default::default() };
            let args = with_host_os("windows", || windows_args(&l)).unwrap();
            let more = if p.delivers() { crate::profiles::lead_push_denies(true) } else { crate::profiles::more_delivery_denies(&p) };
            assert!(!more.is_empty() && more.iter().all(|r| args.iter().any(|a| a.ends_with(r.as_str()))), "{args:?}");
            let length = cmd_line(&args).unwrap().len();
            assert!(length < 8191, "{}: {length}", p.adapter);
        }
    }

    #[test]
    fn each_agents_own_notes_are_switched_off_with_its_own_keys() {
        let json = |a: &dyn Adapter, supervisor, memory| -> serde_json::Value { serde_json::from_str(&a.files("/x", supervisor, memory)[0].1).unwrap() };
        for supervisor in [false, true] {
            assert_eq!(json(&Claude, supervisor, true)["autoMemoryEnabled"], false);
            assert!(json(&Claude, supervisor, false).get("autoMemoryEnabled").is_none());
            // A role's own settings file replaces that one
            let inventory = crate::profiles::Inventory { skills_off: vec!["loop".into()], ..Default::default() };
            assert_eq!(Claude.role_settings("/x", supervisor, true, false, &inventory).unwrap()["autoMemoryEnabled"], false);
            assert!(Claude.role_settings("/x", supervisor, false, false, &inventory).unwrap().get("autoMemoryEnabled").is_none());
        }
        // Only these two: the other `memory` settings stay the person's
        assert_eq!(json(&Qwen, false, true)["memory"], serde_json::json!({ "enableManagedAutoMemory": false, "enableManagedAutoDream": false }));
        assert_eq!(json(&Qwen, false, false).as_object().unwrap().keys().collect::<Vec<_>>(), ["hooks"]);
        // Codex: the switches by themselves, the rules in the note only, which the person's own `developer_instructions` keeps out
        let rules = crate::memory::GUIDE.replace('\n', " ");
        for note in [true, false] {
            let l = Launch { profile: "codex", exe: "/x", note, memory: true, ..Default::default() };
            for line in [command_line(&l).unwrap(), windows_args(&l).unwrap().join(" ")] {
                assert!(line.contains(" -c memories.use_memories=false -c memories.generate_memories=false"), "{line}");
                assert_eq!((line.contains(&rules), line.contains("developer_instructions")), (note, note), "{line}");
            }
        }
        // The others get the rules from the server's instructions
        for id in ["claude", "qwen", "opencode"] {
            let settings = format!("/cfg/{}", adapter(id).file_names(false, true).0);
            let line = command_line(&Launch { profile: id, exe: "/x", settings: &settings, mcp: "/cfg/m.json", note: true, memory: true, ..Default::default() }).unwrap();
            assert!(!line.contains("memory_supersede"), "{line}");
        }
    }

    /// MCR-285: Qwen Code 0.29.2, as its bundle and `--help` say. The words
    /// here are the ones a live run must confirm
    const QWEN_ID: &str = "11111111-2222-4333-8444-555555555555";

    fn qwen_launch<'a>() -> Launch<'a> {
        Launch { profile: "qwen", exe: "/Apps/Agent MCR.app/agent-mcr", settings: "/cfg dir/qwen-hooks.json", mcp: "/cfg dir/qwen-mcp.json", note: true, memory: true, agent_session: Some(QWEN_ID), ..Default::default() }
    }

    #[test]
    fn qwen_is_started_with_its_hooks_the_harness_tools_and_its_conversation() {
        // The Unix line as on macOS, wherever the test runs: its guard is Unix only
        let line = with_host_os("macos", || command_line(&qwen_launch())).unwrap();
        assert_eq!(
            line,
            format!(
                "unset QWEN_CODE; export QWEN_CODE_SYSTEM_DEFAULTS_PATH='/cfg dir/qwen-hooks.json'; exec qwen '--approval-mode' 'auto-edit' '--exclude-tools=Edit(//cfg dir/**)' '--mcp-config' '/cfg dir/qwen-mcp.json' '--allowed-tools=mcp__mcr' '--allowed-tools=mcp__mcr-memory' '--append-system-prompt' {} '--session-id' '{QWEN_ID}'",
                sh(&format!("{PEER_NOTE} {} {QWEN_REPORTING}", crate::memory::LAUNCH_NOTE))
            )
        );
        // The bare line is what the profile shows as its command
        assert!(line.contains(&format!("exec {}", Qwen.profile().command.replace("--approval-mode auto-edit", "'--approval-mode' 'auto-edit'"))));
        // Without memory its server is neither passed nor allowed (MCR-246)
        let off = command_line(&Launch { memory: false, ..qwen_launch() }).unwrap();
        assert!(off.contains("'--allowed-tools=mcp__mcr' '--append-system-prompt'") && !off.contains("mcr-memory"), "{off}");
        for launch in [&line, &off] {
            assert!(launch.contains("report tool with kind needs_human before ending your turn"));
            assert!(launch.contains("Neither set_status nor your final answer puts a question in Reports"));
        }
        // A resumed conversation is named by its id, never given a new one
        let resumed = shell_words(&command_line(&Launch { resume: Some(QWEN_ID), agent_session: None, ..qwen_launch() }).unwrap());
        assert_eq!(resumed[resumed.len() - 2..], ["--resume", QWEN_ID]);
        assert!(!resumed.iter().any(|w| w == "--session-id"));
        assert!(command_line(&Launch { resume: Some("not-an-id; rm -rf ~"), ..qwen_launch() }).is_err());
        // The first task is one word with its flag: never an option, never a
        // positional prompt (which would run it and exit)
        for task in ["fix it's bug", "--yolo", "-y now"] {
            let words = shell_words(&command_line(&Launch { task: Some(task), ..qwen_launch() }).unwrap());
            assert_eq!(words.last().unwrap(), &format!("--prompt-interactive={task}"));
            assert!(words.iter().all(|w| !matches!(w.as_str(), "--yolo" | "-y" | "auto" | "yolo")), "{words:?}");
        }
        // No Supervisor seat
        assert!(command_line(&Launch { supervisor: true, ..qwen_launch() }).is_err());
        assert!(windows_args(&Launch { supervisor: true, ..qwen_launch() }).is_err());
    }

    #[test]
    fn qwen_on_windows_gets_the_same_words_and_its_hooks_file_by_environment() {
        let l = qwen_launch();
        let unix = shell_words(&command_line(&l).unwrap());
        let at = unix.iter().position(|w| w == "qwen").unwrap();
        let win = windows_args(&l).unwrap();
        assert_eq!(win, unix[at..]);
        assert!(cmd_line(&win).is_ok(), "the peers note fits cmd.exe");
        // No shell line there: the variables come with the spawn
        assert_eq!(Qwen.env(&l), vec![("QWEN_CODE_SYSTEM_DEFAULTS_PATH", "/cfg dir/qwen-hooks.json".to_string()), ("QWEN_CODE", String::new())]);
        // A free-text task is never in Windows argv (it is queued and typed)
        assert_eq!(windows_args(&Launch { task: Some("go"), ..qwen_launch() }).unwrap(), win);
        for other in adapters().filter(|a| a.id() != "qwen") {
            // OpenCode's config comes by environment on every system (`plugins::opencode`)
            assert_eq!(other.env(&l).is_empty(), other.id() != "opencode", "{}", other.id());
            // OpenCode's and Antigravity's plugin hooks identify nested launches
            assert_eq!(other.nested_marker().is_none(), !matches!(other.id(), "opencode" | "antigravity"), "{}", other.id());
            assert!(other.title_prefix().is_none(), "{}", other.id());
            assert_eq!(other.conversation_hook(), (other.id() == "opencode").then_some(OPENCODE_HOOK), "{}", other.id());
        }
    }

    #[test]
    fn qwen_files_carry_the_report_hooks_and_the_harness_servers_only() {
        for memory in [true, false] {
            let files = Qwen.files("/Apps/Agent MCR.app/agent-mcr", false, memory);
            let (hooks_name, mcp_name) = Qwen.file_names(false, memory);
            assert_eq!(files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), [hooks_name, mcp_name]);
            let hooks: serde_json::Value = serde_json::from_str(&files[0].1).unwrap();
            // A settings layer that sets nothing else of the person's (`memory`: MCR-783)
            let mut keys: Vec<&str> = hooks.as_object().unwrap().keys().map(String::as_str).collect();
            keys.sort_unstable();
            assert_eq!(keys, if memory { vec!["hooks", "memory"] } else { vec!["hooks"] });
            for event in QWEN_HOOKS {
                let hook = &hooks["hooks"][event][0]["hooks"][0];
                assert_eq!(hook["type"], "command");
                assert!(hook["command"].as_str().unwrap().ends_with(&format!("--harness-hook {event}")), "{hook}");
                assert_eq!(hook["timeout"], 5);
            }
            assert_eq!(hooks["hooks"].as_object().unwrap().len(), QWEN_HOOKS.len());
            // Claude Code's events, and a subagent's failed tool and end (MCR-310)
            assert_eq!(QWEN_HOOKS.to_vec(), [crate::harness::REPORT_HOOKS.as_slice(), crate::harness::CHILD_HOOKS.as_slice()].concat());
            // Claude Code's hooks stay its five and the plan tool's start (MCR-318): it is not asked for the subagents' events
            let claude = crate::harness::claude_settings("/Apps/Agent MCR.app/agent-mcr", false, memory);
            let mut events: Vec<&str> = claude["hooks"].as_object().unwrap().keys().map(String::as_str).collect();
            events.sort_unstable();
            let mut own = crate::harness::REPORT_HOOKS.to_vec();
            own.push("PreToolUse");
            own.sort_unstable();
            assert_eq!(events, own);
            // Qwen Code is not asked for a plan: its adapter does not plan first
            assert!(hooks["hooks"]["PreToolUse"].is_null() && !Qwen.expresses().plan_first);
            let mcp: serde_json::Value = serde_json::from_str(&files[1].1).unwrap();
            let servers: Vec<&String> = mcp["mcpServers"].as_object().unwrap().keys().collect();
            assert_eq!(servers, if memory { vec!["mcr", "mcr-memory"] } else { vec!["mcr"] });
            assert_eq!(mcp["mcpServers"]["mcr"]["args"], serde_json::json!(["--harness-mcp"]));
        }
        // With and without memory both files differ, so two launches around the switch never read each other's
        assert_ne!(Qwen.file_names(false, true).0, Qwen.file_names(false, false).0);
        assert_ne!(Qwen.file_names(false, true).1, Qwen.file_names(false, false).1);
        // The files a launch names are its adapter's own
        assert_eq!(Claude.file_names(true, false), claude_file_names(true, false));
        // OpenCode's file is its plugin (`plugins::opencode`); Antigravity writes a settings path
        assert_eq!(adapter("antigravity").file_names(false, false), ("antigravity-settings.json", ""));
        for a in adapters().filter(|a| !["claude", "qwen", "opencode", "antigravity"].contains(&a.id())) {
            assert_eq!(a.file_names(false, true), ("", ""), "{}", a.id());
        }
    }

    #[test]
    fn qwen_conversations_are_found_one_folder_deeper() {
        let home = std::env::temp_dir().join(format!("amcr-qwen-{}", crate::runner::random_id()));
        let chats = home.join(".qwen/projects/-w-app/chats");
        std::fs::create_dir_all(chats.join(format!("subagents/{QWEN_ID}"))).unwrap();
        // The keys of a record as 0.29.2 writes them; the words are synthetic
        let record = format!("{{\"uuid\":\"u1\",\"parentUuid\":null,\"sessionId\":\"{QWEN_ID}\",\"timestamp\":\"2026-12-03T16:33:16.386Z\",\"type\":\"system\",\"subtype\":\"slash_command\",\"cwd\":\"/w/app\",\"version\":\"0.29.2\",\"gitBranch\":\"main\"}}\n");
        let user = format!("{{\"uuid\":\"u2\",\"parentUuid\":\"u1\",\"sessionId\":\"{QWEN_ID}\",\"timestamp\":\"2026-12-03T16:34:00.000Z\",\"type\":\"user\",\"provenance\":\"real_user\",\"cwd\":\"/w/app\",\"version\":\"0.29.2\",\"message\":{{\"role\":\"user\",\"parts\":[{{\"text\":\"Fix the parser tests\"}}]}}}}\n");
        let path = chats.join(format!("{QWEN_ID}.jsonl"));
        std::fs::write(&path, format!("{record}{user}")).unwrap();
        std::fs::write(chats.join(format!("{QWEN_ID}.runtime.json")), "{\"work_dir\":\"/elsewhere\"}").unwrap();
        std::fs::write(chats.join("notes.jsonl"), &record).unwrap();
        let sub = chats.join(format!("subagents/{QWEN_ID}/22222222-2222-4333-8444-555555555555.jsonl"));
        std::fs::write(&sub, &record).unwrap();

        let found = Qwen.resumable(&path).unwrap();
        assert_eq!((found.agent, found.id.as_str(), found.cwd.as_str(), found.title.as_deref()), ("qwen", QWEN_ID, "/w/app", Some("Fix the parser tests")));
        assert!(Qwen.resumable(&chats.join("notes.jsonl")).is_none(), "a name that is no id");
        assert!(Qwen.resumable(&sub).is_none(), "a subagent's file is not the person's to resume");
        // The index reads the same rule: a conversation under chats, nothing deeper or named otherwise
        assert!(crate::transcripts::qwen_conversation(&path));
        assert!(!crate::transcripts::qwen_conversation(&sub));
        assert!(!crate::transcripts::qwen_conversation(&chats.join("notes.jsonl")));
        assert_eq!(crate::harness::find_resumable(&home, QWEN_ID).map(|r| r.agent), Some("qwen"));
        assert_eq!(crate::harness::resumable(&home, 0, 10).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), [QWEN_ID]);
        // MCR-285 review 18022, 6: a chat with no project folder above its
        // `chats` is no conversation to resume, by the list or by its id
        let shallow_id = "33333333-2222-4333-8444-555555555555";
        let shallow = home.join(format!(".qwen/projects/chats/{shallow_id}.jsonl"));
        std::fs::create_dir_all(shallow.parent().unwrap()).unwrap();
        std::fs::write(&shallow, record.replace(QWEN_ID, shallow_id)).unwrap();
        assert!(Qwen.resumable(&shallow).is_none());
        assert!(crate::harness::find_resumable(&home, shallow_id).is_none());
        assert_eq!(crate::harness::resumable(&home, 0, 10).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), [QWEN_ID]);
        // Nor one whose projects folder is not Qwen's
        let elsewhere = home.join(format!("other/projects/-w-app/chats/{QWEN_ID}.jsonl"));
        std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        std::fs::write(&elsewhere, format!("{record}{user}")).unwrap();
        assert!(Qwen.resumable(&elsewhere).is_none());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_qwen_profile_sets_mode_and_models_and_nothing_else() {
        let parse = |rest: &str| crate::profiles::parse(&format!("id = \"implementer@qwen\"\nversion = 1\nrole = \"implementer\"\nadapter = \"qwen\"\nsummary = \"x\"\n{rest}"), crate::profiles::Origin::Operator);
        let p = parse("[inference]\nmodel = \"qwen3-coder-plus\"\nfallback_model = \"qwen3-coder-flash\"\n[permissions]\nmode = \"default\"\n").unwrap();
        let l = Launch { agent: Some(&p), ..qwen_launch() };
        let unix = shell_words(&command_line(&l).unwrap());
        let at = unix.iter().position(|w| w == "qwen").unwrap();
        assert_eq!(unix[at + 1..at + 5], ["--approval-mode", "default", "--model=qwen3-coder-plus", "--fallback-model=qwen3-coder-flash"]);
        assert_eq!(windows_args(&l).unwrap()[1..5], unix[at + 1..at + 5]);
        assert_eq!(l.effective_mode(&[]).as_deref(), Some("default (profile)"));
        assert_eq!(qwen_launch().effective_mode(&[]).as_deref(), Some("auto-edit (adapter default)"));
        // Auto-mode roots are Claude Code's and Codex's: a root changes nothing here
        assert!(!command_line(&Launch { auto_root: Some("~/work"), ..qwen_launch() }).unwrap().contains("'auto'"));
        // The modes where nobody answers are in no profile, nor are a mode it must have, effort and an only list
        for refused in ["[permissions]\nmode = \"auto\"\n", "[permissions]\nmode = \"yolo\"\n", "[permissions]\nmode = \"acceptEdits\"\n", "", "[permissions]\nmode = \"default\"\n[inference]\neffort = \"high\"\n", "[permissions]\nmode = \"default\"\n[tools]\nonly = [\"Read\"]\n"] {
            assert!(parse(refused).is_err(), "{refused:?}");
        }
        // Deny rules pass, one word each with `--exclude-tools` (MCR-407), before the guard
        let denies = parse("[permissions]\nmode = \"default\"\n[tools]\ndeny = [\"Bash(git push:*)\"]\n").unwrap();
        let l = Launch { agent: Some(&denies), settings: "/cfg/qwen-hooks.json", ..qwen_launch() };
        let unix = shell_words(&with_host_os("macos", || command_line(&l)).unwrap());
        let at = unix.iter().position(|w| w == "qwen").unwrap();
        assert_eq!(unix[at + 1..at + 6], ["--approval-mode", "default", "--exclude-tools=Bash(git push:*)", "--exclude-tools=Edit(//cfg/**)", "--mcp-config"]);
        // On Windows the guard is not passed (`config_guard`), the profile's own rule is
        assert_eq!(with_host_os("windows", || windows_args(&l)).unwrap()[1..4], ["--approval-mode", "default", "--exclude-tools=Bash(git push:*)"]);
        // `auto` is its Auto rung, which `check` refuses; `yolo` is none
        assert_eq!(Qwen.envelope().surface.rung("auto"), Some(Rung::Auto));
        assert_eq!(Qwen.envelope().surface.rung("yolo"), None);
    }

    #[test]
    fn qwen_reports_from_its_start_and_is_stopped_by_what_its_state_allows() {
        let qwen = adapter("qwen");
        assert!(qwen.is_agent() && qwen.takes_mcp() && qwen.names_conversation() && qwen.reports_from_start());
        assert!(!qwen.asks_before_terminal_write() && !qwen.profile().can_supervise);
        // Ctrl+C at an idle prompt would empty the operator's line; Escape with a line in the box stops nothing
        assert!(matches!(qwen.interrupt_in("working"), Interrupt::Key("\x03")));
        for state in ["idle", "waiting", "starting", ""] {
            assert!(matches!(qwen.interrupt_in(state), Interrupt::Key("\x1b")), "{state}");
        }
        assert!(matches!(adapter("claude").interrupt_in("working"), Interrupt::Key("\x1b")));
        assert!(matches!(adapter("codex").interrupt_in("working"), Interrupt::Signal("INT")));
        // Context figures only from records the parser knows (MCR-149): each
        // agent's format is read as its own, never as another's (MCR-287)
        assert_eq!(adapter("claude").records(), Some(Records::Claude));
        assert_eq!(adapter("codex").records(), Some(Records::Codex));
        assert_eq!(qwen.records(), Some(Records::Qwen));
        for a in adapters().filter(|a| a.records().is_some()) {
            assert!(a.transcripts().is_some(), "{}", a.id());
        }
    }

    #[test]
    /// Only supervising agents get the Supervisor MCP server.
    fn only_a_supervising_agent_takes_the_seat() {
        let id = "11111111-2222-3333-4444-555555555555";
        for profile in ["qwen", "pi", "opencode", "antigravity", "shell"] {
            let launch = Launch { profile, exe: "/Apps/Agent MCR's.app/mcr", note: true, supervisor: true, task: Some("fix 'quoted' input"), resume: Some(id), ..Default::default() };
            assert_eq!(command_line(&launch).unwrap_err(), "This harness cannot supervise agents", "{profile}");
            if profile != "shell" {
                let worker = command_line(&Launch { supervisor: false, ..launch }).unwrap();
                assert!(!worker.contains("--supervisor-tool") && !worker.contains("mcp_servers.supervisor"), "{worker}");
            }
        }
        let codex = Launch { profile: "codex", exe: "/x/mcr", supervisor: true, ..Default::default() };
        assert!(command_line(&codex).unwrap().contains("mcp_servers.supervisor.command"));
        assert!(windows_args(&codex).unwrap().iter().any(|a| a.contains("mcp_servers.supervisor.command")));
        assert!(!command_line(&Launch { supervisor: false, ..codex }).unwrap().contains("mcp_servers.supervisor"));
        assert!(command_line(&Launch { profile: "claude", exe: "/x/mcr", supervisor: true, ..Default::default() }).is_ok());
    }

    #[test]
    fn cmd_line_quotes_and_refuses_cmd_metacharacters() {
        let args = vec![
            "C:\\Program Files\\agent-mcr\\agent-mcr.exe".to_string(),
            "".to_string(),
            "C:\\dir with space\\".to_string(),
            "a & b | c < d > e ^ f (g) !h!".to_string(),
        ];
        let encoded = cmd_line(&args).unwrap();
        assert_eq!(
            encoded,
            "\"C:\\Program Files\\agent-mcr\\agent-mcr.exe\" \"\" \"C:\\dir with space\\\\\" \"a & b | c < d > e ^ f (g) !h!\""
        );

        assert!(cmd_line(&[]).is_err());
        for bad in ["has\"quote", "has%PATH%", "line\rbreak", "line\nbreak", "has\0nul"] {
            assert!(cmd_line(&["prog".into(), bad.into()]).is_err(), "must refuse {bad:?}");
        }
    }

    #[test]
    fn windows_args_build_expected_launches_without_exec_or_free_text() {
        let id = "11111111-2222-3333-4444-555555555555";
        let shell = windows_args(&Launch { profile: "shell", ..Default::default() }).unwrap();
        assert_eq!(shell, vec!["powershell.exe", "-NoLogo"]);
        assert!(windows_args(&Launch { profile: "shell", task: Some("hi"), ..Default::default() }).is_err());

        let claude = windows_args(&Launch {
            profile: "claude",
            exe: "C:\\Program Files\\Agent MCR\\agent-mcr.exe",
            settings: "C:\\Users\\u\\AppData\\Local\\agent-mcr\\claude-hooks.json",
            mcp: "C:\\Users\\u\\AppData\\Local\\agent-mcr\\claude-mcp.json",
            plugin: "C:\\Users\\u\\AppData\\Local\\agent-mcr\\claude-plugin",
            note: true,
            agent_session: Some(id),
            task: Some("fix %VAR% & \"quotes\""),
            ..Default::default()
        }).unwrap();
        assert_eq!(claude[0], "claude");
        assert!(claude.contains(&"--session-id".to_string()) && claude.contains(&id.to_string()));
        assert!(!claude.iter().any(|a| a.contains("fix %VAR%")), "task must not go in Windows argv");
        assert!(cmd_line(&claude).is_ok());

        let claude_resume = windows_args(&Launch {
            profile: "claude",
            settings: "C:\\cfg\\claude-hooks.json",
            resume: Some(id),
            ..Default::default()
        }).unwrap();
        assert!(claude_resume.contains(&"--resume".to_string()) && claude_resume.contains(&id.to_string()));

        // A Codex worker line, with the supervisor server never on it
        let codex = windows_args(&Launch {
            profile: "codex",
            exe: "C:\\Program Files\\Agent MCR\\agent-mcr.exe",
            note: true,
            resume: Some(id),
            task: Some("never in argv"),
            memory: true,
            ..Default::default()
        }).unwrap();
        assert_eq!(&codex[..2], &["codex", "resume"]);
        assert!(codex.contains(&"notify=['C:\\Program Files\\Agent MCR\\agent-mcr.exe','--harness-hook','codex-notify']".to_string()));
        assert!(!codex.iter().any(|a| a.contains("mcp_servers.supervisor")), "{codex:?}");
        // While memory is on the memory server comes with a Windows launch too, and not while it is off (MCR-246)
        assert!(codex.contains(&"mcp_servers.mcr-memory.command='C:\\Program Files\\Agent MCR\\agent-mcr.exe'".to_string()));
        assert!(codex.contains(&"mcp_servers.mcr-memory.args=['--memory-mcp']".to_string()));
        let off = windows_args(&Launch { profile: "codex", exe: "C:\\Program Files\\Agent MCR\\agent-mcr.exe", ..Default::default() }).unwrap();
        assert!(off.contains(&"mcp_servers.mcr.args=['--harness-mcp']".to_string()) && !off.iter().any(|a| a.contains("mcr-memory")), "{off:?}");
        assert!(codex.iter().any(|a| a.starts_with("developer_instructions='You run in a terminal hosted by Agent MCR")));
        assert!(!codex.iter().any(|a| a.contains("never in argv")));
        assert!(cmd_line(&codex).is_ok());

        let agy = windows_args(&Launch {
            profile: "antigravity",
            task: Some("hi"),
            resume: Some(id),
            ..Default::default()
        }).unwrap();
        assert_eq!(agy, vec!["agy", "--mode", "accept-edits", "--conversation", id]);
        assert!(cmd_line(&agy).is_ok());
    }

    /// The words of a Unix command line, as the shell would split it (only
    /// the quoting `sh` writes: single quotes and `'\''`)
    fn shell_words(line: &str) -> Vec<String> {
        let (mut words, mut word, mut quoted, mut any, mut escaped) = (Vec::new(), String::new(), false, false, false);
        for c in line.chars() {
            if escaped {
                word.push(c);
                escaped = false;
                continue;
            }
            match c {
                '\'' => {
                    quoted = !quoted;
                    any = true;
                }
                '\\' if !quoted => {
                    escaped = true;
                    any = true;
                }
                ' ' if !quoted => {
                    if any || !word.is_empty() {
                        words.push(std::mem::take(&mut word));
                    }
                    any = false;
                }
                c => word.push(c),
            }
        }
        if any || !word.is_empty() {
            words.push(word);
        }
        words
    }

    /// Flags and values forbidden in profile input (16647 M1)
    fn refused_words(words: &[String]) -> Vec<String> {
        const REFUSED: [&str; 17] = [
            "--allowedTools", "--allowed-tools", "--agents", "--add-dir", "--dangerously-skip-permissions", "bypassPermissions", "dontAsk",
            "--approve-for-me", "--dangerously-bypass-approvals-and-sandbox", "--dangerously-bypass-hook-trust", "-p", "--profile",
            "danger-full-access", "never", "--strict-mcp-config", "--yolo", "--full-auto",
        ];
        let mut bad: Vec<String> = words.iter().filter(|w| REFUSED.contains(&w.as_str()) || w.contains("approval_policy") || w.contains("sandbox_mode")).cloned().collect();
        if words.iter().filter(|w| *w == "--settings").count() > 1 {
            bad.push("a second --settings".into());
        }
        bad
    }

    fn full_claude() -> crate::profiles::AgentProfile {
        crate::profiles::parse(
            "id = \"custom@all\"\nversion = 2\nrole = \"custom\"\nadapter = \"claude\"\n[inference]\nmodel = \"opus[1m]\"\nfallback_model = \"sonnet\"\neffort = \"max\"\n[permissions]\nmode = \"manual\"\n[tools]\ndeny = [\"Bash(git push:*)\", \"Bash(gh pr merge:*)\", \"Edit\", \"mcp__x__y\", \"Bash(echo $HOME; rm -rf *)\"]\nonly = [\"Bash\", \"Read\"]\n",
            crate::profiles::Origin::Operator,
        )
        .unwrap()
    }

    #[test]
    fn role_sessions_are_kept_out_of_the_config_folder() {
        with_host_os("macos", || {
            let guard = config_guard(Path::new("/Users/me/Library/Application Support/agent-mcr/")).unwrap();
            assert_eq!(guard, ["Edit(//Users/me/Library/Application Support/agent-mcr/**)"]);
            // `%` is a plain character in a rule, and the line is shell-quoted (MCR-407 P1-3)
            assert_eq!(config_guard(Path::new("/home/me/.config 100%/agent-mcr")).unwrap(), ["Edit(//home/me/.config 100%/agent-mcr/**)"]);
            // A path a rule cannot carry refuses, rather than a broken rule or none
            for dir in ["/Users/o'neil/cfg", "/c[f]g", "/a*b", "/a(b)", "relative", "/a\nb"] {
                assert!(config_guard(Path::new(dir)).unwrap_err().contains("cannot be written as a deny rule"), "{dir}");
            }
            // No config folder (no settings file): nothing to guard
            assert_eq!(config_guard(Path::new("")).unwrap(), Vec::<String>::new());
            // A bare launch carries the guard too, as every launch goes through a profile (MCR-407)
            let bare = Launch { profile: "claude", settings: "/cfg/claude-hooks.json", ..Default::default() };
            let words = shell_words(&command_line(&bare).unwrap());
            assert!(words.windows(3).any(|w| w == ["--disallowedTools", "Edit(//cfg/**)", "--allowedTools"]), "{words:?}");
            // An operator's own `Write` rule stays as written, before the guard (MCR-494)
            let mut own = full_claude();
            own.tools.deny = vec!["Write(//cfg/**)".into()];
            let words = shell_words(&command_line(&Launch { agent: Some(&own), ..bare }).unwrap());
            assert!(words.windows(4).any(|w| w == ["--disallowedTools", "Write(//cfg/**)", "Edit(//cfg/**)", "--allowedTools"]), "{words:?}");
        });
        // On Windows no path rule is passed (a documented limit), and nothing is refused for it
        assert_eq!(with_host_os("windows", || config_guard(Path::new("C:\\Users\\me\\agent-mcr"))).unwrap(), Vec::<String>::new());
    }

    /// MCR-407 P1-3: a config folder an agent's syntax cannot name refuses
    /// that agent's launch, on both launch paths; the deny is never dropped
    /// and OpenCode never allows edits without it. Each syntax takes what it
    /// can: Qwen Code's picomatch none of its pattern characters and no
    /// comma (review round 2, P1-5), but `!`, `+` and `@` where they stand
    /// for themselves (round 3, P2-4); OpenCode's matcher all but its two
    /// wildcards (P2-8). OpenCode's refusal calls its rule best-effort (P3-7)
    #[test]
    fn a_config_folder_a_deny_cannot_name_refuses_the_launch() {
        // Every character Qwen Code 0.29.4's picomatch reads as pattern
        // syntax wherever it stands, and its flag's comma: each in a folder
        // name of its own
        let qwen_syntax = ['|', '(', ')', '{', '}', '[', ']', '*', '?', '\\', ','];
        // `!`, `+` and `@` inside a name are themselves, also at a name's start
        let literal = ["/home/team@work/.config", "/a!b", "/a+b", "/x/@scope/y", "/x/!lead", "/x/+y", "/c++/a@b!c+d"];
        // ... and pattern syntax before `(`
        let extglob = ["/a@(b)", "/a!(b)", "/a+(b)"];
        let qwen: Vec<(String, bool)> = qwen_syntax.iter().map(|c| (format!("/team{c}personal"), true))
            .chain(extglob.iter().map(|d| (d.to_string(), true)))
            .chain(literal.iter().map(|d| (d.to_string(), false)))
            .chain([("/a%b".into(), false), ("/a b/c.d-e_f~g#h$i^j".into(), false)]).collect();
        with_host_os("macos", || {
            let fixed = [
                ("claude", "/c[f]g", true), ("claude", "/a'b", true), ("claude", "/a,b", false), ("claude", "/a%b", false),
                // OpenCode 2.4.5 escapes all but `*` and `?`, and reads `\\` as `/` in the pattern and the path alike
                ("opencode", "/c[f]g", false), ("opencode", "/team[1]", false), ("opencode", "/a!b", false), ("opencode", "/a(b)|{c}+@d", false),
                ("opencode", "/a'b", false), ("opencode", "/a%b", false),
                ("opencode", "/a*b", true), ("opencode", "/a?b", true),
            ];
            let all = fixed.iter().map(|(id, dir, r)| (*id, dir.to_string(), *r)).chain(qwen.iter().map(|(dir, r)| ("qwen", dir.clone(), *r)));
            for (id, dir, refused) in all {
                let dir = dir.as_str();
                let a = adapter(id);
                let (settings, mcp) = a.file_names(false, true);
                let (settings, mcp) = (format!("{dir}/{settings}"), format!("{dir}/{mcp}"));
                let l = bare_of(id, &settings, &mcp);
                match command_line(&l) {
                    Err(e) => {
                        assert!(refused && e.contains("cannot be written as"), "{id} {dir}: {e}");
                        assert_eq!(e.contains("best-effort"), id == "opencode", "{id} {dir}: {e}");
                    }
                    Ok(line) => {
                        assert!(!refused, "{id} {dir}: {line}");
                        let env: String = a.env(&l).into_iter().map(|(_, v)| v).collect();
                        assert!(line.contains(&format!("{dir}/**")) || env.contains(&format!("{dir}/**")), "{id} {dir}: the deny is there");
                    }
                }
            }
            // Qwen Code launches in a folder with a literal `@`, with its rule naming it as it is
            let l = bare_of("qwen", "/home/team@work/.config/agent-mcr/qwen-settings.json", "/home/team@work/.config/agent-mcr/qwen-mcp.json");
            let line = command_line(&l).unwrap();
            assert!(line.contains("'--exclude-tools=Edit(//home/team@work/.config/agent-mcr/**)'"), "{line}");
            // Where no deny can be written, OpenCode's edit rung asks
            let l = Launch { profile: "opencode", exe: "/x/mcr", ..Default::default() };
            assert_eq!(crate::agents::plugins::opencode_permission(&l)["edit"], "ask");
            let l = Launch { settings: "/c*g/opencode-plugin/index.js", ..l };
            assert_eq!(crate::agents::plugins::opencode_permission(&l)["edit"], "ask");
            // A bracket stands as itself in OpenCode's pattern (review round 2, P2-8)
            let l = Launch { settings: "/team[1]/opencode-plugin/index.js", ..l };
            assert_eq!(crate::agents::plugins::opencode_permission(&l)["edit"], json!({ "*": "allow", "/team[1]/**": "deny" }));
            assert!(command_line(&l).is_ok());
            // So does `\\`, which it reads as `/` in the pattern and in the path alike
            let l = Launch { settings: "/a\\b/opencode-plugin/index.js", ..l };
            assert_eq!(crate::agents::plugins::opencode_permission(&l)["edit"], json!({ "*": "allow", "/a\\b/**": "deny" }));
        });
        let l = Launch { profile: "opencode", exe: "/x/mcr", settings: "C:\\cfg\\opencode-plugin/index.js", ..Default::default() };
        assert_eq!(with_host_os("windows", || crate::agents::plugins::opencode_permission(&l))["edit"], "ask", "Windows: no deny, so no allow");
    }

    /// MCR-407 P2-7 (review round 2): a config folder whose path is not
    /// UTF-8 refuses every launch that carries the guard, before any rule
    /// is built, rather than name it with U+FFFD; a launch without a guard
    /// (Codex's sandbox, Antigravity, Pi) names it as before
    /// Review round 3, P2-4: where `!`, `+` and `@` start syntax in the
    /// picomatch Qwen Code 0.29.4 bundles, and where they are themselves
    #[test]
    fn qwen_reads_bang_plus_and_at_as_syntax_only_where_picomatch_does() {
        for (path, at) in [("!a", Some(0)), ("/a!(b)", Some(2)), ("/a@(b)", Some(2)), ("/a+(b)", Some(2)), ("/[a]+", Some(4)), ("/(a)+", Some(4)), ("/{a}+", Some(4))] {
            assert_eq!(qwen_syntax_at(path), at, "{path}");
        }
        for path in ["/home/team@work/.config", "/a!b", "/a+b", "/@a", "/!a", "/+a", "/a!", "/a@", "/a+", "/c++"] {
            assert_eq!(qwen_syntax_at(path), None, "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_config_folder_that_is_not_utf8_refuses_the_guarded_launch() {
        use std::os::unix::ffi::OsStrExt;
        let dir = Path::new(std::ffi::OsStr::from_bytes(b"/home/me/.config/agent-mcr-\xff"));
        with_host_os("linux", || {
            for a in adapters().filter(|a| a.envelope().kind == envelope::Kind::Agent) {
                let (settings, _) = a.file_names(false, true);
                let path = dir.join(settings);
                let guarded = matches!(a.envelope().surface.guard, Guard::DenyRules | Guard::PermissionBestEffort);
                match launch_path(&path, a) {
                    Err(e) => {
                        assert!(guarded && e.contains("not valid UTF-8"), "{}: {e}", a.id());
                        // OpenCode's rule is called what it is (review round 3, P3-7)
                        let best_effort = a.envelope().surface.guard == Guard::PermissionBestEffort;
                        assert_eq!((e.contains("best-effort") && e.contains("MCR-442"), e.contains("the deny rule that keeps")), (best_effort, !best_effort), "{}: {e}", a.id());
                    }
                    Ok(text) => assert!(!guarded && text.contains('\u{fffd}'), "{}: {text}", a.id()),
                }
                assert_eq!(launch_path(&Path::new("/home/me/.config/agent-mcr").join(settings), a).unwrap(), format!("/home/me/.config/agent-mcr/{settings}"));
            }
            assert!(guarded_dir(dir, CLAUDE_RULE_REFUSED, "Claude Code", false).unwrap_err().contains("not valid UTF-8"));
        });
        // Windows carries no guard: the path is named as it displays
        assert!(with_host_os("windows", || launch_path(&dir.join("settings.json"), adapter("claude"))).is_ok());
    }

    #[test]
    fn claude_respects_explicit_tool_lists() {
        let mut p = full_claude();
        p.permissions.mode = Some("acceptEdits".into());
        for (only, expected) in [
            (Some(vec!["default".into()]), &["default"][..]),
            (Some(vec!["Read".into()]), &["Read"][..]),
            (Some(vec![]), &[""][..]),
        ] {
            p.tools.only = only;
            let l = Launch { profile: "claude", agent: Some(&p), settings: "/cfg/hooks.json", mcp: "/cfg/mcp.json", ..Default::default() };
            for words in [shell_words(&command_line(&l).unwrap()), windows_args(&l).unwrap()] {
                let start = words.iter().position(|w| w == "--tools").unwrap() + 1;
                let tools: Vec<_> = words[start..].iter().take_while(|w| !w.starts_with("--")).map(String::as_str).collect();
                assert_eq!(tools, expected);
                assert!(!words.iter().any(|w| w == "--strict-mcp-config" || w == "--disable-slash-commands"));
            }
        }
    }

    /// MCR-669: `--strict-mcp-config` leaves Claude Code's own servers alone, so a unit's validator in the
    /// operator's folder turns them off for its launch. The marker changes nothing else
    #[test]
    fn a_reading_launch_turns_claude_codes_own_servers_off() {
        let mut p = full_claude();
        // The longest list a profile may hold, one of them a rule the launch adds too: every rule is on the line, once
        p.tools.deny = (0..31).map(|n| format!("Bash(own{n} *)")).chain(["mcp__ide".into()]).collect();
        // Written out here, so that a name lost from the launch's own list fails
        let servers = ["Artifact", "mcp__claude-artifacts", "mcp__claude-in-chrome", "mcp__claude-code-remote", "mcp__computer-use", "mcp__ide", "mcp__workspace", "mcp__Claude_Preview", "mcp__Claude_Browser"];
        let of = |reads_only| Launch { profile: "claude", agent: Some(&p), settings: "/cfg/hooks.json", mcp: "/cfg/mcp.json", reads_only, ..Default::default() };
        let (with, without) = (of(true), of(false));
        let off = ("CLAUDE_CODE_DISABLE_ARTIFACT", "1".to_string());
        assert_eq!(Claude.env(&with), [vec![off], Claude.env(&without)].concat());
        for (mut words, plain) in [
            (shell_words(&command_line(&with).unwrap()), shell_words(&command_line(&without).unwrap())),
            (windows_args(&with).unwrap(), windows_args(&without).unwrap()),
        ] {
            let at = words.iter().position(|w| w == "--no-chrome").unwrap();
            // Before every list, which would take it for one more value
            assert!(at < words.iter().position(|w| w == "--permission-mode").unwrap(), "{words:?}");
            words.remove(at);
            let list = |words: &[String]| words.iter().skip_while(|w| *w != "--disallowedTools").skip(1).take_while(|w| !w.starts_with("--")).cloned().collect::<Vec<_>>();
            let denied = list(&words);
            assert!(p.tools.deny.iter().map(String::as_str).chain(servers).all(|rule| denied.iter().filter(|d| *d == rule).count() == 1), "{denied:?}");
            words.retain(|w| w == "mcp__ide" || !servers.contains(&w.as_str()));
            assert_eq!(words, plain);
        }
        // Its settings file says the same, with and without a role's own overrides, and nothing else changes in it
        let mut inventory = crate::profiles::Inventory::default();
        let mut own = Claude.role_settings("/x", false, false, true, &inventory).unwrap();
        assert_eq!(own.as_object_mut().unwrap().remove("enableArtifact"), Some(json!(false)));
        assert_eq!(own, claude_settings("/x", false, false));
        inventory.skills_off = vec!["old".into()];
        assert_eq!(Claude.role_settings("/x", false, false, true, &inventory).unwrap()["enableArtifact"], false);
        assert!(Claude.role_settings("/x", false, false, false, &inventory).unwrap().get("enableArtifact").is_none());
    }

    #[test]
    fn claude_inventory_changes_discovery_without_granting_external_servers() {
        let mut p = full_claude();
        p.permissions.mode = Some("acceptEdits".into());
        let servers = vec!["external".to_string()];
        for restricted in [false, true] {
            p.context.inventory.harness_mcp_only = restricted;
            p.context.inventory.disable_skills = restricted;
            let l = Launch {
                profile: "claude",
                agent: Some(&p),
                auto_root: Some("/work"),
                allowed_servers: &servers,
                memory: true,
                settings: "/cfg/hooks.json",
                mcp: "/cfg/mcp.json",
                plugin: "/cfg/role",
                ..Default::default()
            };
            assert!(l.claude_uses_auto());
            for words in [shell_words(&command_line(&l).unwrap()), windows_args(&l).unwrap()] {
                for flag in ["--strict-mcp-config", "--disable-slash-commands"] {
                    assert_eq!(words.iter().any(|w| w == flag), restricted);
                }
                assert_eq!(words.iter().any(|w| w == "mcp__external"), !restricted);
                for required in ["--tools", "Read", "--mcp-config", "/cfg/mcp.json", "--plugin-dir", "--settings", "mcp__mcr", "mcp__mcr-memory"] {
                    assert!(words.iter().any(|w| w == required), "{required} in {words:?}");
                }
            }
        }
    }

    #[test]
    fn claude_inventory_preserves_hooks_and_supervisor_permissions() {
        let mut inventory = crate::profiles::Inventory::default();
        assert!(Claude.role_settings("/x", false, false, false, &inventory).is_none());
        inventory.skills_off = vec!["old".into()];
        inventory.plugins_off = vec!["unused@market".into()];
        for (supervisor, memory) in [(true, true), (false, false)] {
            let mut settings = Claude.role_settings("/x", supervisor, memory, false, &inventory).unwrap();
            let map = settings.as_object_mut().unwrap();
            assert_eq!(map.remove("skillOverrides"), Some(json!({"old":"off"})));
            assert_eq!(map.remove("enabledPlugins"), Some(json!({"unused@market":false})));
            assert_eq!(settings, claude_settings("/x", supervisor, memory));
        }
    }

    /// MCR-414: every Claude launch, whatever its profile, mode or root,
    /// allows the harness tools on its command line, and the memory server
    /// exactly while memory is on. Never the Supervisor's tools: its
    /// `terminal_write` asks at each call
    #[test]
    fn every_claude_launch_allows_the_harness_tools_on_its_line() {
        let config = Path::new("/nonexistent-config-dir");
        let loaded = crate::profiles::load(config);
        let mut agents: Vec<Option<&crate::profiles::AgentProfile>> = vec![None];
        agents.extend(loaded.profiles.iter().map(|e| &e.profile).filter(|p| p.adapter == "claude").map(Some));
        assert!(agents.len() > 3, "the built-in Claude profiles");
        for agent in agents {
            let supervisor = agent.is_some_and(|p| p.role == crate::profiles::Role::Supervisor);
            for (root, plan_first, memory, resume) in [(None, false, false, None), (Some("~/work"), false, true, None), (None, true, true, None), (Some("~/work"), true, false, Some("11111111-2222-3333-4444-555555555555"))] {
                let l = Launch { profile: "claude", agent, supervisor, auto_root: root, plan_first, memory, resume, exe: "/x/mcr", settings: "/cfg/claude-hooks.json", mcp: "/cfg/claude-mcp.json", ..Default::default() };
                let unix = shell_words(&command_line(&l).unwrap());
                let win = windows_args(&l).unwrap();
                for words in [&unix[..], &win[..]] {
                    let what = format!("{:?} root {root:?} plan {plan_first} memory {memory}: {words:?}", agent.map(|p| &p.id));
                    assert!(!words.iter().any(|w| w == "--tools"), "{what}");
                    assert_eq!(words.iter().filter(|w| *w == "--allowedTools").count(), 1, "{what}");
                    let at = words.iter().position(|w| w == "--allowedTools").unwrap();
                    let allowed: Vec<&str> = words[at + 1..].iter().take_while(|w| !w.starts_with("--")).map(String::as_str).collect();
                    assert_eq!(allowed.iter().filter(|r| **r == "mcp__mcr").count(), 1, "{what}");
                    assert_eq!(allowed.contains(&"mcp__mcr-memory"), memory, "{what}");
                    assert!(!words.iter().any(|w| w.contains("supervisor__") || w.contains("terminal_write")), "{what}");
                }
            }
        }
    }

    #[test]
    fn profiles_reach_both_launch_paths_through_the_mapping_only() {
        use crate::profiles::{choose, lower_of, Push};

        let id = "11111111-2222-3333-4444-555555555555";
        let config = Path::new("/nonexistent-config-dir");
        let loaded = crate::profiles::load(config);
        let full = full_claude();
        let codex_full = crate::profiles::parse("id = \"custom@cx\"\nversion = 1\nrole = \"custom\"\nadapter = \"codex\"\n[inference]\nmodel = \"gpt-6.1-sol\"\neffort = \"low\"\n[permissions]\nmode = \"read-only\"\n", crate::profiles::Origin::Operator).unwrap();
        let lead = choose(config, "lead@claude-opus").unwrap();
        let implementer = choose(config, "implementer@claude-opus").unwrap();
        let (lowered_lead, _) = lower_of(&lead, &lead.profile).unwrap();
        let (lowered_implementer, _) = lower_of(&implementer, &lead.profile).unwrap();
        assert_eq!(lead.profile.permissions.push, Push::Delivery);
        assert_eq!(lowered_lead.profile.permissions.push, Push::None);
        assert_eq!(lowered_implementer.profile.permissions.push, Push::None);
        let mut all: Vec<&crate::profiles::AgentProfile> = loaded.profiles.iter().map(|e| &e.profile).collect();
        all.extend([&full, &codex_full, &lowered_lead.profile, &lowered_implementer.profile]);
        for p in all {
            let supervisor = p.role == crate::profiles::Role::Supervisor;
            for (resume, session) in [(None, Some(id)), (Some(id), None)] {
                let l = Launch { profile: &p.adapter, agent: Some(p), supervisor, exe: "/x/mcr", settings: "/cfg/claude-hooks.json", mcp: "/cfg/claude-mcp.json", plugin: "/cfg/claude-plugin", note: true, resume, agent_session: session, ..Default::default() };
                let unix = shell_words(&command_line(&l).unwrap());
                let win = windows_args(&l).unwrap();
                assert!(cmd_line(&win).is_ok(), "{}", p.id);
                for (words, cmd_exe) in [(&unix[1..], false), (&win[..], true)] {
                    let refused = refused_words(words);
                    if p.adapter == "claude" {
                        // The launcher's allow rules: delivery's, then the harness's (MCR-414)
                        assert_eq!(refused, ["--allowedTools"], "{}", p.id);
                        let at = words.iter().position(|w| w == "--allowedTools").unwrap();
                        let delivery: &[&str] = if p.delivers() { &["Bash(git push origin *)", "Bash(gh pr merge --merge -- *)"] } else { &[] };
                        let end = at + 1 + delivery.len();
                        assert_eq!(&words[at + 1..end], delivery, "{}", p.id);
                        assert_eq!(&words[end..end + 2], ["mcp__mcr", "--mcp-config"], "{}", p.id);
                    } else {
                        assert!(refused.is_empty(), "{}: {refused:?}", p.id);
                    }
                    let mode = p.permissions.mode.as_deref().unwrap();
                    let flag = if p.adapter == "claude" { "--permission-mode" } else { "--sandbox" };
                    assert_eq!(words.iter().filter(|w| *w == flag).count(), 1, "{}", p.id);
                    assert_eq!(words[words.iter().position(|w| w == flag).unwrap() + 1], mode, "{}", p.id);
                    if let Some(m) = &p.inference.model {
                        let flag = if p.adapter == "claude" { "--model" } else { "-m" };
                        assert_eq!(words[words.iter().position(|w| w == flag).unwrap() + 1], *m);
                    }
                    if let Some(e) = &p.inference.effort {
                        assert!(words.iter().any(|w| *w == *e || *w == format!("model_reasoning_effort='{e}'")), "{}", p.id);
                    }
                    // Each deny rule is one word, right after the flag and before the harness's own flags
                    if !p.tools.deny.is_empty() {
                        let at = words.iter().position(|w| w == "--disallowedTools").unwrap();
                        let end = at + 1 + p.tools.deny.len();
                        assert_eq!(&words[at + 1..end], &p.tools.deny[..]);
                        if p.adapter == "claude" && p.delivers() {
                            let allow = words.iter().position(|w| w == "--allowedTools").unwrap();
                            let added_denies = &words[end..allow];
                            for (command, arguments) in [
                                ("gh pr merge", &["--admin", "-F", "--body-file"][..]),
                                ("git push", &["--receive-pack", "--exec", "--rece", "--ex", "--e=", "--e ", "ext::*", "--repo=ext::*", "--rep=ext::*"][..]),
                            ] {
                                for argument in arguments {
                                    for position in ["", "* "] {
                                        let rule = format!("Bash({command} {position}{argument}*)");
                                        assert!(added_denies.contains(&rule), "{} missing {rule}", p.id);
                                    }
                                }
                            }
                            // MCR-254: every tag-push deny, also for a pinned profile that lists none;
                            // the double-quoted ones only where the line does not go through cmd.exe
                            for rule in crate::profiles::tag_push_denies(cmd_exe) {
                                assert!(added_denies.contains(&rule), "{} missing {rule}", p.id);
                            }
                            assert_eq!(added_denies.iter().any(|r| r.contains('"')), !cmd_exe, "{}", p.id);
                        } else {
                            // MCR-400: then the rules that keep it out of the config folder
                            let guard = config_guard(Path::new("/cfg")).unwrap();
                            assert_eq!(&words[end..end + guard.len()], &guard[..], "{}", p.id);
                            // ... and the other spellings of a push and a merge, for a profile denied both (MCR-799)
                            let more = crate::profiles::more_delivery_denies(p);
                            let end = end + guard.len();
                            assert_eq!(&words[end..end + more.len()], &more[..], "{}", p.id);
                            assert!(words[end + more.len()].starts_with("--"));
                        }
                    }
                    if p.adapter == "codex" {
                        assert_eq!(words[words.iter().position(|w| w == "--ask-for-approval").unwrap() + 1], "on-request");
                    }
                }
                // The Unix line runs the program first, the profile's words next
                assert_eq!(unix[0], "exec");
                assert_eq!(unix[1], p.adapter);
            }
        }
        // A bare launch is its adapter's bare profile with the harness rules
        // (MCR-414) and the guard (MCR-407)
        let bare = with_host_os("macos", || command_line(&Launch { profile: "claude", settings: "/cfg/s", ..Default::default() })).unwrap();
        assert!(bare.starts_with("exec claude '--permission-mode' 'acceptEdits' '--disallowedTools'"), "{bare}");
        assert!(bare.contains("'--disallowedTools' 'Edit(//cfg/**)' '--allowedTools' 'mcp__mcr' --settings"), "{bare}");
        assert_eq!(&windows_args(&Launch { profile: "codex", exe: "/x", ..Default::default() }).unwrap()[1..5], ["--sandbox", "workspace-write", "--ask-for-approval", "on-request"]);
    }

    #[test]
    fn a_profile_the_ceiling_or_its_adapter_refuses_starts_nothing() {
        let full = full_claude();
        let check = |p: &crate::profiles::AgentProfile, profile: &str, supervisor: bool| {
            let l = Launch { profile, agent: Some(p), supervisor, exe: "/x", settings: "/s", ..Default::default() };
            (command_line(&l).unwrap_err(), windows_args(&l).unwrap_err())
        };
        // Built from code, past the parser: the launch checks again
        for mode in ["bypassPermissions", "dontAsk", "auto", "default"] {
            let mut p = full.clone();
            p.permissions.mode = Some(mode.into());
            check(&p, "claude", false);
        }
        let mut p = full.clone();
        p.tools.deny.push("--dangerously-skip-permissions".into());
        check(&p, "claude", false);
        let mut p = full.clone();
        p.inference.model = Some("opus --dangerously-skip-permissions".into());
        check(&p, "claude", false);
        // Another adapter's profile, and a profile for an adapter that takes no fields
        let (unix, _) = check(&full, "codex", false);
        assert!(unix.contains("is for claude"), "{unix}");
        let mut p = full.clone();
        p.adapter = "codex".into();
        check(&p, "codex", false);
        let loaded = crate::profiles::load(Path::new("/nonexistent-config-dir"));
        // A delivery lead cannot supply its own allow flag either
        let mut lead = loaded.get("lead@claude-opus").unwrap().profile.clone();
        for flag in ["--allowedTools", "--allowed-tools"] {
            lead.tools.only = Some(vec![flag.into()]);
            let (unix, windows) = check(&lead, "claude", false);
            assert!(unix.contains("tools.only") && windows.contains("tools.only"), "{flag}: {unix}, {windows}");
        }
        // The supervisor profile is for the root only, and the root takes no other
        check(&loaded.get("supervisor@claude-opus").unwrap().profile, "claude", false);
        check(&loaded.get("implementer@claude-opus").unwrap().profile, "claude", true);
    }

    /// MCR-703: each code present and absent, and every launch a root would
    /// not change
    #[test]
    fn will_ask_names_only_what_the_launch_knows() {
        let known = |os| AskFacts { os, review_open: true, trust_failed: false, roots_unread: false };
        let mac = known("macos");
        let none: [&str; 0] = [];
        let bare = |id: &str| crate::profiles::bare(id).unwrap().profile;
        let with_mode = |id: &str, mode: &str| {
            let mut p = bare(id);
            p.permissions.mode = Some(mode.into());
            p
        };

        // no_root: Claude's promoted rungs, planning first included
        let claude = Launch { profile: "claude", ..Default::default() };
        assert_eq!(claude.will_ask(&mac), ["no_root"]);
        assert_eq!(Launch { plan_first: true, ..claude }.will_ask(&mac), ["no_root"]);
        assert_eq!(Launch { auto_root: Some("~/work"), ..claude }.will_ask(&mac), none);
        for mode in ["manual", "acceptEdits"] {
            assert_eq!(Launch { agent: Some(&with_mode("claude", mode)), ..claude }.will_ask(&mac), ["no_root"], "{mode}");
        }
        // A root changes nothing for these
        assert_eq!(Launch { agent: Some(&with_mode("claude", "plan")), ..claude }.will_ask(&mac), none);
        assert_eq!(Launch { supervisor: true, ..claude }.will_ask(&mac), none);
        for a in adapters().filter(|a| !a.envelope().surface.uses_auto_root()) {
            assert_eq!(Launch { profile: a.id(), ..Default::default() }.will_ask(&mac), none, "{}", a.id());
        }

        // trust: only where the harness failed to record it
        assert_eq!(Launch { auto_root: Some("~/work"), ..claude }.will_ask(&AskFacts { trust_failed: true, ..known("macos") }), ["trust"]);

        // Codex without a root: the root is what is missing, on each system
        let codex = Launch { profile: "codex", cwd: Some("/work"), ..Default::default() };
        for os in ["macos", "linux"] {
            assert_eq!(codex.will_ask(&known(os)), ["no_root"], "{os}");
        }
        // A file that can't be used is not "no root", and changes nothing else
        assert_eq!(codex.will_ask(&AskFacts { roots_unread: true, ..known("macos") }), none);
        assert_eq!(codex.will_ask(&AskFacts { roots_unread: true, review_open: false, ..known("macos") }), ["operator_reviews"]);
        // Where the reviewer is closed to it whatever the root, it says that;
        // on macOS a root would still give it sockets
        let closed = |os| AskFacts { review_open: false, ..known(os) };
        assert_eq!(codex.will_ask(&closed("macos")), ["no_root", "operator_reviews"]);
        assert_eq!(codex.will_ask(&closed("linux")), ["operator_reviews"]);
        assert_eq!(Launch { below_delivering_lead: true, ..codex }.will_ask(&known("linux")), ["operator_reviews"]);
        assert_eq!(Launch { agent: Some(&with_mode("codex", "read-only")), ..codex }.will_ask(&mac), ["operator_reviews"]);
        assert_eq!(Launch { supervisor: true, ..codex }.will_ask(&mac), ["operator_reviews"]);

        // Under a root the launch's own checks decide
        let rooted = Launch { auto_root: Some("~/work"), codex_socket_granted: true, codex_review: Some(Ok(())), ..codex };
        assert_eq!(rooted.will_ask(&mac), none);
        assert_eq!(Launch { codex_review: Some(Err("a reason")), ..rooted }.will_ask(&mac), ["operator_reviews"]);
        let plain = Launch { codex_socket_granted: false, sockets_refused: Some("a reason"), network_off_checked: true, ..rooted };
        assert_eq!(plain.will_ask(&mac), ["sandbox_plain"]);
        assert_eq!(Launch { codex_review: Some(Err("a reason")), ..plain }.will_ask(&mac), ["operator_reviews", "sandbox_plain"]);
    }

    #[test]
    fn codex_automatic_review_keeps_the_sandbox_on_new_and_resumed_launches() {
        let implementer = crate::profiles::bare("codex").unwrap().profile;
        let mut read_only = implementer.clone();
        read_only.permissions.mode = Some("read-only".into());
        let id = "019a3c48-7d0e-7d61-b1f5-6a1f0c6d2b3e";
        let base = Launch { profile: "codex", exe: "/app/mcr", auto_root: Some("~/work"), cwd: Some("/work/two words"), codex_review: Some(Ok(())), codex_socket_granted: true, ..Default::default() };
        // New, resumed and forked (MCR-125 S1)
        for (resume, fork) in [(None, false), (Some(id), false), (Some(id), true)] {
            for agent in [None, Some(&implementer)] {
                let launch = Launch { resume, fork, agent, ..base };
                for os in ["macos", "linux", "windows"] {
                    let argv = if os == "windows" {
                        windows_args(&launch).unwrap()
                    } else {
                        with_host_os(os, || shell_words(&command_line(&launch).unwrap()))
                    };
                    assert!(argv.windows(2).any(|w| w == ["-c", "approvals_reviewer='auto_review'"]), "{argv:?}");
                    assert!(argv.windows(2).any(|w| w == ["--ask-for-approval", "on-request"]), "{argv:?}");
                    assert_eq!(argv.iter().any(|w| w == "resume"), resume.is_some() && !fork);
                    assert_eq!(argv.iter().any(|w| w == "fork"), fork);
                    assert!(argv.windows(2).any(|w| w == ["--cd", "/work/two words"]));
                    assert_eq!(argv.iter().any(|w| w == "network_proxy"), os == "macos");
                    assert_eq!(argv.windows(2).any(|w| w == ["--sandbox", "workspace-write"]), os != "macos");
                    assert!(launch.effective_mode_on(&[], os).unwrap().contains("automatic approval review"));
                }
            }
        }
        let unusual_folder = Launch { cwd: Some("/work/with%sign"), ..base };
        assert!(!unusual_folder.codex_review_cwd_supported("windows"));
        assert!(unusual_folder.codex_review_cwd_supported("linux"));
        let supervisor = Launch { supervisor: true, ..base };
        assert!(!supervisor.codex_uses_auto_review());
        for argv in [shell_words(&command_line(&supervisor).unwrap()), windows_args(&supervisor).unwrap()] {
            assert!(argv.windows(2).any(|w| w == ["-c", "approvals_reviewer='user'"]), "{argv:?}");
            assert!(argv.windows(2).any(|w| w == ["--sandbox", "workspace-write"]), "{argv:?}");
        }
        let refused = Launch { codex_review: Some(Err("policy refused")), ..base };
        assert!(!refused.codex_uses_auto_review());
        assert!(refused.effective_mode(&[]).unwrap().contains("policy refused"));
        for ineligible in [
            Launch { auto_root: None, ..base },
            Launch { plan_first: true, ..base },
            Launch { below_delivering_lead: true, ..base },
            Launch { sockets_refused: Some("no proxy"), network_off_checked: false, ..base },
            Launch { agent: Some(&read_only), ..base },
            Launch { resume: Some(id), fork: true, ..refused },
            // Nobody decided: operator review
            Launch { resume: Some(id), fork: true, codex_review: None, ..base },
            refused,
        ] {
            assert!(!ineligible.codex_uses_auto_review());
            let unix = shell_words(&command_line(&ineligible).unwrap());
            let windows = windows_args(&ineligible).unwrap();
            for argv in [unix, windows] {
                assert!(argv.windows(2).any(|w| w == ["-c", "approvals_reviewer='user'"]), "{argv:?}");
                assert!(!argv.iter().any(|w| w.contains("approvals_reviewer='auto_review'")), "{argv:?}");
            }
            assert!(!ineligible.effective_mode(&[]).unwrap().contains("automatic approval review"));
        }
    }

    /// MCR-162: under an auto-mode root, a Codex session in workspace-write
    /// gets the socket profile in place of `--sandbox workspace-write` on
    /// macOS, profile or bare, new or resumed, with ports only when the
    /// check found the firewall on; `on-request` stays. A refused check gives
    /// workspace-write with its network explicitly off (review 17282 P1).
    /// Read-only, outside a root and the Windows path keep today's words.
    #[test]
    fn codex_under_a_root_gets_unix_sockets_on_macos_only() {
        let loaded = crate::profiles::load(Path::new("/nonexistent-config-dir"));
        let implementer = loaded.get("implementer@codex").unwrap().profile.clone();
        let lead = loaded.get("lead@codex").unwrap().profile.clone();
        let validator = loaded.get("validator@codex").unwrap().profile.clone();
        let mut read_only = implementer.clone();
        read_only.permissions.mode = Some("read-only".into());
        let resume = "019a3c48-7d0e-7d61-b1f5-6a1f0c6d2b3e";
        for ports in [false, true] {
            let sockets = codex_socket_words(ports, &[]);
            assert_eq!(sockets[..4], ["--enable", "network_proxy", "-c", "default_permissions=\"agent-mcr-sockets\""]);
            let filesystem = &sockets[5];
            for rule in [r#"":root"="read""#, r#""."="write""#, r#"".git"="read""#, r#"".codex"="read""#, r#"".agents"="read""#, r#"":slash_tmp"="write""#, r#"":tmpdir"="write""#] {
                assert!(filesystem.contains(rule), "{filesystem}");
            }
            // The build caches and nothing beside them (MCR-205): every key
            // outside the folder is one of `CODEX_CACHES`, each writable
            for cache in CODEX_CACHES {
                assert!(filesystem.contains(&format!(", \"{cache}\"=\"write\"")), "{cache}: {filesystem}");
                assert!(cache.starts_with("~/") && !cache.contains("..") && !cache.contains('"'), "{cache}");
            }
            assert_eq!(filesystem.matches("\"~").count(), CODEX_CACHES.len(), "{filesystem}");
            // One absolute path, and it is denied: what keeps a saved allow
            // rule from running a command outside the sandbox (MCR-707)
            assert_eq!(filesystem.matches("\"/").count(), 1, "{filesystem}");
            assert_eq!(filesystem.matches("\"deny\"").count(), 1, "{filesystem}");
            assert!(filesystem.contains(&format!("\"{CODEX_DENIED_READ}\"=\"deny\"")), "{filesystem}");
            for closed in CODEX_CACHES_CLOSED {
                assert!(!filesystem.contains(&format!("\"{closed}\"")), "{closed}: {filesystem}");
                // A closed folder is never inside a cache
                assert!(!CODEX_CACHES.iter().any(|c| closed.starts_with(&format!("{c}/")) || closed == c), "{closed}");
            }
            for word in ["network.enabled=true".to_owned(), format!("network.allow_local_binding={ports}"), "network.dangerously_allow_all_unix_sockets=false".into(), "network.dangerously_allow_non_loopback_proxy=false".into()] {
                assert!(sockets.contains(&format!("permissions.agent-mcr-sockets.{word}")), "{word}");
            }
            assert_eq!(sockets.last().unwrap(), &format!("permissions.agent-mcr-sockets.network.unix_sockets={{\"{CODEX_SOCKETS}\"=\"allow\"}}"));
            assert!(sockets.iter().all(|w| !w.contains("network_access") && !w.contains("domains") && !w.contains('\'') && !w.contains("--sandbox")));
            assert_eq!(sockets.iter().filter(|w| w.ends_with("=true")).count(), 1 + usize::from(ports));
            // The two never stand together on a line
            assert!(one_sandbox(&sockets).is_ok());
            let mut both = sockets.clone();
            both.extend(["--sandbox".to_owned(), "workspace-write".to_owned()]);
            assert!(one_sandbox(&both).unwrap_err().contains("both"));
            both.truncate(sockets.len());
            both.push("--sandbox=workspace-write".into());
            assert!(one_sandbox(&both).is_err());
        }
        #[cfg(unix)]
        assert_eq!(CODEX_SOCKETS, format!("/private{}", crate::ipc::TEST_SOCKETS));

        let refusal = "Codex's managed network proxy is not running";
        let firewall_off = "the macOS firewall is off";
        for agent in [None, Some(&implementer), Some(&lead), Some(&validator), Some(&read_only)] {
            let mode = agent.and_then(|p| p.permissions.mode.as_deref()).unwrap_or("workspace-write");
            for root in [None, Some("~/work")] {
                for (refused, ports, checked) in [(None, false, false), (None, true, false), (Some(refusal), false, true), (Some(refusal), false, false)] {
                    for resumed in [None, Some(resume)] {
                        let ports_refused = (refused.is_none() && !ports).then_some(firewall_off);
                        let l = Launch { profile: "codex", exe: "/x", agent, auto_root: root, codex_socket_granted: refused.is_none(), sockets_refused: refused, codex_ports: ports, ports_refused, network_off_checked: checked, resume: resumed, ..Default::default() };
                        let eligible = root.is_some() && mode == "workspace-write";
                        let widened = eligible && refused.is_none();
                        let fallback = eligible && refused.is_some();
                        assert_eq!(l.codex_sockets(), widened);
                        // Whether the harness reads the roots and runs the check at all
                        assert_eq!(l.codex_could_take_sockets("macos"), mode == "workspace-write");
                        assert!(!l.codex_could_take_sockets("windows") && !l.codex_could_take_sockets("linux"));
                        // The words on each system
                        let mac = Codex.sandbox_words(&l, "macos").unwrap();
                        let linux = Codex.sandbox_words(&l, "linux").unwrap();
                        let windows = Codex.sandbox_words(&l, "windows").unwrap();
                        let plain = match agent {
                            Some(p) => Codex.profile_words(p).unwrap(),
                            None => CODEX_BARE.map(str::to_owned).to_vec(),
                        };
                        let mut off = plain.clone();
                        if fallback {
                            off.splice(2..2, CODEX_NETWORK_OFF.map(str::to_owned));
                        }
                        // A refusal is only ever set on macOS; the words would hold elsewhere too
                        assert_eq!(linux, off);
                        assert_eq!(windows, off);
                        if widened {
                            let mut expected = codex_socket_words(ports, &[]);
                            expected.extend(plain[2..].iter().cloned());
                            assert_eq!(mac, expected);
                            assert!(!mac.contains(&"--sandbox".to_owned()));
                        } else {
                            assert_eq!(mac, off);
                            assert!(!mac.iter().any(|w| w.contains("network_proxy") || w.contains("default_permissions")));
                        }
                        assert_eq!(mac.contains(&"sandbox_workspace_write.network_access=false".to_owned()), fallback);
                        assert_eq!(mac.windows(2).filter(|w| w[0] == "--ask-for-approval" && w[1] == "on-request").count(), 1);
                        // What each says of itself
                        let reason = match (root, agent) {
                            (Some(_), _) if widened && ports => "root ~/work, macOS firewall on at launch".to_owned(),
                            (Some(_), _) if widened => format!("root ~/work, no ports: {firewall_off}"),
                            (Some(_), _) if eligible && checked => format!("root ~/work, network off (checked), unix sockets refused: {refusal}"),
                            (Some(_), _) if eligible => format!("root ~/work, network not checked: Codex's managed policy applies, unix sockets refused: {refusal}"),
                            (Some(_), _) => "profile mode kept under root ~/work".to_owned(),
                            (None, Some(_)) => "profile".to_owned(),
                            (None, None) => "adapter default".to_owned(),
                        };
                        let on_mac = match (widened, ports) {
                            (true, true) => "workspace-write + unix sockets + ports".to_owned(),
                            (true, false) => "workspace-write + unix sockets".to_owned(),
                            _ => mode.to_owned(),
                        };
                        // The denied read is in the socket profile only, and no
                        // session without it is described as protected (MCR-707)
                        let leave = "saved Codex rules can run commands outside the sandbox";
                        let stay = "neither a saved Codex rule nor an approval takes a command out of the sandbox: remove the rule and Codex asks again";
                        for (os, words) in [("macos", &mac), ("linux", &linux), ("windows", &windows)] {
                            let denied = words.iter().any(|w| w.contains(&format!("\"{CODEX_DENIED_READ}\"=\"deny\"")));
                            assert_eq!(denied, widened && os == "macos", "{os}");
                            assert_eq!(words.iter().any(|w| w.contains("agent-mcr-sockets")), denied, "{os}");
                            let says = l.effective_mode_on(&[], os).unwrap();
                            assert_eq!((says.contains(stay), says.contains(leave)), (denied, !denied), "{os}: {says}");
                        }
                        let rules = if widened { stay } else { leave };
                        assert_eq!(l.effective_mode_on(&[], "macos").unwrap(), format!("{on_mac} ({reason}, {rules})"));
                        let elsewhere = if widened { "root ~/work, unix sockets are passed on macos only".to_owned() } else { reason };
                        for os in ["windows", "linux"] {
                            assert_eq!(l.effective_mode_on(&[], os).unwrap(), format!("{mode} ({elsewhere}, {leave})"));
                        }
                        // The launch paths: Unix as this system does it
                        let line = command_line(&l).unwrap();
                        let here = std::env::consts::OS == CODEX_SOCKETS_OS && widened;
                        assert_eq!(line.contains("'default_permissions=\"agent-mcr-sockets\"'"), here, "{line}");
                        assert_eq!(line.contains("network_proxy"), here, "{line}");
                        assert_eq!(line.contains("allow_local_binding=true"), here && ports, "{line}");
                        assert_eq!(line.contains("workspace-write"), mode == "workspace-write" && !here, "{line}");
                        assert_eq!(line.contains("network_access=false"), fallback, "{line}");
                        assert_eq!(line.starts_with("exec codex resume "), resumed.is_some(), "{line}");
                        assert_eq!(line.ends_with(&format!(" {resume}")), resumed.is_some(), "{line}");
                        let args = windows_args(&l).unwrap();
                        let at = if resumed.is_some() { 2 } else { 1 };
                        assert_eq!(args[at..at + off.len()], off[..]);
                        assert!(!args.iter().any(|a| a.contains("network_proxy") || a.contains("default_permissions")), "{args:?}");
                    }
                }
            }
        }
        // The root Supervisor never takes them
        let supervisor = Launch { profile: "codex", supervisor: true, ..Default::default() };
        assert!(!supervisor.codex_could_take_sockets("macos"));
        // and says what saved rules can do; another agent's session says nothing of them
        assert!(supervisor.effective_mode_on(&[], "macos").unwrap().contains(CODEX_RULES_LEAVE));
        // A Claude launch under a root is not a Codex one
        let claude = Launch { profile: "claude", auto_root: Some("~/work"), settings: "/s", ..Default::default() };
        assert!(!claude.codex_sockets() && claude.claude_uses_auto());
        assert_eq!(claude.effective_mode_on(&[], "macos").unwrap(), "auto (root ~/work)");
        let codex = Launch { profile: "codex", auto_root: Some("~/work"), ..Default::default() };
        assert!(!codex.claude_uses_auto());
    }

    #[test]
    fn codex_passes_xhigh() {
        let text = "id = \"custom@x\"\nversion = 1\nrole = \"custom\"\nadapter = \"codex\"\n[inference]\neffort = \"xhigh\"\n[permissions]\nmode = \"workspace-write\"\n";
        let p = crate::profiles::parse(text, crate::profiles::Origin::Operator).expect("codex takes xhigh");
        let words = adapter("codex").profile_words(&p).unwrap();
        assert!(words.iter().any(|w| w == "model_reasoning_effort='xhigh'"), "{words:?}");
    }

    /// MCR-318: the app learns which agent plans first from the adapter, and
    /// only an adapter with a plan mode says so
    #[test]
    fn the_launch_profile_says_what_the_adapter_expresses_of_plan_first() {
        for a in adapters() {
            assert_eq!(a.profile().plan_first, a.expresses().plan_first, "{}", a.id());
            assert!(!a.expresses().plan_first || a.envelope().surface.rung("plan") == Some(Rung::ReadOnly), "{}", a.id());
        }
        assert!(Claude.expresses().plan_first);
        // Only another adapter's launch is as before, whatever the harness asks
        let codex = Launch { profile: "codex", plan_first: true, ..Default::default() };
        assert_eq!(codex.effective_mode_on(&[], "linux").unwrap(), "workspace-write (adapter default, saved Codex rules can run commands outside the sandbox)");
        assert_eq!(shell_words(&command_line(&codex).unwrap())[..6], ["exec", "codex", "--sandbox", "workspace-write", "--ask-for-approval", "on-request"]);
    }

    /// A bare launch of each agent as the harness makes it: its files under
    /// an absolute config folder, as the service's are
    fn bare_of<'a>(id: &'a str, settings: &'a str, mcp: &'a str) -> Launch<'a> {
        Launch { profile: id, exe: "/x/mcr", settings, mcp, plugin: "/cfg/claude-plugin", note: true, memory: true, agent_session: Some("11111111-2222-3333-4444-555555555555"), ..Default::default() }
    }

    /// MCR-407: every agent's bare launch carries the guard its envelope
    /// declares, on Unix; and an agent with deny lists carries them on a
    /// supervised or root launch too. The deny is the one `Edit` rule, which
    /// covers every file tool: Claude Code warns of a `Write` one (MCR-494)
    #[test]
    fn every_bare_launch_carries_its_guard() {
        with_host_os("macos", || {
            for a in adapters().filter(|a| a.envelope().kind == Kind::Agent) {
                let (settings, mcp) = a.file_names(false, true);
                let (settings, mcp) = (format!("/cfg/{settings}"), format!("/cfg/{mcp}"));
                let l = bare_of(a.id(), &settings, &mcp);
                let line = command_line(&l).unwrap();
                let words = shell_words(&line);
                let env: String = a.env(&l).into_iter().map(|(k, v)| format!("{k}={v}\n")).collect();
                match a.envelope().surface.guard {
                    Guard::DenyRules => {
                        let flag = |r: &str| match a.id() {
                            "qwen" => format!("--exclude-tools={r}"),
                            _ => r.to_string(),
                        };
                        let id = Some("11111111-2222-3333-4444-555555555555");
                        let bare = || bare_of(a.id(), &settings, &mcp);
                        for l in [bare(), Launch { auto_root: Some("~/work"), ..bare() }, Launch { plan_first: true, ..bare() }, Launch { agent_session: None, resume: id, ..bare() }] {
                            let words = shell_words(&command_line(&l).unwrap());
                            if a.id() == "antigravity" {
                                let at = words.iter().position(|w| w == "--settings").unwrap();
                                let s: serde_json::Value = serde_json::from_str(&words[at + 1]).unwrap();
                                assert_eq!(s["permissions"]["deny"], serde_json::json!(["write_file(/cfg)"]), "{words:?}");
                            } else {
                                let guard: Vec<_> = words.iter().filter(|w| w.contains("(//cfg/**)")).collect();
                                assert_eq!(guard, [&flag("Edit(//cfg/**)")], "{}: {words:?}", a.id());
                            }
                        }
                    }
                    Guard::Sandbox => assert_eq!(words[2..4], ["--sandbox", "workspace-write"], "{}", a.id()),
                    Guard::PermissionBestEffort => {
                        assert!(env.contains("\"/cfg/**\":\"deny\"") && env.contains("\"external_directory\":\"ask\""), "{}: {env}", a.id());
                    }
                    Guard::None => panic!("unexpected Guard::None on agent {}", a.id()),
                }
                // Never a word that skips the prompts, and never the Supervisor's tools pre-approved
                for w in &words {
                    assert!(!envelope::NEVER.contains(&w.as_str()), "{}: {w}", a.id());
                }
                assert!(!line.contains("mcp__supervisor") && !line.contains("terminal_write") && !env.contains("terminal_write"), "{}", a.id());
            }
            // Codex's bare line keeps its command's words: they are its bare
            // profile's sandbox words
            let bare = crate::profiles::bare("codex").unwrap().profile;
            assert_eq!(Codex.envelope().command, format!("codex {}", CODEX_BARE.join(" ")));
            assert_eq!(Codex.profile_words(&bare).unwrap()[..4], CODEX_BARE);
            // On Windows no path rule is passed (`config_guard`), as before
            let (settings, mcp) = Claude.file_names(false, true);
            let (settings, mcp) = (format!("/cfg/{settings}"), format!("/cfg/{mcp}"));
            let w = with_host_os("windows", || windows_args(&bare_of("claude", &settings, &mcp))).unwrap();
            assert!(!w.iter().any(|w| w.contains("//cfg")), "{w:?}");
        });
    }

    /// The harness pre-approves its own servers only (`mcr`, and
    /// `mcr-memory` while memory is on), on every launch of an agent that
    /// takes allow rules; the Supervisor's never, so `terminal_write` asks
    /// at each call (MCR-76)
    #[test]
    fn only_the_harness_servers_are_pre_approved() {
        with_host_os("macos", || {
            for a in adapters().filter(|a| a.envelope().surface.mcp_preapprove) {
                for (supervisor, memory) in [(false, false), (false, true), (true, true)] {
                    if supervisor && !a.can_supervise() {
                        continue;
                    }
                    let (settings, mcp) = a.file_names(supervisor, memory);
                    let (settings, mcp) = (format!("/cfg/{settings}"), format!("/cfg/{mcp}"));
                    let l = Launch { supervisor, memory, ..bare_of(a.id(), &settings, &mcp) };
                    let words = shell_words(&command_line(&l).unwrap());
                    if a.id() == "antigravity" {
                        let at = words.iter().position(|w| w == "--settings").unwrap();
                        let s: serde_json::Value = serde_json::from_str(&words[at + 1]).unwrap();
                        assert_eq!(s["permissions"]["allow"], serde_json::json!(["mcp(agent-mcr_mcr/*)"]), "{} supervisor={supervisor} memory={memory}", a.id());
                    } else {
                        let allowed: Vec<&str> = words.iter().filter_map(|w| w.strip_prefix("--allowed-tools=")).chain(words.iter().skip_while(|w| *w != "--allowedTools").skip(1).take_while(|w| !w.starts_with('-')).map(String::as_str)).collect();
                        let mut expected = vec!["mcp__mcr"];
                        if memory {
                            expected.push("mcp__mcr-memory");
                        }
                        assert_eq!(allowed, expected, "{} supervisor={supervisor} memory={memory}", a.id());
                    }
                }
            }
        });
    }

    /// Antigravity's `--mode` is its profile's rung, the bare one
    /// `accept-edits`, on both systems; never `auto` (MCR-407)
    #[test]
    fn antigravity_takes_its_mode_from_the_profile() {
        let l = Launch { profile: "antigravity", exe: "/x/mcr", ..Default::default() };
        assert!(command_line(&l).unwrap().starts_with("exec agy --mode accept-edits"));
        assert_eq!(windows_args(&l).unwrap(), ["agy", "--mode", "accept-edits"]);
        let parse = |mode: &str| crate::profiles::parse(&format!("id = \"custom@agy\"\nversion = 1\nrole = \"custom\"\nadapter = \"antigravity\"\n[permissions]\nmode = \"{mode}\"\n"), crate::profiles::Origin::Operator);
        let plan = parse("plan").unwrap();
        let l = Launch { agent: Some(&plan), ..l };
        assert!(command_line(&l).unwrap().starts_with("exec agy --mode plan"));
        assert_eq!(windows_args(&l).unwrap(), ["agy", "--mode", "plan"]);
        assert_eq!(l.effective_mode(&[]).as_deref(), Some("plan (profile)"));
        for refused in ["auto", "dangerously-skip-permissions", "--dangerously-skip-permissions", "manual"] {
            assert!(parse(refused).is_err(), "{refused}");
        }
    }

    /// OpenCode's rung is its `permission` block (MCR-407, probed with
    /// OpenCode 2.4.5): edits by the rung, the config folder denied after
    /// `*` (the last matching pattern wins), commands, the network and the
    /// world outside the folder asked
    #[test]
    fn opencode_config_holds_the_permission_block_of_its_rung() {
        with_host_os("macos", || {
            let parse = |mode: &str| crate::profiles::parse(&format!("id = \"custom@oc\"\nversion = 1\nrole = \"custom\"\nadapter = \"opencode\"\n[permissions]\nmode = \"{mode}\"\n"), crate::profiles::Origin::Operator);
            let settings = "/cfg/opencode-plugin/index.js";
            for (mode, action) in [(None, "allow"), (Some("edit"), "allow"), (Some("ask"), "ask"), (Some("read-only"), "deny")] {
                let p = mode.map(|m| parse(m).unwrap());
                let l = Launch { profile: "opencode", exe: "/x/mcr", settings, agent: p.as_ref(), ..Default::default() };
                let block = crate::agents::plugins::opencode_permission(&l);
                assert_eq!(block, json!({ "edit": { "*": action, "/cfg/**": "deny" }, "bash": "ask", "shell": "ask", "webfetch": "ask", "external_directory": "ask" }), "{mode:?}");
                let text = block.to_string();
                assert!(text.find("\"*\"").unwrap() < text.find("\"/cfg/**\"").unwrap(), "the deny comes last: {text}");
                let env = adapter("opencode").env(&l);
                assert!(env[0].1.contains(&format!("\"permission\":{text}")), "{env:?}");
            }
            // A folder its patterns cannot name refuses the launch, and the block
            // never allows edits without the deny (MCR-407 P1-3): a wildcard,
            // which OpenCode cannot escape; a bracket it can (P2-8)
            let l = Launch { profile: "opencode", exe: "/x/mcr", settings: "/c*g/opencode-plugin/index.js", ..Default::default() };
            assert!(command_line(&l).unwrap_err().contains("cannot be written as the best-effort deny rule (MCR-442) for OpenCode"));
            assert!(with_host_os("windows", || windows_args(&l)).is_ok(), "on Windows no deny is written, as before");
            assert_eq!(crate::agents::plugins::opencode_permission(&l)["edit"], "ask");
            assert_eq!(crate::agents::plugins::opencode_permission(&l)["external_directory"], "ask");
            for refused in ["auto", "--auto", "yolo", "allow"] {
                assert!(parse(refused).is_err(), "{refused}");
            }
        });
    }

    /// MCR-407 B: a role without a mode on OpenCode or Antigravity starts on
    /// the bare rung with every guard the bare launch carries, and its
    /// effective mode says it is the default
    #[test]
    fn a_role_without_a_mode_starts_like_the_bare_launch() {
        with_host_os("macos", || {
            for a in adapters().filter(|a| a.envelope().surface.mode_optional) {
                let p = crate::profiles::parse(&format!("id = \"custom@old\"\nversion = 1\nrole = \"custom\"\nadapter = \"{}\"\n", a.id()), crate::profiles::Origin::Operator).unwrap();
                let (settings, mcp) = a.file_names(false, true);
                let (settings, mcp) = (format!("/cfg/{settings}"), format!("/cfg/{mcp}"));
                let bare = bare_of(a.id(), &settings, &mcp);
                let role = Launch { agent: Some(&p), ..bare_of(a.id(), &settings, &mcp) };
                assert_eq!(role.rung_word(), a.envelope().surface.bare_word(), "{}", a.id());
                assert_eq!(command_line(&role).unwrap(), command_line(&bare).unwrap(), "{}", a.id());
                assert_eq!(a.env(&role), a.env(&bare), "{}", a.id());
                assert_eq!(windows_args(&role).unwrap(), windows_args(&bare).unwrap(), "{}", a.id());
                let word = a.envelope().surface.bare_word().unwrap();
                assert_eq!(role.effective_mode(&[]), Some(format!("{word} (adapter default)")), "{}", a.id());
            }
            // The guard is there: OpenCode's block, Antigravity's accept-edits
            let p = crate::profiles::parse("id = \"custom@old\"\nversion = 1\nrole = \"custom\"\nadapter = \"opencode\"\n", crate::profiles::Origin::Operator).unwrap();
            let l = Launch { profile: "opencode", exe: "/x/mcr", settings: "/cfg/opencode-plugin/index.js", agent: Some(&p), ..Default::default() };
            assert_eq!(crate::agents::plugins::opencode_permission(&l)["edit"], json!({ "*": "allow", "/cfg/**": "deny" }));
            let p = crate::profiles::parse("id = \"custom@old\"\nversion = 1\nrole = \"custom\"\nadapter = \"antigravity\"\n", crate::profiles::Origin::Operator).unwrap();
            let l = Launch { profile: "antigravity", exe: "/x/mcr", agent: Some(&p), ..Default::default() };
            assert!(command_line(&l).unwrap().starts_with("exec agy --mode accept-edits"));
        });
    }

    /// MCR-407 P1-2: the ordinary OpenCode line gives OpenCode its config as
    /// an argument of an absolute `env`, after the login shell's startup
    /// files, so a config the person's startup sets never stands in for it,
    /// not even one it made readonly (review round 2); the endpoint line
    /// passes it to `env -i`. The value is the launch's own, with no key
    #[test]
    fn opencode_sets_its_config_after_the_shells_startup() {
        with_host_os("macos", || {
            let l = bare_of("opencode", "/cfg/opencode-plugin/index.js", "");
            let line = command_line(&l).unwrap();
            let config = adapter("opencode").env(&l).into_iter().find(|(k, _)| *k == "OPENCODE_CONFIG_CONTENT").unwrap().1;
            assert!(line.starts_with(&format!("exec /usr/bin/env OPENCODE_CONFIG_CONTENT={} opencode --standalone", sh(&config))), "{line}");
            assert!(config.contains("\"permission\"") && config.contains("\"/cfg/**\":\"deny\""), "{config}");
            // What runs in the shell: one exec of `env`, the assignment its argument
            let words = shell_words(&line);
            assert_eq!(words[0..4], ["exec".to_string(), "/usr/bin/env".into(), format!("OPENCODE_CONFIG_CONTENT={config}"), "opencode".into()]);
            for secret in ["sk-", "Bearer", "apiKey\":\"sk"] {
                assert!(!line.contains(secret), "{secret}");
            }
        });
    }

    /// The same line run by a shell whose startup exported a config of its
    /// own and made it readonly: the program started gets the launch's
    /// config, never that one (review round 2, P1-2). A `/bin/sh` that
    /// prints the variable stands in for OpenCode
    #[cfg(unix)]
    #[test]
    fn a_readonly_config_from_the_shells_startup_never_reaches_opencode() {
        with_host_os("macos", || {
            let l = bare_of("opencode", "/cfg/opencode-plugin/index.js", "");
            let config = adapter("opencode").env(&l).into_iter().find(|(k, _)| *k == "OPENCODE_CONFIG_CONTENT").unwrap().1;
            let probe = "/bin/sh -c 'printf %s \"$OPENCODE_CONFIG_CONTENT\"' probe";
            let line = adapter("opencode").command_line(probe, &l).unwrap();
            let startup = "OPENCODE_CONFIG_CONTENT='{\"theirs\":true}'; export OPENCODE_CONFIG_CONTENT; readonly OPENCODE_CONFIG_CONTENT";
            for shell in ["/bin/sh", "/bin/bash"].iter().filter(|s| Path::new(s).exists()) {
                let out = std::process::Command::new(shell).arg("-c").arg(format!("{startup}; {line}")).env_remove("OPENCODE_CONFIG_CONTENT").output().unwrap();
                assert!(out.status.success(), "{shell}: {}", String::from_utf8_lossy(&out.stderr));
                assert_eq!(String::from_utf8_lossy(&out.stdout), config, "{shell}");
                // The line before this fix: the readonly variable won
                let export = format!("export OPENCODE_CONFIG_CONTENT={}; exec {probe}", sh(&config));
                let out = std::process::Command::new(shell).arg("-c").arg(format!("{startup}; {export}")).output().unwrap();
                assert_ne!(String::from_utf8_lossy(&out.stdout), config, "{shell}: the old line is the failure this guards");
            }
        });
    }
}
