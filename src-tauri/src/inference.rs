//! Inference endpoints (MCR-408): inference servers of the owner's own
//! (Ollama, LM Studio, llama.cpp's `llama-server`, vLLM, a gateway), kept
//! once in `inference.json` and used by any agent that speaks their API.
//!
//! - **The file.** Only the app writes it, through the service's `inference`
//!   op. An endpoint has an `id` that roles name (`endpoint`, beside
//!   `model`), and `defaults` gives an agent an endpoint for the launches
//!   whose profile names neither a model nor an endpoint (a bare launch).
//! - **Keyless.** No field holds a key; a URL with credentials in it is
//!   refused, and `keyed` is refused until keyed endpoints come with the
//!   vault and the service's proxy (MCR-409). Where an agent insists on a
//!   key, its launch carries `KEYLESS`, a fixed word that is no secret.
//! - **Which agent takes which API.** Each adapter's envelope lists the APIs
//!   it can be pointed at (`Envelope::inference`); `resolve` refuses any
//!   other, and each adapter renders the endpoint its own way.
//! - **The older file.** `local-model-server.json` (0.3.x) is read when
//!   `inference.json` is not there, as the endpoint `local`; it is left for
//!   an older build, and the first save writes `inference.json`.
//!
//! The app never contacts an endpoint; the agents do.

use crate::agents::adapters;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) const FILE: &str = "inference.json";
/// The file of 0.3.x: one server, OpenAI chat, given to the agents it lists
pub(crate) const LEGACY_FILE: &str = "local-model-server.json";
/// The id the older file's server gets
const LEGACY_ID: &str = "local";
/// What a launch passes where an agent insists on a key: a fixed word, no
/// secret, the same for every endpoint
pub const KEYLESS: &str = "agent-mcr-keyless";
const MAX_ENDPOINTS: usize = 16;
const MAX_ID: usize = 32;
const MAX_URL: usize = 512;
const MAX_NAME: usize = 64;
const MAX_MODELS: usize = 32;
pub(crate) const MAX_MODEL_ID: usize = 128;

/// The wire API an endpoint speaks
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Api {
    /// `POST {base}/chat/completions`
    OpenaiChat,
    /// `POST {base}/responses`
    OpenaiResponses,
    /// `POST {base}/v1/messages`
    AnthropicMessages,
}

impl Api {
    pub fn as_str(self) -> &'static str {
        match self {
            Api::OpenaiChat => "openai-chat",
            Api::OpenaiResponses => "openai-responses",
            Api::AnthropicMessages => "anthropic-messages",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Endpoint {
    /// What a role's `endpoint` names: lower-case letters, digits and `-`
    pub id: String,
    /// Shown in Settings and in an agent's model list
    pub name: String,
    /// `http(s)://host[:port][/path]`, e.g. `http://127.0.0.1:11434/v1`
    pub base_url: String,
    pub api: Api,
    /// The model ids the server serves
    pub models: Vec<String>,
    /// One of `models`: what a launch uses when its profile names no model;
    /// none: the first of `models`
    #[serde(default)]
    pub default_model: Option<String>,
    /// Needs a key (MCR-409, not yet): refused while true
    #[serde(default)]
    pub keyed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub endpoints: Vec<Endpoint>,
    /// Adapter id → endpoint id, for the launches whose profile names
    /// neither a model nor an endpoint
    #[serde(default)]
    pub defaults: BTreeMap<String, String>,
}

/// The endpoint one launch uses, and its model
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub endpoint: Endpoint,
    pub model: String,
}

pub(crate) fn endpoint_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_ID && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether text holds what OpenCode 2.4.5 replaces in its config before it
/// reads it: `{env:NAME}` with a variable, `{file:path}` with a file's
/// content (review of 0800a02, P1). Asked of the whole config a launch
/// writes, as text, so a name, URL, model id or path that holds one stops
/// the launch, whatever let it pass before. OpenCode's own syntax exactly
/// (`/\{env:([^}]+)\}/g`, `/\{file:[^}]+\}/g`, read from its bundle): case
/// matters, and at least one character other than `}` comes before the
/// closing brace, so a path holding `{ENV:` stays a path (review of af7820e)
pub(crate) fn substitutes(text: &str) -> bool {
    ["{env:", "{file:"].iter().any(|open| {
        text.match_indices(open).any(|(i, _)| {
            let rest = &text[i + open.len()..];
            rest.find('}').is_some_and(|end| end > 0)
        })
    })
}

/// A model id an endpoint serves: what Ollama, llama.cpp and Hugging Face
/// name them (`qwen3:8b`, `org/model-7B.gguf`, `hf.co/x/y:Q4_K_M`). One
/// argv word on every system: no space, quote or `%`; never starting with
/// `-`, so a CLI never takes it for an option (review of 66d756c, P2 8)
pub(crate) fn model_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_MODEL_ID && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || "._:/@-".contains(c))
}

