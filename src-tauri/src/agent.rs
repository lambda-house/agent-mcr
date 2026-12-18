// Agent workspace: the instructions, rules, memory, plans and skills that
// coding agents (Claude Code, Codex, Gemini CLI, Qwen Code, Cursor) keep as
// markdown files.
//
// The user turns it on once, in a native dialog. After that, markdown files in
// the agents' own folders (`~/.claude/skills`, `~/.claude/projects/*/memory`,
// ...) count as opened, see `is_agent_document`, and `scan` lists them along
// with the agent files inside the folders the user opened. Settings, keys and
// session transcripts are never part of it: only the paths below, and only
// markdown.
//
// "Read" state: when the user has read a file, a copy of it is kept in the
// config dir (`read-state/`), so the app can say what changed since then.

use notify::event::ModifyKind;
use notify::{Config as NotifyConfig, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{atomic_write, canonicalize, decode_text, generate_id, get_config_dir, is_markdown_file, AppError};

/// Max agent files listed (a folder with thousands of skills stays usable).
const MAX_ENTRIES: usize = 2000;
/// Max folders looked at when searching opened folders for agent files.
const MAX_PROJECT_DIRS: usize = 3000;
/// How deep below an opened folder `CLAUDE.md` / `AGENTS.md` are looked for.
const MAX_PROJECT_DEPTH: usize = 4;
/// Plans are many and short-lived: only the most recent are listed.
const MAX_PLANS: usize = 100;
/// Files larger than this get no read-state copy (and so no "what changed").
const MAX_SNAPSHOT_BYTES: u64 = 2 * 1024 * 1024;

/// Folders skipped when searching opened folders.
const SKIPPED_DIRS: &[&str] = &["node_modules", "target", "dist", "build", "vendor", "venv"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Instructions,
    Rule,
    Memory,
    Plan,
    Skill,
    Agent,
    Command,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tool {
    Claude,
    Codex,
    Gemini,
    Qwen,
}

impl Tool {
    const ALL: [Tool; 4] = [Tool::Claude, Tool::Codex, Tool::Gemini, Tool::Qwen];

    fn dir_name(self) -> &'static str {
        match self {
            Tool::Claude => ".claude",
            Tool::Codex => ".codex",
            Tool::Gemini => ".gemini",
            Tool::Qwen => ".qwen",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tool::Claude => "Claude Code",
            Tool::Codex => "Codex",
            Tool::Gemini => "Gemini CLI",
            Tool::Qwen => "Qwen Code",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEntry {
    pub path: String,
    pub kind: Kind,
    pub title: String,
    pub description: Option<String>,
    /// What it belongs to: an agent ("Claude Code"), a project folder or a plugin.
    pub group: String,
    /// "user", "project" or "plugin".
    pub scope: &'static str,
    /// The session folder it belongs to: the one it was found under, or the
    /// project a memory is about. None for the agents' own files.
    pub folder: Option<String>,
    /// Last change, ms since the epoch.
    pub modified: u64,
    /// Changed since the user last read it.
    pub unread: bool,
    /// Never read (no read-state copy).
    pub is_new: bool,
    /// A memory note's type as its frontmatter says it (`MEMORY_TYPES`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_type: Option<String>,
    /// The session folders that read this memory though it is about another
    /// folder: work trees and subfolders of the repository it is about
    /// (`share_memory`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shared_with: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentWorkspace {
    pub enabled: bool,
    pub entries: Vec<AgentEntry>,
    /// The session folders that were looked through, most recent first.
    pub folders: Vec<String>,
    /// Changes are reported as they happen (`agent-files-changed`); without
    /// a watcher the frontend polls.
    pub watching: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub path: String,
    pub content: String,
    /// When it was read, ms since the epoch.
    #[serde(default)]
    pub read_at: u64,
}

// ============================================================
// Which files belong to the agent workspace
// ============================================================

/// The agents' folders in the home dir, as named and resolved (`~/.claude`
/// may be a symlink into a dotfiles repo).
fn tool_homes() -> Vec<(Tool, PathBuf)> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    let mut homes = Vec::new();
    for tool in Tool::ALL {
        let named = home.join(tool.dir_name());
        if let Ok(real) = canonicalize(&named) {
            if real != named {
                homes.push((tool, real));
            }
        }
        homes.push((tool, named));
    }
    homes
}

fn components(rel: &Path) -> Option<Vec<String>> {
    rel.components()
        .map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// Which kind of agent file a path inside an agent's folder is, if any.
fn classify_rel(tool: Tool, parts: &[String]) -> Option<Kind> {
    let first = parts.first()?.as_str();
    let rest = &parts[1..];
    match (tool, first) {
        (Tool::Claude, "CLAUDE.md") if rest.is_empty() => Some(Kind::Instructions),
        (Tool::Claude, "rules") if !rest.is_empty() => Some(Kind::Rule),
        // projects/<project>/memory/...
        (Tool::Claude, "projects") if rest.len() >= 3 && rest[1] == "memory" => Some(Kind::Memory),
        (Tool::Claude, "plans") if !rest.is_empty() => Some(Kind::Plan),
        (Tool::Claude | Tool::Codex, "skills") if !rest.is_empty() => Some(Kind::Skill),
        (Tool::Claude, "agents") if !rest.is_empty() => Some(Kind::Agent),
        (Tool::Claude, "commands") if !rest.is_empty() => Some(Kind::Command),
        (Tool::Claude, "plugins") if rest.first().is_some_and(|p| p == "cache") => {
            // plugins/cache/<marketplace>/<plugin>/<version>/{skills,agents,commands}/...
            rest.iter().skip(4).take(1).find_map(|dir| match dir.as_str() {
                "skills" => Some(Kind::Skill),
                "agents" => Some(Kind::Agent),
                "commands" => Some(Kind::Command),
                _ => None,
            }).filter(|_| rest.len() > 5)
        }
        (Tool::Codex, "AGENTS.md") if rest.is_empty() => Some(Kind::Instructions),
        (Tool::Codex, "prompts") if !rest.is_empty() => Some(Kind::Command),
        (Tool::Gemini, "GEMINI.md") if rest.is_empty() => Some(Kind::Instructions),
        (Tool::Gemini, "config") if rest.len() >= 2 => match rest[0].as_str() {
            "skills" => Some(Kind::Skill),
            "rules" => Some(Kind::Rule),
            "plugins" if rest.len() >= 4 => match rest[2].as_str() {
                "skills" => Some(Kind::Skill),
                "rules" => Some(Kind::Rule),
                _ => None,
            },
            _ => None,
        },
        (Tool::Gemini, "antigravity-cli") if rest.len() >= 2 && rest[0] == "skills" => Some(Kind::Skill),
        // Qwen Code 0.29 (MCR-287): QWEN.md, else AGENTS.md; project memory
        // under projects/<project>/memory; skills. QWEN.local.md is read only
        // at <project root>/.qwen/QWEN.local.md (the bundle's localContextPath),
        // never here and never beside QWEN.md. Its settings, sign-in,
        // output-language and history files are never here
        (Tool::Qwen, "QWEN.md" | "AGENTS.md") if rest.is_empty() => Some(Kind::Instructions),
        (Tool::Qwen, "projects") if rest.len() >= 3 && rest[1] == "memory" => Some(Kind::Memory),
        (Tool::Qwen, "skills") if !rest.is_empty() => Some(Kind::Skill),
        _ => None,
    }
}

fn classify_in(homes: &[(Tool, PathBuf)], path: &Path) -> Option<Kind> {
    if !is_markdown_file(path) {
        return None;
    }
    homes.iter().find_map(|(tool, home)| {
        let rel = path.strip_prefix(home).ok()?;
        classify_rel(*tool, &components(rel)?)
    })
}

/// A markdown file in an agent's own folder that the agent workspace shows.
/// Counts as opened while the workspace is on.
pub fn is_agent_document(path: &Path) -> bool {
    classify_in(&tool_homes(), path).is_some()
}

// ============================================================
// Listing
// ============================================================

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn modified_ms(path: &Path) -> u64 {
    fs::metadata(path).and_then(|m| m.modified()).map(millis).unwrap_or(0)
}

/// `~/...` for paths in the home folder.
fn display_path(path: &Path) -> String {
    if let Some(home) = dirs::home_dir() {
        if let Ok(rel) = path.strip_prefix(&home) {
            return if rel.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~/{}", rel.to_string_lossy())
            };
        }
    }
    path.to_string_lossy().into_owned()
}

/// Sub-folders (symlinks followed), sorted by name.
fn sub_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// Markdown files in a folder and (up to `depth` levels) below it.
fn markdown_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            if depth > 0 {
                markdown_files(&path, depth - 1, out);
            }
        } else if is_markdown_file(&path) {
            out.push(path);
        }
    }
}

/// `<dir>/*/SKILL.md`
fn skill_files(dir: &Path) -> Vec<PathBuf> {
    sub_dirs(dir).into_iter().map(|d| d.join("SKILL.md")).filter(|f| f.is_file()).collect()
}

/// `name:` and `description:` from YAML frontmatter, and the first `# heading`.
#[derive(Default)]
struct Header {
    name: Option<String>,
    description: Option<String>,
    heading: Option<String>,
    /// Files a rule applies to: Cursor's `globs`, Claude Code's `paths`.
    globs: Vec<String>,
    /// Cursor's `alwaysApply: true`.
    always_apply: bool,
    /// A memory note's `type`, at the top level (earlier notes) or under `metadata`.
    memory_type: Option<String>,
}

/// The types Claude Code gives a memory note. Another value is not shown as one.
const MEMORY_TYPES: [&str; 4] = ["user", "feedback", "project", "reference"];

fn memory_type(value: &str) -> Option<String> {
    let value = unquote(value);
    MEMORY_TYPES.contains(&value.as_str()).then_some(value)
}

/// A YAML scalar without its quotes: double quotes escape `"` and `\` with a
/// backslash, single quotes write a `'` twice.
fn unquote(value: &str) -> String {
    let value = value.trim();
    let within = |quote: char| value.strip_prefix(quote).and_then(|v| v.strip_suffix(quote));
    if let Some(inner) = within('"') {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            match chars.peek() {
                Some(&next @ ('"' | '\\')) if c == '\\' => {
                    out.push(next);
                    chars.next();
                }
                _ => out.push(c),
            }
        }
        out
    } else if let Some(inner) = within('\'') {
        inner.replace("''", "'")
    } else {
        value.to_string()
    }
}

fn parse_header(text: &str) -> Header {
    let mut header = Header::default();
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.split_inclusive('\n');
    let mut body = text;
    if text.starts_with("---") {
        let mut consumed = lines.next().map_or(0, str::len);
        let mut key: Option<&str> = None;
        // How far the keys right under `metadata:` stand in: a `type` further in belongs to one of them
        let mut under: Option<usize> = None;
        for raw in lines {
            consumed += raw.len();
            let line = raw.trim_end_matches(['\r', '\n']);
            if line.trim_end() == "---" {
                body = &text[consumed..];
                break;
            }
            let indented = line.starts_with([' ', '\t']);
            if let Some((k, v)) = line.split_once(':').filter(|_| !indented) {
                key = Some(k.trim());
                under = None;
                match k.trim() {
                    // `globs: src/**/*.ts, *.md` or a list on the next lines
                    "globs" | "paths" => {
                        let list = v.trim().trim_start_matches('[').trim_end_matches(']');
                        header.globs.extend(list.split(',').map(unquote).filter(|g| !g.is_empty()));
                        continue;
                    }
                    "alwaysApply" => {
                        header.always_apply = v.trim() == "true";
                        continue;
                    }
                    "type" => {
                        header.memory_type = memory_type(v).or(header.memory_type.take());
                        continue;
                    }
                    _ => {}
                }
                let target = match k.trim() {
                    "name" => &mut header.name,
                    "description" => &mut header.description,
                    _ => continue,
                };
                // `description: >` / `|`: the text follows on indented lines
                let value = v.trim();
                if !matches!(value, "" | ">" | "|" | ">-" | "|-") {
                    *target = Some(unquote(value));
                }
            } else if let Some(item) = line.trim().strip_prefix("- ").filter(|_| matches!(key, Some("globs" | "paths"))) {
                header.globs.push(unquote(item));
            } else if indented && key == Some("metadata") && !line.trim().is_empty() {
                let depth = line.len() - line.trim_start().len();
                if *under.get_or_insert(depth) != depth {
                    continue;
                }
                if let Some(("type", v)) = line.trim().split_once(':').map(|(k, v)| (k.trim(), v)) {
                    header.memory_type = memory_type(v).or(header.memory_type.take());
                }
            } else if indented && key == Some("description") {
                let more = line.trim();
                header.description = Some(match header.description.take() {
                    Some(d) => format!("{} {}", d, more),
                    None => more.to_string(),
                });
            }
        }
    }
    header.heading = body
        .lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());
    header
}

fn read_header(path: &Path) -> Header {
    use std::io::Read;
    let mut buf = Vec::with_capacity(8192);
    if let Ok(file) = fs::File::open(path) {
        let _ = file.take(8192).read_to_end(&mut buf);
    }
    parse_header(&String::from_utf8_lossy(&buf))
}

/// Inline markdown emphasis and code marks dropped, for a one-line summary.
fn plain_text(text: &str) -> String {
    text.replace("**", "").replace("__", "").replace('`', "").trim().to_string()
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn make_entry(path: &Path, kind: Kind, group: String, scope: &'static str) -> AgentEntry {
    let header = read_header(path);
    let file_name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let fallback = match kind {
        Kind::Skill => path.parent().map(file_stem).unwrap_or_else(|| file_stem(path)),
        Kind::Instructions => file_name,
        Kind::Plan => header.heading.clone().unwrap_or_else(|| file_stem(path)),
        _ => file_stem(path),
    };
    let title = match kind {
        Kind::Instructions => fallback,
        _ => header.name.clone().filter(|n| !n.is_empty()).unwrap_or(fallback),
    };
    let mut description = header.description.map(|d| plain_text(&d)).filter(|d| !d.is_empty());
    // A rule without a description: say when it applies
    if kind == Kind::Rule && description.is_none() {
        if header.always_apply {
            description = Some("Always applied".to_string());
        } else if !header.globs.is_empty() {
            description = Some(format!("Applies to {}", header.globs.join(", ")));
        }
    }
    AgentEntry {
        path: path.to_string_lossy().into_owned(),
        kind,
        title,
        description,
        group,
        scope,
        folder: None,
        modified: modified_ms(path),
        unread: false,
        is_new: false,
        memory_type: header.memory_type.filter(|_| kind == Kind::Memory),
        shared_with: Vec::new(),
    }
}

/// Folder that a `~/.claude/projects/<name>` entry is about. Claude Code names
/// it after the project's path with every character other than a letter or
/// digit replaced by `-`, which can't be reversed by string replacement alone:
/// walk the file system and match each folder's encoded name instead.
fn project_root(name: &str, windows: bool) -> Option<(String, &str)> {
    if windows {
        let (drive, rest) = name.split_once("--")?;
        if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() {
            return None;
        }
        Some((format!("{drive}:\\"), rest))
    } else {
        Some(("/".into(), name.strip_prefix('-')?))
    }
}

/// How Claude Code names a project's folder under `~/.claude/projects`: the
/// project's path with every character other than a letter or digit replaced by `-`.
fn encode_project_dir(path: &str) -> String {
    path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// How Qwen Code names a project's folder (`sanitizeCwd`, 0.29.2): on Windows
/// the path is lowercased before every character other than a letter or digit
/// becomes `-`; elsewhere it is Claude Code's encoding. Pure in the platform,
/// so the Windows rule is tested on any machine (MCR-287 review).
fn encode_qwen_project_dir(path: &str, windows: bool) -> String {
    if windows { encode_project_dir(&path.to_lowercase()) } else { encode_project_dir(path) }
}

/// Whether a Qwen Code project folder name fits a folder: its own encoding,
/// and on Windows the lowercased form too. Claude Code's match stays exact.
fn qwen_project_name_fits(name: &str, path: &str, windows: bool) -> bool {
    encode_project_dir(path) == name || encode_qwen_project_dir(path, windows) == name
}

/// The folder a project's own transcripts say they ran in. Nothing outside
/// the agent's project folder is touched to find it, and the folder is not
/// checked on disk. `qwen`: the chats of Qwen Code, whose folder names are
/// lowercased on Windows.
fn project_dir_from_transcripts(project: &Path, name: &str, qwen: bool) -> Option<PathBuf> {
    use std::io::{BufRead, BufReader, Read};
    let mut transcripts: Vec<PathBuf> = fs::read_dir(project).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).collect();
    transcripts.sort_by_key(|p| std::cmp::Reverse(modified_ms(p)));
    for transcript in transcripts.into_iter().take(5) {
        let Ok(file) = fs::File::open(&transcript) else { continue };
        // The folder is on one of the first records
        for line in BufReader::new(file.take(512 * 1024)).lines().map_while(Result::ok).take(40) {
            let cwd = serde_json::from_str::<serde_json::Value>(&line).ok().and_then(|v| v["cwd"].as_str().map(str::to_owned));
            // A session can move into a subfolder; only the folder the project is named after counts
            let fits = |cwd: &str| if qwen { qwen_project_name_fits(name, cwd, cfg!(windows)) } else { encode_project_dir(cwd) == name };
            if let Some(cwd) = cwd.filter(|cwd| fits(cwd)) {
                return Some(PathBuf::from(cwd));
            }
        }
    }
    None
}

/// Folders macOS guards with a permission prompt, and other disks. The app has
/// no business listing them to work out a project's name.
pub(crate) fn guarded(dir: &Path, home: Option<&Path>) -> bool {
    // The permission prompts are macOS's; Windows lists these folders freely
    if cfg!(windows) {
        return false;
    }
    if dir.starts_with("/Volumes") || dir.starts_with("/Network") {
        return true;
    }
    let Some(inside) = home.and_then(|h| dir.strip_prefix(h).ok()) else { return false };
    ["Downloads", "Desktop", "Documents", "Pictures", "Movies", "Music", "Library/CloudStorage", "Library/Mobile Documents", "Library/Containers", "Library/Group Containers"].iter().any(|g| inside.starts_with(g))
}

/// Folder that a `~/.claude/projects/<name>` (or `~/.qwen/projects/<name>`)
/// entry is about, for a project whose transcripts are gone. The name can't be
/// reversed by string replacement alone, so the file system is walked and each
/// folder's encoded name matched: only entries whose name fits are looked at,
/// and guarded folders are never listed. `qwen`: Qwen Code's names are
/// lowercased on Windows, so there the lowercased encoding is tried too.
fn decode_project_dir(name: &str, home: Option<&Path>, qwen: bool) -> Option<PathBuf> {
    fn walk(dir: &Path, rest: &str, budget: &mut usize, home: Option<&Path>, qwen: bool) -> Option<PathBuf> {
        if rest.is_empty() {
            return Some(dir.to_path_buf());
        }
        if *budget == 0 || guarded(dir, home) {
            return None;
        }
        *budget -= 1;
        let entries = fs::read_dir(dir).ok()?;
        let mut candidates: Vec<(String, PathBuf)> = entries
            .filter_map(|e| e.ok())
            // By name first: an entry that can't be on the way is never examined
            .flat_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let path = e.path();
                let enc = encode_project_dir(&name);
                let mut encs = vec![enc];
                if qwen {
                    let lower = encode_qwen_project_dir(&name, cfg!(windows));
                    if lower != encs[0] {
                        encs.push(lower);
                    }
                }
                encs.into_iter().map(move |enc| (enc, path.clone()))
            })
            .filter(|(enc, _)| !enc.is_empty() && rest.starts_with(enc.as_str()))
            .filter(|(_, path)| !guarded(path, home) && path.is_dir())
            .collect();
        // Longest match first: `mdviewer-mj` before `mdviewer`
        candidates.sort_by_key(|c| std::cmp::Reverse(c.0.len()));
        for (enc, path) in candidates {
            let after = &rest[enc.len()..];
            if after.is_empty() {
                return Some(path);
            }
            if let Some(next) = after.strip_prefix('-') {
                if let Some(found) = walk(&path, next, budget, home, qwen) {
                    return Some(found);
                }
            }
        }
        None
    }
    let mut budget = 200;
    let (root, rest) = project_root(name, cfg!(windows))?;
    walk(Path::new(&root), rest, &mut budget, home, qwen)
}