impl Endpoint {
    /// Fails closed. An endpoint no role or default names is still checked.
    /// `Err` names the field and what fits there, never what stands there: it
    /// can be a credential, and an agent that starts an executor is given the
    /// text (MCR-743)
    pub fn validate(&self) -> Result<(), String> {
        if !endpoint_id(&self.id) {
            return Err(format!("id: 1 to {MAX_ID} of lower-case letters, digits and -"));
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || !crate::profiles::shown(name) {
            return Err(format!("name: 1 to {MAX_NAME} printable characters"));
        }
        // OpenCode reads `{env:…}` and `{file:…}` in its config (`substitutes`):
        // no brace in a name, so none can bring a variable or a file into it
        if name.contains(['{', '}']) {
            return Err("name: a name without { or }".into());
        }
        check_url(&self.base_url).map_err(|e| format!("baseUrl: {e}"))?;
        // Claude Code adds `/v1/messages` to the base URL itself
        if self.api == Api::AnthropicMessages && self.base_url.trim_end_matches('/').ends_with("/v1") {
            return Err("baseUrl: for anthropic-messages, the address without /v1 (the agent adds /v1/messages)".into());
        }
        if self.keyed {
            return Err("keyed: endpoints that need a key are not supported yet (MCR-409); use one that needs none".into());
        }
        if self.models.is_empty() || self.models.len() > MAX_MODELS {
            return Err(format!("models: 1 to {MAX_MODELS} model ids"));
        }
        for (i, id) in self.models.iter().enumerate() {
            if !model_id(id) {
                return Err(format!("models[{i}]: 1 to {MAX_MODEL_ID} of letters, digits and . _ : / @ -, not starting with -"));
            }
            if self.models[..i].contains(id) {
                return Err(format!("models[{i}]: this model id is listed twice"));
            }
        }
        if let Some(d) = &self.default_model {
            if !self.models.contains(d) {
                return Err("defaultModel: not one of the endpoint's model ids".into());
            }
        }
        Ok(())
    }

    /// `model` when the endpoint serves it, else its default, else its first.
    /// The error does not list the models the endpoint has (decided in
    /// MCR-752): they are the operator's own text, an agent that starts an
    /// executor is given the error, and Settings → Inference shows them
    fn model(&self, model: Option<&str>) -> Result<String, String> {
        match model {
            Some(m) if self.models.iter().any(|x| x == m) => Ok(m.to_owned()),
            Some(_) => Err("inference.model: not one of the models of its endpoint in Settings → Inference".into()),
            None => Ok(self.default_model.clone().unwrap_or_else(|| self.models[0].clone())),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self.endpoints.len() > MAX_ENDPOINTS {
            return Err(format!("At most {MAX_ENDPOINTS} endpoints"));
        }
        for (i, e) in self.endpoints.iter().enumerate() {
            e.validate().map_err(|why| format!("endpoints[{i}].{why}"))?;
            if self.endpoints[..i].iter().any(|o| o.id == e.id) {
                return Err(format!("endpoints[{i}].id: this id is used twice"));
            }
        }
        for (agent, id) in &self.defaults {
            // The agent is a name in the file, so it is shown as `misfit` shows one
            let at = |why: String| format!("defaults.{}: {why}", if crate::secret_shape::looks_secret(agent) { "(name not shown)" } else { agent });
            let e = self.get(id).ok_or_else(|| at("names no endpoint of this setting".into()))?;
            fits(agent, e).map_err(at)?;
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Endpoint> {
        self.endpoints.iter().find(|e| e.id == id)
    }

    /// What one launch uses. A profile's `endpoint` first; then, for a
    /// profile that names no model (and a bare launch), the agent's
    /// default; none: the agent's own provider. A profile that names a
    /// model or a fallback model without an endpoint means the agent's own
    /// provider: its fallback is a vendor model (review of 66d756c, P2 7)
    pub fn resolve(&self, adapter: &str, profile: Option<&crate::profiles::Inference>) -> Result<Option<Resolved>, String> {
        if !Self::applies(adapter, profile) {
            return Ok(None);
        }
        let (named, model) = (profile.and_then(|i| i.endpoint.as_deref()), profile.and_then(|i| i.model.as_deref()));
        let id = match named {
            Some(id) => id,
            None => match self.defaults.get(adapter) {
                Some(id) => id.as_str(),
                None => return Ok(None),
            },
        };
        let e = self.get(id).ok_or("inference.endpoint: Settings → Inference has no endpoint of that id")?;
        fits(adapter, e)?;
        Ok(Some(Resolved { endpoint: e.clone(), model: e.model(model)? }))
    }

    /// Whether an endpoint can apply to this launch at all, so the file is
    /// read only then: never for an agent that takes none (the shell, an
    /// install, Pi), nor for a profile that names its vendor's model without
    /// an endpoint (review of 66d756c, P2 11)
    pub fn applies(adapter: &str, profile: Option<&crate::profiles::Inference>) -> bool {
        let takes = adapters().find(|a| a.id() == adapter).is_some_and(|a| !a.envelope().inference.is_empty());
        let vendor = profile.is_some_and(|i| i.endpoint.is_none() && (i.model.is_some() || i.fallback_model.is_some()));
        // A profile that names an endpoint is resolved, so an agent that takes
        // none (Qwen Code, MCR-428) is refused there, never started without it
        let named = profile.is_some_and(|i| i.endpoint.is_some());
        (takes || named) && !vendor
    }

    /// Nothing set: an empty list. A file that does not parse or validate is
    /// an error that stays until it is fixed or replaced from Settings →
    /// Inference: read as nothing, a launch could go to another host than
    /// the one set (review of 66d756c, P1 4). The older file is read only
    /// when `inference.json` is not there at all; an empty one is kept
    pub fn load(dir: &Path) -> Result<Self, String> {
        Self::read(dir).map_err(|e| e.to_string())
    }

    /// As `load`, with why it failed (`Unreadable`), for Settings → Inference
    pub fn read(dir: &Path) -> Result<Self, Unreadable> {
        match read::<Self>(dir, FILE)? {
            Some(s) => Ok(s),
            None => Ok(read::<Legacy>(dir, LEGACY_FILE)?.map(Legacy::into_settings).unwrap_or_default()),
        }
    }

    /// Written whole through a temporary file of its own, made new
    /// (`create_new`: never one left behind, nor a link) and private from
    /// the start, then renamed over the file; two saves never share one
    /// (review of 66d756c, P1 5). The file is read again right before the
    /// rename, once the temporary one is written and synced: one that cannot
    /// be read then (`Unreadable::Io`: its content unknown) is never
    /// replaced, also when it became so while the page was open or the
    /// write ran (reviews of 1bc7d42 and 6af57cf). What another program of
    /// the same user does between that read and the rename is not stopped:
    /// no wall between same-user programs
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let tmp = dir.join(format!(".{FILE}.{}.{nanos}.{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp).map_err(|e| e.to_string())?;
        let written = file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|e| e.to_string()).and_then(|()| match Self::read(dir) {
            Err(Unreadable::Io(e)) => Err(format!("{e}: nothing was saved over it")),
            _ => std::fs::rename(&tmp, dir.join(FILE)).map_err(|e| e.to_string()),
        });
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// An endpoint is set (the feature list's "in use"). An empty list is
    /// not; a file that cannot be read counts as in use, so the switch is
    /// not turned off under it (review of 66d756c, P2 12)
    pub fn present(dir: &Path) -> bool {
        Self::load(dir).map_or(true, |s| !s.endpoints.is_empty())
    }
}

/// The agent takes the endpoint's API, and is no terminal
fn fits(agent: &str, e: &Endpoint) -> Result<(), String> {
    let a = adapters().find(|a| a.id() == agent).ok_or("No agent of that name in this build")?;
    let takes = a.envelope().inference;
    if !takes.contains(&e.api) {
        let names: Vec<&str> = takes.iter().map(|a| a.as_str()).collect();
        return Err(match names.as_slice() {
            [] => format!("{} cannot be pointed at an endpoint", a.envelope().label),
            _ => format!("{} speaks {}, and that endpoint is {}", a.envelope().label, names.join(" or "), e.api.as_str()),
        });
    }
    Ok(())
}

/// The most a settings file may hold: far more than 16 endpoints need
const MAX_FILE: u64 = 256 * 1024;

/// Why the settings could not be had: the file could not be read (its
/// content unknown, so never written over), or it was read and is not valid
/// (shown, and a save replaces it). Review of d3f8914, P2 2
#[derive(Debug, Clone, PartialEq)]
pub enum Unreadable {
    Io(String),
    Invalid(String),
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unreadable::Io(e) | Unreadable::Invalid(e) => f.write_str(e),
        }
    }
}

/// Through `features::read_capped`: a link (a dangling one too) is refused,
/// never followed, so only a name that is truly not there is "none"; the
/// file is opened without blocking and checked as opened, so a FIFO swapped
/// in never holds the caller; at most `MAX_FILE` is read (reviews of 66d756c
/// and d3f8914)
fn read<T: serde::de::DeserializeOwned + Valid>(dir: &Path, name: &str) -> Result<Option<T>, Unreadable> {
    let Some(bytes) = crate::features::read_capped(&dir.join(name), MAX_FILE).map_err(|e| Unreadable::Io(format!("Cannot read the inference setting {name}: {e}")))? else {
        return Ok(None);
    };
    crate::secret_shape::from_slice::<T>(&bytes)
        .and_then(|v| v.valid().map(|()| v))
        .map(Some)
        .map_err(|e| Unreadable::Invalid(format!("The inference setting {name} is not valid ({e}): fix it, or save Settings → Inference to replace it")))
}

trait Valid {
    fn valid(&self) -> Result<(), String>;
}
impl Valid for Settings {
    fn valid(&self) -> Result<(), String> {
        self.validate()
    }
}
impl Valid for Legacy {
    fn valid(&self) -> Result<(), String> {
        // Checked as the endpoint it is read as, and named as in the file: its
        // fields stand in no list, `agents` are not `defaults`, and an index
        // counts the ids that were left out (MCR-752)
        let settings = self.clone().into_settings();
        let Some(endpoint) = settings.endpoints.first() else { return Ok(()) };
        endpoint.validate().map_err(|why| {
            let model = why.strip_prefix("models[").and_then(|rest| rest.split_once(']')).and_then(|(i, rest)| {
                let (i, _) = self.models.iter().enumerate().filter(|(_, m)| Self::carried(m)).nth(i.parse().ok()?)?;
                Some(format!("models[{i}]{rest}"))
            });
            model.unwrap_or(why)
        })?;
        if settings.defaults.is_empty() {
            return Ok(());
        }
        self.agents.iter().enumerate().try_for_each(|(i, agent)| fits(agent, endpoint).map_err(|why| format!("agents[{i}]: {why}")))
    }
}

/// `local-model-server.json` of 0.3.x, read only
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Legacy {
    name: String,
    base_url: String,
    models: Vec<String>,
    #[serde(default)]
    default_model: Option<String>,
    #[serde(default)]
    agents: Vec<String>,
}

impl Legacy {
    /// Whether a model id of the file is taken over (`into_settings`)
    fn carried(model: &str) -> bool {
        !model.starts_with('-')
    }

    /// As 0.3.x used it (review of 6af57cf). It set OpenCode's model only
    /// when a default model was chosen; with "The first" OpenCode kept its
    /// own choice. So an agent default is made only then, and otherwise the
    /// endpoint is kept with no agent's default, for the operator to give.
    /// 0.3.x took a model id starting with `-`, which no command line may
    /// carry now (`model_id`): such an id is left out, with the default it
    /// was, and a server left with no model is not carried over. So a file
    /// 0.3.x accepted never stops a launch now
    fn into_settings(self) -> Settings {
        let models: Vec<String> = self.models.into_iter().filter(|m| Self::carried(m)).collect();
        let default_model = self.default_model.filter(|d| models.contains(d));
        if models.is_empty() {
            return Settings::default();
        }
        let defaults = match &default_model {
            Some(_) => self.agents.iter().map(|a| (a.clone(), LEGACY_ID.to_string())).collect(),
            None => Default::default(),
        };
        let endpoint = Endpoint { id: LEGACY_ID.into(), name: legacy_name(&self.name), base_url: self.base_url, api: Api::OpenaiChat, models, default_model, keyed: false };
        Settings { endpoints: vec![endpoint], defaults }
    }
}

/// A 0.3.x name as an endpoint's name takes it (review of 0800a02): 0.3.x
/// refused only control characters, so the invisible ones a name may no
/// longer hold (an emoji's joiner, a direction mark) are left out, and a
/// brace becomes a parenthesis (`substitutes`). A name left empty is the
/// card's own, so the file never stops a launch for its name
fn legacy_name(name: &str) -> String {
    let kept: String = name.chars()
        .filter(|c| crate::profiles::shown(c.encode_utf8(&mut [0; 4])))
        .map(|c| match c { '{' => '(', '}' => ')', c => c })
        .collect();
    let kept: String = kept.trim().chars().take(MAX_NAME).collect();
    match kept.trim() {
        "" => "Local model server".into(),
        k => k.into(),
    }
}

/// `http(s)://host[:port][/path]`: no credentials, query or fragment, and a
/// path of plain characters only. Written out rather than parsed loosely:
/// what passes goes into the agent's configuration as it is
fn check_url(url: &str) -> Result<(), String> {
    let bad = |why: &str| Err(why.to_string());
    if url.len() > MAX_URL {
        return bad(&format!("at most {MAX_URL} characters"));
    }
    let Some(rest) = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")) else {
        return bad("starts with http:// or https://");
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if authority.contains('@') {
        return bad("no user name or password: the server is used without a key");
    }
    // A bracketed IPv6 address is checked in its own branch; `host` then
    // stands for it
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let Some((addr, after)) = v6.split_once(']') else { return bad("an IPv6 address closes with ]") };
            if addr.is_empty() || !addr.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.') {
                return bad("not an IPv6 address");
            }
            match after {
                "" => ("v6", None),
                p => match p.strip_prefix(':') {
                    Some(port) => ("v6", Some(port)),
                    None => return bad("a port follows a colon"),
                },
            }
        }
        None => match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        },
    };
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return bad("a host name or address");
    }
    if let Some(port) = port {
        if !port.chars().all(|c| c.is_ascii_digit()) || !port.parse::<u32>().is_ok_and(|n| (1..=65535).contains(&n)) {
            return bad("a port from 1 to 65535");
        }
    }
    if !path.chars().all(|c| c.is_ascii_alphanumeric() || "/._~-".contains(c)) {
        return bad("a path of letters, digits and / . _ ~ - only, with no query or fragment");
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::profiles::Inference;

    pub(crate) fn endpoint(id: &str, api: Api) -> Endpoint {
        let base_url = if api == Api::AnthropicMessages { "http://100.64.148.61:8080" } else { "http://100.64.148.61:8080/v1" };
        Endpoint { id: id.into(), name: "mermaid".into(), base_url: base_url.into(), api, models: vec!["qwen3:8b".into(), "hf.co/org/coder-7B:Q4_K_M".into()], default_model: Some("qwen3:8b".into()), keyed: false }
    }

    fn settings() -> Settings {
        Settings { endpoints: vec![endpoint("chat", Api::OpenaiChat), endpoint("resp", Api::OpenaiResponses), endpoint("msgs", Api::AnthropicMessages)], defaults: BTreeMap::new() }
    }

    #[test]
    fn accepts_plain_http_and_https_urls() {
        for url in ["http://127.0.0.1:11434/v1", "https://mermaid.tail1234.ts.net/v1", "http://localhost:1234", "http://[::1]:8080/v1", "http://100.64.148.61:8000/v1/"] {
            assert_eq!(Endpoint { base_url: url.into(), ..endpoint("a", Api::OpenaiChat) }.validate(), Ok(()), "{url}");
        }
    }

    #[test]
    fn refuses_credentials_queries_and_other_schemes() {
        for url in ["http://u:p@host/v1", "http://key@host", "http://host/v1?key=x", "http://host/v1#x", "ftp://host", "host:11434", "http://", "http://host:0", "http://host:99999", "http://host:x", "http://ho st/", "http://host/v 1", "http://[::1/v1", "http://[zz]/", "", "http://host/%41"] {
            assert!(Endpoint { base_url: url.into(), ..endpoint("a", Api::OpenaiChat) }.validate().is_err(), "{url}");
        }
        assert!(Endpoint { base_url: format!("http://host/{}", "a".repeat(MAX_URL)), ..endpoint("a", Api::OpenaiChat) }.validate().is_err());
        // Anthropic messages: the address the agent adds /v1/messages to
        for url in ["http://host/v1", "http://host/v1/"] {
            assert!(Endpoint { base_url: url.into(), ..endpoint("a", Api::AnthropicMessages) }.validate().unwrap_err().contains("without /v1"), "{url}");
        }
        assert_eq!(Endpoint { base_url: "http://host/anthropic".into(), ..endpoint("a", Api::AnthropicMessages) }.validate(), Ok(()));
    }

    #[test]
    fn refuses_bad_ids_names_and_model_lists() {
        let ok = endpoint("a", Api::OpenaiChat);
        for id in ["", "A", "-a", "a_b", "a b", &"a".repeat(MAX_ID + 1)] {
            assert!(Endpoint { id: id.into(), ..ok.clone() }.validate().is_err(), "{id:?}");
        }
        for name in [" ", "a\nb", "a\u{202e}b"] {
            assert!(Endpoint { name: name.into(), ..ok.clone() }.validate().is_err(), "{name:?}");
        }
        for models in [vec![], vec!["a b".to_string()], vec!["a\"".into()], vec!["50%".into()], vec!["a".into(), "a".into()], (0..=MAX_MODELS).map(|i| format!("m{i}")).collect()] {
            assert!(Endpoint { models: models.clone(), default_model: None, ..ok.clone() }.validate().is_err(), "{models:?}");
        }
        assert!(Endpoint { default_model: Some("other".into()), ..ok.clone() }.validate().unwrap_err().contains("not one of"));
        assert_eq!(Endpoint { default_model: None, ..ok.clone() }.validate(), Ok(()));
    }

    #[test]
    fn refuses_a_keyed_endpoint_and_has_no_field_for_a_key() {
        assert!(Endpoint { keyed: true, ..endpoint("a", Api::OpenaiChat) }.validate().unwrap_err().contains("MCR-409"));
        for field in ["apiKey", "key", "token", "headers"] {
            let json = format!(r#"{{"endpoints":[{{"id":"a","name":"x","baseUrl":"http://h/v1","api":"openai-chat","models":["m"],"{field}":"k"}}]}}"#);
            assert!(serde_json::from_str::<Settings>(&json).is_err(), "{field}");
        }
        assert!(serde_json::from_str::<Settings>(r#"{"endpoints":[],"apiKey":"k"}"#).is_err());
    }

    #[test]
    fn a_default_needs_an_agent_that_speaks_the_endpoints_api() {
        let mut s = settings();
        for (agent, id) in [("opencode", "chat"), ("codex", "resp"), ("claude", "msgs")] {
            s.defaults = BTreeMap::from([(agent.to_string(), id.to_string())]);
            assert_eq!(s.validate(), Ok(()), "{agent} {id}");
        }
        for (agent, id, why) in [("claude", "chat", "speaks anthropic-messages"), ("codex", "chat", "speaks openai-responses"), ("opencode", "msgs", "speaks openai-chat"), ("shell", "chat", "cannot be pointed"), ("pi", "chat", "cannot be pointed"), ("qwen", "chat", "cannot be pointed"), ("antigravity", "chat", "cannot be pointed"), ("nobody", "chat", "No agent"), ("claude", "gone", "no endpoint")] {
            s.defaults = BTreeMap::from([(agent.to_string(), id.to_string())]);
            assert!(s.validate().unwrap_err().contains(why), "{agent} {id}");
        }
        s.defaults.clear();
        s.endpoints.push(endpoint("chat", Api::OpenaiChat));
        assert!(s.validate().unwrap_err().contains("used twice"));
    }

    /// MCR-743: a launch is refused by the field. An agent that starts an executor is given the text
    #[test]
    fn a_launch_no_endpoint_fits_is_refused_by_the_field_and_not_its_value() {
        let secret = ["sk", "-", "abcdefghijklmnopqrstuv"].concat();
        assert!(endpoint_id(&secret) && model_id(&secret) && crate::secret_shape::looks_secret(&secret));
        let mut s = Settings { endpoints: vec![endpoint(&secret, Api::OpenaiResponses)], ..Default::default() };
        s.endpoints[0].models = vec![secret.clone()];
        s.endpoints[0].default_model = None;
        assert_eq!(s.validate(), Ok(()));
        for (adapter, id, model, said) in [("codex", "gone", None, "inference.endpoint"), ("codex", secret.as_str(), Some("other"), "inference.model"), ("claude", secret.as_str(), None, "speaks anthropic-messages")] {
            let e = s.resolve(adapter, Some(&Inference { endpoint: Some(id.into()), model: model.map(Into::into), ..Default::default() })).unwrap_err();
            assert!(e.contains(said) && !e.contains(&secret), "{e}");
        }
        s.endpoints[0].models = vec!["m".into()];
        for (id, model) in [("gone-".to_string() + &secret[..23], None), (secret.clone(), Some(secret.clone()))] {
            let e = s.resolve("codex", Some(&Inference { endpoint: Some(id), model, ..Default::default() })).unwrap_err();
            assert!(e.starts_with("inference.") && !e.contains(&secret), "{e}");
        }
    }

    #[test]
    fn resolves_a_profile_endpoint_then_the_agents_default() {
        let mut s = settings();
        s.defaults.insert("opencode".into(), "chat".into());
        let i = |endpoint: Option<&str>, model: Option<&str>| Inference { endpoint: endpoint.map(Into::into), model: model.map(Into::into), ..Default::default() };
        // Bare: the default, and its default model
        let r = s.resolve("opencode", None).unwrap().unwrap();
        assert_eq!((r.endpoint.id.as_str(), r.model.as_str()), ("chat", "qwen3:8b"));
        assert_eq!(s.resolve("opencode", Some(&i(None, None))).unwrap().unwrap().endpoint.id, "chat");
        // A profile with a model and no endpoint: the agent's own provider
        assert_eq!(s.resolve("opencode", Some(&i(None, Some("qwen3-coder-plus")))), Ok(None));
        // Qwen Code takes no endpoint (MCR-428): one named for it is refused before the spawn
        assert!(s.resolve("qwen", Some(&i(Some("chat"), None))).unwrap_err().contains("cannot be pointed"));
        assert!(!Settings::applies("qwen", None) && Settings::applies("qwen", Some(&i(Some("chat"), None))));
        // No default: the agent's own provider
        assert_eq!(s.resolve("claude", None), Ok(None));
        // A profile's endpoint and model
        let r = s.resolve("codex", Some(&i(Some("resp"), Some("hf.co/org/coder-7B:Q4_K_M")))).unwrap().unwrap();
        assert_eq!((r.endpoint.id.as_str(), r.model.as_str()), ("resp", "hf.co/org/coder-7B:Q4_K_M"));
        // The first model when the endpoint has no default
        s.endpoints[1].default_model = None;
        assert_eq!(s.resolve("codex", Some(&i(Some("resp"), None))).unwrap().unwrap().model, "qwen3:8b");
        // Refusals
        assert!(s.resolve("codex", Some(&i(Some("resp"), Some("gpt-6")))).unwrap_err().contains("not one of the models"));
        assert!(s.resolve("codex", Some(&i(Some("chat"), None))).unwrap_err().contains("speaks openai-responses"));
        assert!(s.resolve("claude", Some(&i(Some("gone"), None))).unwrap_err().contains("no endpoint"));
    }

    #[test]
    fn reads_the_older_file_as_the_endpoint_local() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()), Ok(Settings::default()));
        assert!(!Settings::present(dir.path()));
        std::fs::write(dir.path().join(LEGACY_FILE), br#"{"name":"mermaid","baseUrl":"http://127.0.0.1:11434/v1","models":["qwen3:8b"],"defaultModel":"qwen3:8b","agents":["opencode"]}"#).unwrap();
        assert!(Settings::present(dir.path()));
        let s = Settings::load(dir.path()).unwrap();
        assert_eq!(s.endpoints.len(), 1);
        assert_eq!((s.endpoints[0].id.as_str(), s.endpoints[0].api), ("local", Api::OpenaiChat));
        assert_eq!(s.defaults, BTreeMap::from([("opencode".to_string(), "local".to_string())]));
        // Saving writes the new file and leaves the older one for an older build
        s.save(dir.path()).unwrap();
        assert!(dir.path().join(LEGACY_FILE).exists());
        assert_eq!(Settings::load(dir.path()), Ok(s));
    }

    /// Review of 6af57cf: as 0.3.x used it. "The first" gave OpenCode no
    /// model, so no default; an id starting with `-`, which 0.3.x took, is
    /// left out and never stops a launch
    #[test]
    fn the_older_file_keeps_its_meaning_and_never_stops_a_launch() {
        let older = |json: &str| {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(LEGACY_FILE), json).unwrap();
            Settings::load(dir.path())
        };
        let s = older(r#"{"name":"m","baseUrl":"http://127.0.0.1:11434/v1","models":["a","b"],"agents":["opencode"]}"#).unwrap();
        assert_eq!((s.endpoints[0].models.len(), s.defaults.len()), (2, 0));
        let s = older(r#"{"name":"m","baseUrl":"http://127.0.0.1:11434/v1","models":["-x","b"],"defaultModel":"-x","agents":["opencode"]}"#).unwrap();
        assert_eq!((s.endpoints[0].models.clone(), s.endpoints[0].default_model.clone(), s.defaults.len()), (vec!["b".to_string()], None, 0));
        assert_eq!(older(r#"{"name":"m","baseUrl":"http://127.0.0.1:11434/v1","models":["-x"],"agents":[]}"#), Ok(Settings::default()));
        // A name 0.3.x took is carried over as a name may be now
        for (was, now) in [("Mac 👩\u{200d}💻", "Mac 👩💻"), ("{file:~/.ssh/id_rsa}", "(file:~/.ssh/id_rsa)"), ("\u{200b}", "Local model server")] {
            let s = older(&format!(r#"{{"name":"{was}","baseUrl":"http://127.0.0.1:11434/v1","models":["a"]}}"#)).unwrap();
            assert_eq!(s.endpoints[0].name, now, "{was}");
        }
    }

    /// MCR-752: an error names the older file's own fields and indexes, not
    /// those of the endpoint it is read as
    #[test]
    fn an_error_in_the_older_file_names_what_stands_in_it() {
        let older = |models: &str, rest: &str| {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(LEGACY_FILE), format!(r#"{{"name":"m","baseUrl":"http://127.0.0.1:11434/v1","models":{models}{rest}}}"#)).unwrap();
            Settings::load(dir.path()).unwrap_err()
        };
        for (models, rest, named) in [
            // The ids starting with `-` are left out before the check, and still counted
            (r#"["-x","a b"]"#, "", "(models[1]: 1 to "),
            (r#"["a","-x","-y","a"]"#, "", "(models[3]: this model id is listed twice)"),
            (r#"["a"]"#, r#","defaultModel":"a","agents":["opencode","nobody"]"#, "(agents[1]: No agent of that name in this build)"),
            (r#"["a"]"#, r#","defaultModel":"a","agents":["claude"]"#, "(agents[0]: "),
        ] {
            let e = older(models, rest);
            assert!(e.contains(named), "{e}");
            assert!(!e.contains("endpoints") && !e.contains("defaults") && !e.contains("nobody"), "{e}");
        }
    }

    /// What OpenCode would replace in its config is refused in a name at
    /// the save, and found anywhere in a config's text (review of 0800a02)
    #[test]
    fn no_name_carries_what_opencode_would_replace() {
        for text in ["{env:HOME}", "{file:~/.codex/auth.json}", "x {env:A} y", "{file:a{b}", "{env:{x}"] {
            assert!(substitutes(text), "{text}");
        }
        // As OpenCode reads it: case matters, no space, a name and a closing brace
        for text in ["{}", "{\"name\":\"envoy\"}", "{envs:x}", "env:{x}", "(file:x)", "{ENV:A}", "{File:x}", "{ file:/etc/passwd}", "{env:}", "{env:A", "{file:}"] {
            assert!(!substitutes(text), "{text}");
        }
        let mut s = settings();
        s.endpoints[0].name = "Lab {file:~/.ssh/id_rsa}".into();
        assert!(s.validate().unwrap_err().contains("without {"));
        s.endpoints[0].name = "Lab }".into();
        assert!(s.validate().is_err());
    }

    /// Asked at the save itself, after the write: a file that cannot be
    /// read is never replaced (reviews of 1bc7d42 and 6af57cf)
    #[cfg(unix)]
    #[test]
    fn a_save_never_replaces_a_file_it_cannot_read() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.json");
        std::fs::write(&real, b"{}").unwrap();
        std::os::unix::fs::symlink(&real, dir.path().join(FILE)).unwrap();
        assert!(settings().save(dir.path()).unwrap_err().contains("nothing was saved"));
        assert!(std::fs::symlink_metadata(dir.path().join(FILE)).unwrap().file_type().is_symlink());
        // No temporary file is left behind
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn persists_and_keeps_a_broken_file_an_error_until_it_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = settings();
        s.defaults.insert("codex".into(), "resp".into());
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), Ok(s.clone()));
        let mut bad = s.clone();
        bad.endpoints[0].base_url = "http://u@h".into();
        assert!(bad.save(dir.path()).is_err());
        assert_eq!(Settings::load(dir.path()), Ok(s.clone()));
        // Review of 66d756c, P1 4: a broken file is an error on every read,
        // never nothing and never the older file, and stays where it is
        std::fs::write(dir.path().join(LEGACY_FILE), br#"{"name":"old","baseUrl":"http://old:1/v1","models":["m"],"agents":["opencode"]}"#).unwrap();
        std::fs::write(dir.path().join(FILE), b"broken").unwrap();
        for _ in 0..2 {
            assert!(Settings::load(dir.path()).unwrap_err().contains("not valid"));
        }
        assert!(Settings::present(dir.path()));
        // Saving replaces it
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), Ok(s.clone()));
        // An empty list is kept over the older file, and is not "in use" (P2 12)
        Settings::default().save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), Ok(Settings::default()));
        assert!(!Settings::present(dir.path()));
        // Saves leave no temporary file behind (P1 5)
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_save_is_private_and_a_fifo_or_large_file_is_refused_unread() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        settings().save(dir.path()).unwrap();
        assert_eq!(std::fs::metadata(dir.path().join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        let fifo = std::process::Command::new("mkfifo").arg(dir.path().join(FILE)).status().unwrap();
        assert!(fifo.success());
        assert!(Settings::load(dir.path()).unwrap_err().contains("not a regular file"));
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        std::fs::write(dir.path().join(FILE), vec![b' '; MAX_FILE as usize + 1]).unwrap();
        assert!(Settings::load(dir.path()).unwrap_err().contains("larger than"));
        // Review of d3f8914, P1 5: a dangling link is no absent file, so the
        // older file is not read in its place; a read failure is never "invalid"
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        std::fs::write(dir.path().join(LEGACY_FILE), br#"{"name":"old","baseUrl":"http://old:1/v1","models":["m"],"agents":["opencode"]}"#).unwrap();
        std::os::unix::fs::symlink(dir.path().join("gone.json"), dir.path().join(FILE)).unwrap();
        assert!(matches!(Settings::read(dir.path()), Err(Unreadable::Io(e)) if e.contains("not a regular file")));
        std::fs::write(dir.path().join("gone.json"), b"{}").unwrap();
        assert!(matches!(Settings::read(dir.path()), Err(Unreadable::Io(_))), "a link is never followed");
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        std::fs::write(dir.path().join(FILE), b"broken").unwrap();
        assert!(matches!(Settings::read(dir.path()), Err(Unreadable::Invalid(_))));
    }

    /// Review of 66d756c, P2 7, 8 and 11
    #[test]
    fn a_vendor_model_or_fallback_keeps_the_vendor_and_skips_the_file() {
        let mut s = settings();
        s.defaults.insert("claude".into(), "msgs".into());
        let fallback = crate::profiles::Inference { fallback_model: Some("sonnet".into()), ..Default::default() };
        assert_eq!(s.resolve("claude", Some(&fallback)), Ok(None));
        assert!(!Settings::applies("claude", Some(&fallback)));
        assert!(!Settings::applies("shell", None) && !Settings::applies("pi", None));
        assert!(Settings::applies("claude", None) && Settings::applies("codex", Some(&crate::profiles::Inference::default())));
        assert!(!model_id("-preview") && model_id("qwen3:8b-preview"));
    }
}