fn scan_skills_and_rules(dir: &Path, group: &str, scope: &'static str, out: &mut Vec<AgentEntry>) {
    for file in skill_files(&dir.join("skills")) {
        out.push(make_entry(&file, Kind::Skill, group.to_string(), scope));
    }
    let mut rules = Vec::new();
    markdown_files(&dir.join("rules"), 2, &mut rules);
    for file in rules {
        out.push(make_entry(&file, Kind::Rule, group.to_string(), scope));
    }
}

/// Agent files under a folder the user opened: `CLAUDE.md`, `AGENTS.md`,
/// `GEMINI.md`, `QWEN.md`, `.claude/{skills,agents,commands,plans,rules}`,
/// `.qwen/skills` and Cursor's `.cursor/rules` and `.cursorrules` at any
/// level down to `MAX_PROJECT_DEPTH`.
fn scan_project(root: &Path, out: &mut Vec<AgentEntry>, visited: &mut HashSet<PathBuf>, budget: &mut usize) {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<AgentEntry>, visited: &mut HashSet<PathBuf>, budget: &mut usize) {
        if *budget == 0 || out.len() >= MAX_ENTRIES {
            return;
        }
        *budget -= 1;
        let Ok(real) = canonicalize(dir) else { return };
        if !visited.insert(real) {
            return;
        }
        let group = display_path(dir);
        for name in ["CLAUDE.md", "CLAUDE.local.md", "AGENTS.md", "GEMINI.md", "QWEN.md"] {
            let file = dir.join(name);
            if file.is_file() {
                out.push(make_entry(&file, Kind::Instructions, group.clone(), "project"));
            }
        }
        let copilot = dir.join(".github").join("copilot-instructions.md");
        if copilot.is_file() {
            out.push(make_entry(&copilot, Kind::Instructions, group.clone(), "project"));
        }
        let cursorrules = dir.join(".cursorrules");
        if cursorrules.is_file() {
            out.push(make_entry(&cursorrules, Kind::Rule, group.clone(), "project"));
        }
        let mut cursor_rules = Vec::new();
        markdown_files(&dir.join(".cursor").join("rules"), 2, &mut cursor_rules);
        for file in cursor_rules {
            out.push(make_entry(&file, Kind::Rule, group.clone(), "project"));
        }
        let claude = dir.join(".claude");
        for file in skill_files(&claude.join("skills")) {
            out.push(make_entry(&file, Kind::Skill, group.clone(), "project"));
        }
        let qwen = dir.join(".qwen");
        // QWEN.local.md is read only here, under .qwen (the bundle's
        // localContextPath: join(foundRoot, QWEN_DIR, LOCAL_CONTEXT_FILENAME))
        let local = qwen.join("QWEN.local.md");
        if local.is_file() {
            out.push(make_entry(&local, Kind::Instructions, group.clone(), "project"));
        }
        for file in skill_files(&qwen.join("skills")) {
            out.push(make_entry(&file, Kind::Skill, group.clone(), "project"));
        }
        for (sub, kind) in [
            ("rules", Kind::Rule),
            ("agents", Kind::Agent),
            ("commands", Kind::Command),
            ("plans", Kind::Plan),
        ] {
            let mut files = Vec::new();
            markdown_files(&claude.join(sub), 2, &mut files);
            for file in files {
                out.push(make_entry(&file, kind, group.clone(), "project"));
            }
        }
        for dot_name in [".agents", ".agent"] {
            let dot = dir.join(dot_name);
            if dot.is_dir() {
                scan_skills_and_rules(&dot, &group, "project", out);
                for plugin in sub_dirs(&dot.join("plugins")) {
                    scan_skills_and_rules(&plugin, &group, "project", out);
                }
            }
        }
        if depth == 0 {
            return;
        }
        for sub in sub_dirs(dir) {
            let name = sub.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name.starts_with('.') || SKIPPED_DIRS.contains(&name.as_str()) {
                continue;
            }
            walk(&sub, depth - 1, out, visited, budget);
        }
    }
    walk(root, MAX_PROJECT_DEPTH, out, visited, budget);
}

/// Agent files in the agents' own folders.
fn scan_user(out: &mut Vec<AgentEntry>) {
    let Some(home) = dirs::home_dir() else { return };

    let claude = home.join(".claude");
    if claude.is_dir() {
        let group = Tool::Claude.label().to_string();
        let file = claude.join("CLAUDE.md");
        if file.is_file() {
            out.push(make_entry(&file, Kind::Instructions, group.clone(), "user"));
        }
        for project in sub_dirs(&claude.join("projects")) {
            let memory = project.join("memory");
            if !memory.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            markdown_files(&memory, 2, &mut files);
            if files.is_empty() {
                continue;
            }
            let name = project.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let about = project_dir_from_transcripts(&project, &name, false).or_else(|| decode_project_dir(&name, dirs::home_dir().as_deref(), false));
            let label = about.as_deref().map(display_path).unwrap_or(name);
            for file in files {
                let mut entry = make_entry(&file, Kind::Memory, label.clone(), "user");
                entry.folder = about.as_ref().map(|p| p.to_string_lossy().into_owned());
                out.push(entry);
            }
        }
        let mut plans = Vec::new();
        markdown_files(&claude.join("plans"), 0, &mut plans);
        plans.sort_by_key(|p| std::cmp::Reverse(modified_ms(p)));
        for file in plans.into_iter().take(MAX_PLANS) {
            out.push(make_entry(&file, Kind::Plan, group.clone(), "user"));
        }
        for file in skill_files(&claude.join("skills")) {
            out.push(make_entry(&file, Kind::Skill, group.clone(), "user"));
        }
        for (sub, kind) in [("rules", Kind::Rule), ("agents", Kind::Agent), ("commands", Kind::Command)] {
            let mut files = Vec::new();
            markdown_files(&claude.join(sub), 2, &mut files);
            for file in files {
                out.push(make_entry(&file, kind, group.clone(), "user"));
            }
        }
        // plugins/cache/<marketplace>/<plugin>/<version>: the newest version
        for marketplace in sub_dirs(&claude.join("plugins").join("cache")) {
            for plugin in sub_dirs(&marketplace) {
                let Some(version) = sub_dirs(&plugin).into_iter().max_by_key(|v| modified_ms(v)) else {
                    continue;
                };
                let group = plugin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                for file in skill_files(&version.join("skills")) {
                    out.push(make_entry(&file, Kind::Skill, group.clone(), "plugin"));
                }
                for (sub, kind) in [("agents", Kind::Agent), ("commands", Kind::Command)] {
                    let mut files = Vec::new();
                    markdown_files(&version.join(sub), 1, &mut files);
                    for file in files {
                        out.push(make_entry(&file, kind, group.clone(), "plugin"));
                    }
                }
            }
        }
    }

    let codex = home.join(".codex");
    if codex.is_dir() {
        let group = Tool::Codex.label().to_string();
        let file = codex.join("AGENTS.md");
        if file.is_file() {
            out.push(make_entry(&file, Kind::Instructions, group.clone(), "user"));
        }
        let mut prompts = Vec::new();
        markdown_files(&codex.join("prompts"), 1, &mut prompts);
        for file in prompts {
            out.push(make_entry(&file, Kind::Command, group.clone(), "user"));
        }
        for file in skill_files(&codex.join("skills")) {
            out.push(make_entry(&file, Kind::Skill, group.clone(), "user"));
        }
    }

    let gemini_dir = home.join(".gemini");
    let gemini = gemini_dir.join("GEMINI.md");
    if gemini.is_file() {
        out.push(make_entry(&gemini, Kind::Instructions, Tool::Gemini.label().to_string(), "user"));
    }
    let agy_config = gemini_dir.join("config");
    if agy_config.is_dir() {
        scan_skills_and_rules(&agy_config, "Antigravity", "user", out);
        for plugin in sub_dirs(&agy_config.join("plugins")) {
            let pgroup = plugin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            scan_skills_and_rules(&plugin, &pgroup, "plugin", out);
        }
    }
    let agy_cli_skills = gemini_dir.join("antigravity-cli").join("skills");
    if agy_cli_skills.is_dir() {
        for file in skill_files(&agy_cli_skills) {
            out.push(make_entry(&file, Kind::Skill, "Antigravity".to_string(), "user"));
        }
    }

    let qwen = home.join(".qwen");
    if qwen.is_dir() {
        let group = Tool::Qwen.label().to_string();
        for name in ["QWEN.md", "AGENTS.md"] {
            let file = qwen.join(name);
            if file.is_file() {
                out.push(make_entry(&file, Kind::Instructions, group.clone(), "user"));
            }
        }
        for project in sub_dirs(&qwen.join("projects")) {
            let memory = project.join("memory");
            if !memory.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            markdown_files(&memory, 2, &mut files);
            if files.is_empty() {
                continue;
            }
            let name = project.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // Qwen Code's transcripts lie one level deeper than Claude Code's,
            // under chats; the project's name encodes its path the same way
            let about = project_dir_from_transcripts(&project.join("chats"), &name, true).or_else(|| decode_project_dir(&name, dirs::home_dir().as_deref(), true));
            let label = about.as_deref().map(display_path).unwrap_or(name);
            for file in files {
                let mut entry = make_entry(&file, Kind::Memory, label.clone(), "user");
                entry.folder = about.as_ref().map(|p| p.to_string_lossy().into_owned());
                out.push(entry);
            }
        }
        for file in skill_files(&qwen.join("skills")) {
            out.push(make_entry(&file, Kind::Skill, group.clone(), "user"));
        }
    }
}

/// The start of a small text file; None for anything but a regular file.
fn small_text(path: &Path) -> Option<String> {
    use std::io::Read;
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    // Something put there after the look above: a link is not followed, and a pipe does not hold the open
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(path).ok()?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mut buf = Vec::new();
    file.take(4096).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Whether `path` lies below `home` with no symbolic link on the way: each
/// part is looked at from the top, and nothing behind a link is asked.
fn no_links(path: &Path, home: &Path) -> bool {
    let Ok(rest) = path.strip_prefix(home) else { return false };
    let mut at = home.to_path_buf();
    rest.components().all(|part| {
        at.push(part);
        fs::symlink_metadata(&at).is_ok_and(|m| !m.file_type().is_symlink())
    })
}

/// `path` with its `.` and `..` parts worked out by name, nothing asked of the file system.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The main work tree of the git repository `dir` lies in, told from `.git`
/// alone: no git process runs and no folder is listed. A work tree's `.git`
/// is a file that names its git dir, whose `commondir` names the
/// repository's; a submodule's git dir has none, and it is a repository of
/// its own. None outside a repository, and for anything outside `home`
/// (a resolved path) or in a folder macOS guards: those are never asked,
/// by name or through a symbolic link, for no link below `home` is
/// followed on the way to a git dir. A git dir without `HEAD` is none: git
/// would not take it either.
fn repo_root(dir: &Path, home: &Path) -> Option<PathBuf> {
    let asked = |p: &Path| p.starts_with(home) && !guarded(p, Some(home));
    for ancestor in dir.ancestors().take_while(|a| asked(a)) {
        let git = ancestor.join(".git");
        let Ok(meta) = fs::symlink_metadata(&git) else { continue };
        if meta.is_dir() {
            return Some(ancestor.to_path_buf());
        }
        let text = small_text(&git)?;
        let git_dir = lexical(&ancestor.join(text.lines().next()?.strip_prefix("gitdir:")?.trim()));
        if !asked(&git_dir) || !no_links(&git_dir, home) || small_text(&git_dir.join("HEAD")).is_none() {
            return None;
        }
        let Some(common) = small_text(&git_dir.join("commondir")) else {
            return Some(ancestor.to_path_buf());
        };
        let common = lexical(&git_dir.join(common.trim()));
        let root = common.parent().filter(|root| common.file_name().is_some_and(|n| n == ".git") && asked(root))?;
        return (no_links(&common, home) && common.is_dir()).then(|| root.to_path_buf());
    }
    None
}

/// Claude Code keeps one memory per git repository: a session in a work tree
/// or in a subfolder reads the memory of the main work tree, which is about
/// another folder than its own. Each such session folder is named on the
/// notes it reads (`shared_with`), so its pane lists them. Qwen Code's
/// memories are left as they are: how it names a work tree's is not known.
fn share_memory(entries: &mut [AgentEntry], session_dirs: &[PathBuf], home: &Path) {
    // The session folders are resolved paths (`session_folders`), so the home folder they are held against is too
    let real_home = canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let mut readers: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for dir in session_dirs {
        if let Some(root) = repo_root(dir, &real_home).filter(|root| root != dir) {
            readers.entry(root).or_default().push(dir.to_string_lossy().into_owned());
        }
    }
    if readers.is_empty() {
        return;
    }
    let claude = home.join(Tool::Claude.dir_name()).join("projects");
    for entry in entries.iter_mut().filter(|e| e.kind == Kind::Memory && Path::new(&e.path).starts_with(&claude)) {
        if let Some(shared) = entry.folder.as_deref().and_then(|folder| readers.get(Path::new(folder))) {
            entry.shared_with = shared.clone();
        }
    }
}

/// All agent files: the agents' own folders, then the session folders.
pub fn scan(opened_dirs: &[PathBuf]) -> Vec<AgentEntry> {
    let mut out = Vec::new();
    scan_user(&mut out);
    if let Some(home) = dirs::home_dir() {
        share_memory(&mut out, opened_dirs, &home);
    }
    let mut visited = HashSet::new();
    let mut budget = MAX_PROJECT_DIRS;
    for dir in opened_dirs {
        let from = out.len();
        scan_project(dir, &mut out, &mut visited, &mut budget);
        for entry in &mut out[from..] {
            entry.folder = Some(dir.to_string_lossy().into_owned());
        }
    }
    // The same plugin from two marketplaces: the most recently changed one
    let mut newest: HashMap<(String, Kind, String), u64> = HashMap::new();
    for e in out.iter().filter(|e| e.scope == "plugin") {
        let key = (e.group.clone(), e.kind, e.title.clone());
        let best = newest.entry(key).or_insert(e.modified);
        *best = (*best).max(e.modified);
    }
    let mut kept = HashSet::new();
    out.retain(|e| {
        e.scope != "plugin" || {
            let key = (e.group.clone(), e.kind, e.title.clone());
            newest.get(&key) == Some(&e.modified) && kept.insert(key)
        }
    });
    // A folder opened inside another one (or a project inside ~/.claude) lists once
    let mut seen = HashSet::new();
    out.retain(|e| seen.insert(canonicalize(Path::new(&e.path)).unwrap_or_else(|_| PathBuf::from(&e.path))));
    out.truncate(MAX_ENTRIES);
    for entry in &mut out {
        let (unread, is_new) = read_state(&entry.path);
        entry.unread = unread;
        entry.is_new = is_new;
    }
    out
}

/// Where the agents keep their files, for the "turn on" dialog.
pub fn found_locations() -> Vec<String> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    Tool::ALL
        .iter()
        .map(|tool| home.join(tool.dir_name()))
        .filter(|dir| dir.is_dir())
        .map(|dir| display_path(&dir))
        .collect()
}

// ============================================================
// Read state
// ============================================================

fn snapshot_file(path: &str) -> Option<PathBuf> {
    get_config_dir().ok().map(|dir| dir.join("read-state").join(format!("{}.json", generate_id(path))))
}

pub fn load_snapshot(path: &str) -> Option<Snapshot> {
    let bytes = fs::read(snapshot_file(path)?).ok()?;
    let snapshot: Snapshot = serde_json::from_slice(&bytes).ok()?;
    // Another path with the same hash
    (snapshot.path == path).then_some(snapshot)
}

fn read_text(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_SNAPSHOT_BYTES {
        return None;
    }
    fs::read(path).ok().map(decode_text)
}

fn store_snapshot(path: &str, content: String) -> Result<(), AppError> {
    let file = snapshot_file(path).ok_or_else(|| AppError::new("CONFIG_ERROR", "Cannot determine config directory"))?;
    let snapshot = Snapshot { path: path.to_string(), content, read_at: millis(SystemTime::now()) };
    let json = serde_json::to_vec(&snapshot)
        .map_err(|e| AppError::with_details("JSON_ERROR", "Failed to save read state", &e.to_string()))?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| AppError::with_details("WRITE_ERROR", "Failed to save read state", &e.to_string()))?;
    }
    atomic_write(&file, &json)
        .map_err(|e| AppError::with_details("WRITE_ERROR", "Failed to save read state", &e.to_string()))
}

/// Remember the file as read, as it is now.
pub fn mark_read(path: &str) -> Result<(), AppError> {
    match read_text(Path::new(path)) {
        Some(content) => store_snapshot(path, content),
        None => Ok(()),
    }
}

/// (changed since read, never read). A newer modification time with the same
/// text (a `touch`, a rewrite with no changes) doesn't count as a change.
fn read_state(path: &str) -> (bool, bool) {
    let Some(snapshot) = snapshot_file(path) else { return (false, false) };
    let Ok(read_at) = fs::metadata(&snapshot).and_then(|m| m.modified()) else {
        return (true, true);
    };
    let modified = fs::metadata(path).and_then(|m| m.modified()).ok();
    if modified.is_none_or(|m| m <= read_at) {
        return (false, false);
    }
    match (load_snapshot(path), read_text(Path::new(path))) {
        (Some(saved), Some(current)) if saved.content == current => {
            // Bring the copy's time forward so the next scan doesn't compare again
            let _ = store_snapshot(path, current);
            (false, false)
        }
        (Some(_), _) => (true, false),
        (None, _) => (true, true),
    }
}

/// When the workspace is turned on: everything there is counts as read, so
/// only what changes afterwards is highlighted.
pub fn mark_all_read(entries: &[AgentEntry]) {
    for entry in entries {
        let _ = mark_read(&entry.path);
    }
}

/// Read-state copies for files that no longer exist are removed.
pub fn prune_read_state(entries: &[AgentEntry]) {
    let Some(dir) = snapshot_file("").and_then(|f| f.parent().map(Path::to_path_buf)) else { return };
    let Ok(files) = fs::read_dir(&dir) else { return };
    let listed: HashMap<String, ()> = entries.iter().map(|e| (format!("{}.json", generate_id(&e.path)), ())).collect();
    for file in files.filter_map(|f| f.ok()) {
        let name = file.file_name().to_string_lossy().into_owned();
        if listed.contains_key(&name) {
            continue;
        }
        let gone = fs::read(file.path())
            .ok()
            .and_then(|b| serde_json::from_slice::<Snapshot>(&b).ok())
            .is_none_or(|s| !Path::new(&s.path).exists());
        if gone {
            let _ = fs::remove_file(file.path());
        }
    }
}

// ============================================================
// Watching
// ============================================================

/// Instructions files looked for in every folder of an opened project.
const PROJECT_INSTRUCTIONS: &[&str] = &["CLAUDE.md", "CLAUDE.local.md", "AGENTS.md", "GEMINI.md", "QWEN.md", ".cursorrules"];

/// Whether a path below a session folder is one `scan_project` lists.
pub fn is_project_agent_file(rel: &Path) -> bool {
    let Some(parts) = components(rel) else { return false };
    let Some(name) = parts.last() else { return false };
    if parts.iter().any(|p| p == ".git" || SKIPPED_DIRS.contains(&p.as_str())) {
        return false;
    }
    if PROJECT_INSTRUCTIONS.contains(&name.as_str()) {
        return true;
    }
    // Qwen's local instructions are one file: `.qwen/QWEN.local.md` as the
    // last two parts of the path, never a folder of that name (MCR-285 review
    // 18019, 9)
    if name == "QWEN.local.md" && parts.len() >= 2 && parts[parts.len() - 2] == ".qwen" {
        return true;
    }
    is_markdown_file(rel)
        && parts.windows(2).any(|w| {
            matches!(
                (w[0].as_str(), w[1].as_str()),
                (".claude", "skills" | "agents" | "commands" | "plans" | "rules")
                    | (".qwen", "skills")
                    | (".agents" | ".agent", "skills" | "rules" | "plugins")
                    | (".cursor", "rules")
                    | (".github", "copilot-instructions.md")
            )
        })
}

/// Folders to watch: the agents' homes themselves (not recursively: they also
/// hold transcripts and caches that change all the time), the folders inside
/// them that hold agent files, and the opened folders.
fn watch_roots(opened_dirs: &[PathBuf]) -> Vec<(PathBuf, RecursiveMode)> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    let mut roots = Vec::new();
    for tool in Tool::ALL {
        let dir = home.join(tool.dir_name());
        let Ok(dir) = canonicalize(&dir) else { continue };
        let subs: &[&str] = match tool {
            Tool::Claude => &["projects", "plans", "skills", "agents", "commands", "rules", "plugins"],
            Tool::Codex => &["prompts", "skills"],
            Tool::Gemini => &["config", "antigravity-cli/skills"],
            Tool::Qwen => &["projects", "skills"],
        };
        for sub in subs {
            roots.push((dir.join(sub), RecursiveMode::Recursive));
        }
        roots.push((dir, RecursiveMode::NonRecursive));
    }
    roots.extend(opened_dirs.iter().map(|d| (d.clone(), RecursiveMode::Recursive)));
    roots.retain(|(dir, _)| dir.is_dir());
    roots
}

/// Reports changes to agent files. The watched folders follow the opened
/// folders and pick up agent folders created later: `update` runs on every
/// scan.
pub struct Watch {
    watcher: RecommendedWatcher,
    watched: HashMap<PathBuf, RecursiveMode>,
    opened: Arc<Mutex<Vec<PathBuf>>>,
}

impl Watch {
    pub fn new(on_change: impl Fn() + Send + 'static) -> notify::Result<Self> {
        let homes = tool_homes();
        let opened: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let opened_dirs = Arc::clone(&opened);
        let watcher = RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                let Ok(event) = res else { return };
                // Not `Access` (our own scan opens the files) or metadata
                let content_changed = match event.kind {
                    EventKind::Create(_) | EventKind::Remove(_) => true,
                    EventKind::Modify(ModifyKind::Metadata(_)) => false,
                    EventKind::Modify(_) => true,
                    _ => false,
                };
                if !content_changed {
                    return;
                }
                let opened = opened_dirs.lock().map(|d| d.clone()).unwrap_or_default();
                let relevant = event.paths.iter().any(|path| {
                    classify_in(&homes, path).is_some()
                        // A folder created in an agent's home (`~/.claude/skills`): watch it too
                        || (path.is_dir() && homes.iter().any(|(_, home)| path.parent() == Some(home.as_path())))
                        || opened.iter().any(|dir| path.strip_prefix(dir).is_ok_and(is_project_agent_file))
                });
                if relevant {
                    on_change();
                }
            },
            NotifyConfig::default(),
        )?;
        Ok(Self { watcher, watched: HashMap::new(), opened })
    }

    /// Watch the agent folders and `opened_dirs`, and stop watching folders
    /// no longer among them.
    pub fn update(&mut self, opened_dirs: &[PathBuf]) {
        if let Ok(mut opened) = self.opened.lock() {
            *opened = opened_dirs.to_vec();
        }
        let roots: HashMap<PathBuf, RecursiveMode> = watch_roots(opened_dirs).into_iter().collect();
        self.watched.retain(|dir, mode| {
            let keep = roots.get(dir) == Some(mode) && dir.is_dir();
            if !keep {
                let _ = self.watcher.unwatch(dir);
            }
            keep
        });
        for (dir, mode) in roots {
            if !self.watched.contains_key(&dir) && self.watcher.watch(&dir, mode).is_ok() {
                self.watched.insert(dir, mode);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(path: &str) -> Vec<String> {
        path.split('/').map(String::from).collect()
    }

    #[test]
    fn project_roots_decode_windows_drives() {
        assert_eq!(project_root("C--Users-me-my-app", true), Some(("C:\\".into(), "Users-me-my-app")));
        assert_eq!(project_root("C--", true), Some(("C:\\".into(), "")));
        assert_eq!(project_root("XX--Users", true), None);
        assert_eq!(project_root("-Users-me", false), Some(("/".into(), "Users-me")));
    }

    #[test]
    fn agent_folders_expose_only_their_documents() {
        let claude = |p: &str| classify_rel(Tool::Claude, &parts(p));
        assert_eq!(claude("CLAUDE.md"), Some(Kind::Instructions));
        assert_eq!(claude("projects/-Users-me-work/memory/MEMORY.md"), Some(Kind::Memory));
        assert_eq!(claude("projects/-Users-me-work/memory/sub/note.md"), Some(Kind::Memory));
        assert_eq!(classify_rel(Tool::Claude, &r"projects\C--Users-me-work\memory\MEMORY.md".split('\\').map(String::from).collect::<Vec<_>>()), Some(Kind::Memory));
        assert_eq!(claude("skills/review/SKILL.md"), Some(Kind::Skill));
        assert_eq!(claude("skills/review/references/api.md"), Some(Kind::Skill));
        assert_eq!(claude("plans/quick-plan.md"), Some(Kind::Plan));
        assert_eq!(claude("rules/testing.md"), Some(Kind::Rule));
        assert_eq!(claude("plugins/cache/mk/plug/1.0.0/skills/x/SKILL.md"), Some(Kind::Skill));
        // Transcripts, settings, other project files and plugin repos stay out
        assert_eq!(claude("projects/-Users-me-work/session.md"), None);
        assert_eq!(claude("projects/-Users-me-work/memory"), None);
        assert_eq!(claude("settings.md"), None);
        assert_eq!(claude("plugins/marketplaces/mk/README.md"), None);
        assert_eq!(claude("plugins/cache/mk/plug/1.0.0/README.md"), None);
        assert_eq!(classify_rel(Tool::Codex, &parts("AGENTS.md")), Some(Kind::Instructions));
        assert_eq!(classify_rel(Tool::Codex, &parts("auth.md")), None);
        assert_eq!(classify_rel(Tool::Gemini, &parts("GEMINI.md")), Some(Kind::Instructions));
        // Antigravity skills/rules under ~/.gemini/config and ~/.gemini/antigravity-cli/skills
        assert_eq!(classify_rel(Tool::Gemini, &parts("config/skills/review/SKILL.md")), Some(Kind::Skill));
        assert_eq!(classify_rel(Tool::Gemini, &parts("config/rules/safety.md")), Some(Kind::Rule));
        assert_eq!(classify_rel(Tool::Gemini, &parts("config/plugins/agent-mcr/README.md")), None);
        assert_eq!(classify_rel(Tool::Gemini, &parts("config/plugins/agent-mcr/skills/s/SKILL.md")), Some(Kind::Skill));
        assert_eq!(classify_rel(Tool::Gemini, &parts("antigravity-cli/skills/custom/SKILL.md")), Some(Kind::Skill));
        assert_eq!(classify_rel(Tool::Gemini, &parts("antigravity-cli/brain/id/note.md")), None);

        // Qwen Code (MCR-287): the places its bundle reads, and nothing else
        let qwen = |p: &str| classify_rel(Tool::Qwen, &parts(p));
        assert_eq!(qwen("QWEN.md"), Some(Kind::Instructions));
        assert_eq!(qwen("AGENTS.md"), Some(Kind::Instructions));
        assert_eq!(qwen("projects/-Users-me-work/memory/MEMORY.md"), Some(Kind::Memory));
        assert_eq!(qwen("projects/-Users-me-work/memory/project/note.md"), Some(Kind::Memory));
        assert_eq!(qwen("skills/review/SKILL.md"), Some(Kind::Skill));
        // Settings, sign-in, environment and history files stay out, even as
        // markdown; so do transcripts, the user-wide memories and extensions
        for refused in [
            "settings.md", "subscription_credentials.md", "output-language.md", "installation_id.md",
            "memories/MEMORY.md", "extensions/x/skills/y/SKILL.md", "tmp/note.md", "file-history/x.md",
            "projects/-Users-me-work/chats/0b8c9630-d8ae-4b6f-a765-44266a0929e0.md",
            "projects/-Users-me-work/memory", "projects/-Users-me-work/meta.md",
            "skills", "QWEN.md/sub.md",
            // QWEN.local.md is read only at <project root>/.qwen/QWEN.local.md,
            // never in the agent's home folder
            "QWEN.local.md",
        ] {
            assert_eq!(qwen(refused), None, "{refused}");
        }

        let homes = vec![(Tool::Claude, PathBuf::from("/home/me/.claude"))];
        assert_eq!(classify_in(&homes, Path::new("/home/me/.claude/skills/a/SKILL.md")), Some(Kind::Skill));
        // Only markdown
        assert_eq!(classify_in(&homes, Path::new("/home/me/.claude/skills/a/run.sh")), None);
        assert_eq!(classify_in(&homes, Path::new("/home/me/.claude/projects/p/memory/x.json")), None);
        assert_eq!(classify_in(&homes, Path::new("/home/me/other/CLAUDE.md")), None);
        let qhomes = vec![(Tool::Qwen, PathBuf::from("/home/me/.qwen"))];
        assert_eq!(classify_in(&qhomes, Path::new("/home/me/.qwen/projects/p/memory/MEMORY.md")), Some(Kind::Memory));
        assert_eq!(classify_in(&qhomes, Path::new("/home/me/.qwen/settings.json")), None);
        assert_eq!(classify_in(&qhomes, Path::new("/home/me/.qwen/skills/a/run.sh")), None);
        assert_eq!(classify_in(&qhomes, Path::new("/home/me/.qwen/projects/p/memory/x.json")), None);
        assert_eq!(classify_in(&qhomes, Path::new("/home/me/other/QWEN.md")), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_agent_paths_are_classified() {
        let homes = vec![(Tool::Claude, PathBuf::from(r"C:\Users\me\.claude"))];
        assert_eq!(classify_in(&homes, Path::new(r"C:\Users\me\.claude\projects\C--Users-me-repo\memory\MEMORY.md")), Some(Kind::Memory));
        assert_eq!(classify_in(&homes, Path::new(r"C:\Users\me\.claude\projects\C--Users-me-repo\session.md")), None);
        assert!(is_project_agent_file(Path::new(r".claude\rules\api.md")));
        assert!(!is_project_agent_file(Path::new(r"node_modules\x\CLAUDE.md")));
    }

    #[test]
    fn project_agent_files_are_recognized_for_watching() {
        let yes = |p: &str| is_project_agent_file(Path::new(p));
        assert!(yes("CLAUDE.md"));
        assert!(yes("apps/web/AGENTS.md"));
        assert!(yes(".cursorrules"));
        assert!(yes(".cursor/rules/style.mdc"));
        assert!(yes(".claude/skills/review/SKILL.md"));
        assert!(yes(".claude/rules/api.md"));
        assert!(yes(".github/copilot-instructions.md"));
        assert!(yes("QWEN.md"));
        assert!(yes(".qwen/QWEN.local.md"));
        assert!(yes("apps/web/.qwen/QWEN.local.md"));
        assert!(yes(".qwen/skills/review/SKILL.md"));
        assert!(!yes("README.md"));
        assert!(!yes("docs/rules/style.md"));
        assert!(!yes(".claude/settings.json"));
        assert!(!yes(".cursor/rules/run.sh"));
        assert!(!yes("node_modules/pkg/CLAUDE.md"));
        // Qwen Code's project settings, commands and workflows are not documents;
        // QWEN.local.md only under .qwen, and no other Markdown directly there
        assert!(!yes(".qwen/settings.json"));
        assert!(!yes(".qwen/commands/ship.toml"));
        assert!(!yes(".qwen/workflows/flow.js"));
        assert!(!yes(".qwen/skills/review/run.sh"));
        // MCR-285 review 18019, 9: QWEN.local.md is a file, never a folder of documents
        assert!(!yes(".qwen/QWEN.local.md/notes.md"));
        assert!(!yes("apps/web/.qwen/QWEN.local.md/deeper/notes.md"));
        assert!(!yes(".qwen/memory/MEMORY.md"));
        assert!(!yes("QWEN.local.md"));
        assert!(!yes("apps/web/QWEN.local.md"));
        assert!(!yes(".qwen/notes.md"));
        // Antigravity project files (.agents/ and .agent/)
        assert!(yes(".agents/skills/review/SKILL.md"));
        assert!(yes(".agents/rules/testing.md"));
        assert!(yes(".agent/skills/local/SKILL.md"));
        assert!(yes("apps/web/.agent/rules/web.md"));
        assert!(!yes(".agents/skills/review/run.sh"));
    }

    #[test]
    fn header_reads_frontmatter_and_heading() {
        let h = parse_header("---\nname: pdf\ndescription: \"Read PDFs\"\nmetadata:\n  type: x\n---\n\n# Title\n");
        assert_eq!(h.name.as_deref(), Some("pdf"));
        assert_eq!(h.description.as_deref(), Some("Read PDFs"));
        assert_eq!(h.heading.as_deref(), Some("Title"));

        let folded = parse_header("---\nname: a\ndescription: >\n  first line\n  second line\n---\n");
        assert_eq!(folded.description.as_deref(), Some("first line second line"));

        let cursor = parse_header("---\ndescription:\nglobs: src/**/*.ts, \"*.md\"\nalwaysApply: false\n---\n");
        assert_eq!(cursor.description, None);
        assert_eq!(cursor.globs, vec!["src/**/*.ts", "*.md"]);
        assert!(!cursor.always_apply);
        let listed = parse_header("---\npaths:\n  - \"src/api/**\"\n  - lib/**\nalwaysApply: true\n---\n");
        assert_eq!(listed.globs, vec!["src/api/**", "lib/**"]);
        assert!(listed.always_apply);

        let plain = parse_header("Intro\n\n# Plan: ship it\n");
        assert_eq!(plain.name, None);
        assert_eq!(plain.heading.as_deref(), Some("Plan: ship it"));
    }

    /// MCR-462: a memory note says its type under `metadata` (earlier notes at
    /// the top level), and its description is a YAML scalar: the quotes and
    /// their escapes are not part of the text
    #[test]
    fn a_memory_note_has_a_type_and_an_unescaped_description() {
        let note = parse_header("---\nname: one-list\ndescription: \"Jira \\\"To Do\\\" often means built, C:\\\\x, caf\\u00e9\"\nmetadata:\n  node_type: memory\n  type: reference\n  originSessionId: da0f70ec\n---\n\nBody\n");
        assert_eq!(note.memory_type.as_deref(), Some("reference"));
        assert_eq!(note.description.as_deref(), Some("Jira \"To Do\" often means built, C:\\x, caf\\u00e9"));
        assert_eq!(parse_header("---\nname: Old note\ntype: feedback\n---\n").memory_type.as_deref(), Some("feedback"));
        // Not a type of Claude Code's, a `type` under another key, and one in the text: none
        assert_eq!(parse_header("---\nmetadata:\n  type: x\n---\n").memory_type, None);
        assert_eq!(parse_header("---\nhooks:\n  type: project\n---\n").memory_type, None);
        assert_eq!(parse_header("type: user\n").memory_type, None);
        // Only a key right under `metadata`: one under a key of its own is that key's
        assert_eq!(parse_header("---\nmetadata:\n  source:\n    type: project\n---\n").memory_type, None);
        assert_eq!(parse_header("---\nmetadata:\n  source:\n    type: user\n  type: project\n---\n").memory_type.as_deref(), Some("project"));
        assert_eq!(parse_header("---\nmetadata:\n\n  type: user\n---\n").memory_type.as_deref(), Some("user"));
        assert_eq!(unquote("'it''s'"), "it's");
        assert_eq!(unquote("\""), "\"");
        assert_eq!(unquote("\u{e9}"), "\u{e9}");

        // Only a memory carries it: a skill's `type` is its own business
        let dir = std::env::temp_dir().join(format!("mdviewer-memory-type-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("note.md");
        fs::write(&file, "---\nname: note\nmetadata:\n  type: project\n---\n").unwrap();
        assert_eq!(make_entry(&file, Kind::Memory, String::new(), "user").memory_type.as_deref(), Some("project"));
        assert_eq!(make_entry(&file, Kind::Skill, String::new(), "user").memory_type, None);
        let json = serde_json::to_value(make_entry(&file, Kind::Memory, String::new(), "user")).unwrap();
        assert_eq!(json["memoryType"], "project");
        assert!(json.get("sharedWith").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    /// MCR-462: Claude Code keeps one memory per repository, so a session in
    /// a work tree or a subfolder reads the main work tree's. Told from
    /// `.git` alone, and never for a path outside the home folder
    #[test]
    fn a_work_tree_and_a_subfolder_read_the_memory_of_the_main_work_tree() {
        let home = std::env::temp_dir().join(format!("mdviewer-shared-memory-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let home = canonicalize(&home).unwrap();
        let repo = home.join("work").join("app");
        let tree = repo.join(".claude").join("wt").join("fix");
        fs::create_dir_all(repo.join(".git").join("worktrees").join("fix")).unwrap();
        fs::create_dir_all(repo.join("src").join("deep")).unwrap();
        fs::create_dir_all(&tree).unwrap();
        fs::write(repo.join(".git/worktrees/fix/commondir"), "../..\n").unwrap();
        fs::write(repo.join(".git/worktrees/fix/HEAD"), "ref: refs/heads/fix\n").unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}\n", repo.join(".git/worktrees/fix").display())).unwrap();
        assert_eq!(repo_root(&repo, &home), Some(repo.clone()));
        assert_eq!(repo_root(&repo.join("src/deep"), &home), Some(repo.clone()));
        assert_eq!(repo_root(&tree, &home), Some(repo.clone()));
        assert_eq!(repo_root(&home.join("work"), &home), None);

        // A submodule (a git dir without `commondir`) is a repository of its own
        let module = repo.join("vendor").join("lib");
        fs::create_dir_all(&module).unwrap();
        fs::create_dir_all(repo.join(".git/modules/lib")).unwrap();
        fs::write(repo.join(".git/modules/lib/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(module.join(".git"), "gitdir: ../../.git/modules/lib\n").unwrap();
        assert_eq!(repo_root(&module, &home), Some(module.clone()));

        // A `.git` file that names a place outside the home folder, a guarded one, or no repository: nothing
        let stray = home.join("work").join("stray");
        fs::create_dir_all(&stray).unwrap();
        let mut refused = vec!["/elsewhere/.git/worktrees/x".to_string(), format!("{}/../outside/.git/worktrees/x", home.display())];
        // The guarded folders are macOS's (`guarded`): Windows lists them freely
        if !cfg!(windows) {
            refused.push(format!("{}/Documents/book/.git/worktrees/x", home.display()));
        }
        for target in refused {
            fs::write(stray.join(".git"), format!("gitdir: {target}\n")).unwrap();
            assert_eq!(repo_root(&stray, &home), None, "{target}");
        }
        fs::create_dir_all(home.join("work/fake/x")).unwrap();
        fs::write(home.join("work/fake/x/commondir"), "../..\n").unwrap();
        fs::write(stray.join(".git"), format!("gitdir: {}\n", home.join("work/fake/x").display())).unwrap();
        assert_eq!(repo_root(&stray, &home), None);
        fs::write(stray.join(".git"), "not a git file\n").unwrap();
        assert_eq!(repo_root(&stray, &home), None);
        // A git dir with a `commondir` and no `HEAD` is none: git would not take it
        fs::create_dir_all(repo.join(".git/worktrees/bare")).unwrap();
        fs::write(repo.join(".git/worktrees/bare/commondir"), "../..\n").unwrap();
        fs::write(stray.join(".git"), format!("gitdir: {}\n", repo.join(".git/worktrees/bare").display())).unwrap();
        assert_eq!(repo_root(&stray, &home), None);
        // A link on the way to the git dir is not followed, wherever it leads (here: to the real one)
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(repo.join(".git/worktrees"), home.join("work/link")).unwrap();
            fs::write(stray.join(".git"), format!("gitdir: {}\n", home.join("work/link/fix").display())).unwrap();
            assert_eq!(repo_root(&stray, &home), None);
            fs::write(stray.join(".git"), format!("gitdir: {}\n", repo.join(".git/worktrees/fix").display())).unwrap();
            assert_eq!(repo_root(&stray, &home), Some(repo.clone()));
            // `small_text` reads no pipe and follows no link
            let fifo = home.join("work/fifo");
            assert!(std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|s| s.success()));
            assert_eq!(small_text(&fifo), None);
            std::os::unix::fs::symlink(repo.join(".git/worktrees/fix/HEAD"), home.join("work/head")).unwrap();
            assert_eq!(small_text(&home.join("work/head")), None);
            assert!(small_text(&repo.join(".git/worktrees/fix/HEAD")).is_some());
            fs::write(stray.join(".git"), "not a git file\n").unwrap();
        }

        // The notes of the repository name the work tree and the subfolder; another project's and Qwen Code's name none
        let note = |agent: &str, project: &str, about: &Path| {
            let file = home.join(agent).join("projects").join(project).join("memory").join("note.md");
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, "---\nname: note\n---\n").unwrap();
            let mut entry = make_entry(&file, Kind::Memory, String::new(), "user");
            entry.folder = Some(about.to_string_lossy().into_owned());
            entry
        };
        let mut entries = vec![note(".claude", "app", &repo), note(".claude", "other", &home.join("work/other")), note(".qwen", "app", &repo)];
        share_memory(&mut entries, &[repo.clone(), tree.clone(), repo.join("src"), stray.clone()], &home);
        let named = vec![tree.to_string_lossy().into_owned(), repo.join("src").to_string_lossy().into_owned()];
        assert_eq!(entries[0].shared_with, named);
        assert!(entries[1].shared_with.is_empty() && entries[2].shared_with.is_empty());
        assert_eq!(serde_json::to_value(&entries[0]).unwrap()["sharedWith"], serde_json::json!(named));
        let _ = fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn project_dir_names_decode_to_existing_folders() {
        let root = std::env::temp_dir().join(format!("mdviewer-agent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("my-app").join("web_ui")).unwrap();
        fs::create_dir_all(root.join("my")).unwrap();
        let root = canonicalize(&root).unwrap();
        let encoded: String = root.join("my-app").join("web_ui").to_string_lossy()
            .chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        assert_eq!(decode_project_dir(&encoded, None, false), Some(root.join("my-app").join("web_ui")));
        assert_eq!(decode_project_dir(&format!("{}-nope", encoded), None, false), None);
        let _ = fs::remove_dir_all(&root);
    }

    /// MCR-42: working out a project's folder must not touch the neighbours of
    /// a cloud-storage folder, nor list Downloads, Desktop or Documents.
    #[cfg(unix)]
    #[test]
    fn a_project_folder_is_found_without_touching_guarded_folders() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("mdviewer-guarded-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let cloud = home.join("Library").join("CloudStorage");
        let project = cloud.join("Dropbox-Me").join("notes");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(home.join("Documents").join("book")).unwrap();
        fs::create_dir_all(home.join("work").join("app")).unwrap();
        let home = canonicalize(&home).unwrap();
        let project = home.join("Library/CloudStorage/Dropbox-Me/notes");
        let encoded = |p: &Path| encode_project_dir(&p.to_string_lossy());

        // The transcript names the folder: found with the whole home unreadable
        let claude = home.join(".claude/projects").join(encoded(&project));
        fs::create_dir_all(&claude).unwrap();
        fs::write(claude.join("a.jsonl"), format!("{{\"type\":\"summary\"}}\n{{\"cwd\":\"{}/sub\"}}\n{{\"cwd\":\"{}\"}}\n", project.display(), project.display())).unwrap();
        assert_eq!(project_dir_from_transcripts(&claude, &encoded(&project), false), Some(project.clone()));
        assert_eq!(project_dir_from_transcripts(&claude, "-some-other-name", false), None);

        // Without transcripts the walk refuses guarded folders: the cloud folder and Documents stay unlisted
        assert!(guarded(&home.join("Library/CloudStorage"), Some(&home)) && guarded(&home.join("Documents/book"), Some(&home)) && guarded(Path::new("/Volumes/Disk"), Some(&home)));
        assert!(!guarded(&home.join("work"), Some(&home)) && !guarded(&home.join("Library"), Some(&home)));
        assert_eq!(decode_project_dir(&encoded(&project), Some(&home), false), None);
        assert_eq!(decode_project_dir(&encoded(&home.join("Documents/book")), Some(&home), false), None);

        // A folder with no permissions next to the way is never examined: the walk still finds its target
        let sibling = home.join("work").join("other");
        fs::create_dir_all(&sibling).unwrap();
        fs::set_permissions(&sibling, fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(decode_project_dir(&encoded(&home.join("work/app")), Some(&home), false), Some(home.join("work/app")));
        fs::set_permissions(&sibling, fs::Permissions::from_mode(0o755)).unwrap();
        let _ = fs::remove_dir_all(&home);
    }

    /// MCR-287: a Qwen Code memory belongs to the project its chat records
    /// name. The chats lie one level deeper than Claude Code's transcripts;
    /// a name no chat confirms and no folder matches stays about nothing
    #[cfg(unix)]
    #[test]
    fn a_qwen_memory_is_about_the_project_its_chats_name() {
        let home = std::env::temp_dir().join(format!("mdviewer-qwen-memory-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let project = home.join("work").join("my-app");
        fs::create_dir_all(&project).unwrap();
        let home = canonicalize(&home).unwrap();
        let project = home.join("work/my-app");
        let encoded = encode_project_dir(&project.to_string_lossy());
        let chats = home.join(".qwen/projects").join(&encoded).join("chats");
        fs::create_dir_all(&chats).unwrap();
        // A session moved into a subfolder: only the folder the project is named after counts
        fs::write(chats.join("0b8c9630-d8ae-4b6f-a765-44266a0929e0.jsonl"), format!("{{\"type\":\"user\",\"cwd\":\"{}/sub\"}}\n{{\"type\":\"assistant\",\"cwd\":\"{}\"}}\n", project.display(), project.display())).unwrap();
        assert_eq!(project_dir_from_transcripts(&chats, &encoded, true), Some(project.clone()));
        assert_eq!(project_dir_from_transcripts(&chats, "-some-other-name", true), None);
        // The fallback walk finds the folder by its encoded name too, and refuses a name no folder matches
        assert_eq!(decode_project_dir(&encoded, Some(&home), true), Some(project));
        assert_eq!(decode_project_dir(&format!("{encoded}-nope"), Some(&home), true), None);
        let _ = fs::remove_dir_all(&home);
    }

    /// MCR-287 review: Qwen Code's `sanitizeCwd` lowercases the path on
    /// Windows before encoding it, so a memory of a folder with a capital
    /// letter still gets its project there. Pure in the platform, tested here;
    /// Claude Code's encoding keeps the case on every platform
    #[test]
    fn qwen_project_names_on_windows_are_lowercased() {
        assert_eq!(encode_qwen_project_dir("C:\\Users\\Me\\My-App", true), "c--users-me-my-app");
        assert_eq!(encode_qwen_project_dir("/Users/Me/My-App", false), "-Users-Me-My-App");
        // On Windows the lowercased form is accepted, and the exact one too
        assert!(qwen_project_name_fits("c--users-me-my-app", "C:\\Users\\Me\\My-App", true));
        assert!(qwen_project_name_fits("C--Users-Me-My-App", "C:\\Users\\Me\\My-App", true));
        assert!(!qwen_project_name_fits("c--users-me-other", "C:\\Users\\Me\\My-App", true));
        // Elsewhere the match stays exact, as Claude Code's
        assert!(qwen_project_name_fits("-Users-Me-My-App", "/Users/Me/My-App", false));
        assert!(!qwen_project_name_fits("-users-me-my-app", "/Users/Me/My-App", false));
        assert_eq!(encode_project_dir("C:\\Users\\Me\\My-App"), "C--Users-Me-My-App");
    }
}
