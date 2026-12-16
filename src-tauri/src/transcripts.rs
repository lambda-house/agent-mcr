//! The transcript formats the parsers read, and the file rules they share
//! (MCR-287). Kept apart from `agents.rs` so the index examples can include
//! it without the harness: `agents.rs` re-exports it, and the app's index
//! (`sessions.rs`) reads the same rules the adapters do.
use std::path::Path;

/// The transcript format the context figures are read from (`transcript_stats`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Records {
    #[default]
    Claude,
    Codex,
    Qwen,
    Antigravity,
}

/// A conversation id: a UUID as the agents name their files
pub fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.bytes().enumerate().all(|(i, b)| if [8, 13, 18, 23].contains(&i) { b == b'-' } else { b.is_ascii_hexdigit() })
}

/// Qwen Code: only a UUID-named conversation directly under a `chats` folder
/// is the person's to list; anything deeper (a subagent's file) or named
/// otherwise is not
pub fn qwen_conversation(path: &Path) -> bool {
    path.parent().and_then(Path::file_name).is_some_and(|d| d == "chats")
        && path.file_stem().and_then(|s| s.to_str()).is_some_and(is_uuid)
}

/// A Qwen Code chat as the person resumes it, from its whole path: it ends
/// in exactly `.qwen/projects/<project>/chats/<uuid>.jsonl`, the shape
/// `qwen_chat_id` takes below the projects folder (MCR-285 review 18022, 6:
/// the resume walk also visits `.qwen/projects/chats/<uuid>.jsonl`, which
/// the index and the context locator refuse)
pub fn qwen_chat_file(path: &Path) -> bool {
    use std::path::Component::Normal;
    let parts: Vec<_> = path.components().collect();
    let n = parts.len();
    if n < 5 || parts[n - 5] != Normal(".qwen".as_ref()) || parts[n - 4] != Normal("projects".as_ref()) {
        return false;
    }
    let rel: std::path::PathBuf = parts[n - 3..].iter().collect();
    qwen_chat_id(&rel).is_some()
}

/// The conversation id of a Qwen Code chat, from its path below the real
/// `~/.qwen/projects`: exactly `<project>/chats/<uuid>.jsonl`, nothing
/// deeper or shallower (MCR-285 review 18019, 7: a recursive walk had
/// accepted `<project>/memory/archive/chats/<uuid>.jsonl`)
pub fn qwen_chat_id(rel: &Path) -> Option<&str> {
    use std::path::Component::Normal;
    let mut parts = rel.components();
    let (Some(Normal(_project)), Some(Normal(chats)), Some(Normal(file)), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return None };
    let file = Path::new(file);
    let id = file.file_stem()?.to_str()?;
    (chats.to_str() == Some("chats") && file.extension().is_some_and(|e| e == "jsonl") && is_uuid(id)).then_some(id)
}

/// Whether a Qwen Code `user` record is the person's own words. Its writer
/// also records notifications as `type: user` with `provenance: system`
/// (MCR-285 review 18019, 8): only a record without a provenance or with
/// `real_user` is the person's
pub fn qwen_person(r: &serde_json::Value) -> bool {
    r["type"] == "user" && r.get("provenance").and_then(|p| p.as_str()).is_none_or(|p| p == "real_user")
}

/// Canonical relative path of an Antigravity transcript below
/// `~/.gemini/antigravity-cli/brain`.
pub fn antigravity_transcript_rel(id: &str) -> std::path::PathBuf {
    Path::new(id).join(".system_generated/logs/transcript_full.jsonl")
}

/// The conversation id of an Antigravity transcript below
/// `~/.gemini/antigravity-cli/brain`: `<uuid>/.system_generated/logs/transcript_full.jsonl`
pub fn antigravity_transcript_id(rel: &Path) -> Option<&str> {
    use std::path::Component::Normal;
    let mut parts = rel.components();
    let (Some(Normal(id)), Some(Normal(gen_dir)), Some(Normal(logs)), Some(Normal(file)), None) = (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    let id = id.to_str()?;
    (is_uuid(id) && gen_dir.to_str() == Some(".system_generated") && logs.to_str() == Some("logs") && file.to_str() == Some("transcript_full.jsonl")).then_some(id)
}

/// Whether `path` is an Antigravity transcript at its canonical path:
/// `.../.gemini/antigravity-cli/brain/<uuid>/.system_generated/logs/transcript_full.jsonl`
pub fn antigravity_transcript_file(path: &Path) -> bool {
    use std::path::Component::Normal;
    let parts: Vec<_> = path.components().collect();
    let n = parts.len();
    if n < 7 || parts[n - 7] != Normal(".gemini".as_ref()) || parts[n - 6] != Normal("antigravity-cli".as_ref()) || parts[n - 5] != Normal("brain".as_ref()) {
        return false;
    }
    let rel: std::path::PathBuf = parts[n - 4..].iter().collect();
    antigravity_transcript_id(&rel).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_uuid_conversation_under_chats_is_qwens_to_list() {
        let id = "0b8c9630-d8ae-4b6f-a765-44266a0929e0";
        assert!(qwen_conversation(Path::new(&format!("/h/.qwen/projects/-w/chats/{id}.jsonl"))));
        assert!(!qwen_conversation(Path::new("/h/.qwen/projects/-w/chats/notes.jsonl")));
        assert!(!qwen_conversation(Path::new(&format!("/h/.qwen/projects/-w/chats/subagents/{id}/22222222-2222-4333-8444-555555555555.jsonl"))));
        assert!(!qwen_conversation(Path::new(&format!("/h/.qwen/projects/-w/{id}.jsonl"))));
        assert!(is_uuid(id) && !is_uuid("not-an-id") && !is_uuid(&format!("{id}x")));
    }

    #[test]
    fn only_transcript_full_under_brain_uuid_is_antigravity_transcript() {
        let id = "4e4f5d0b-de60-4566-9687-106f69ca5912";
        assert_eq!(antigravity_transcript_id(Path::new(&format!("{id}/.system_generated/logs/transcript_full.jsonl"))), Some(id));
        assert_eq!(antigravity_transcript_id(Path::new(&format!("{id}/.system_generated/logs/transcript.jsonl"))), None);
        assert_eq!(antigravity_transcript_id(Path::new(&format!("{id}/.system_generated/logs/chunks/0.jsonl"))), None);
        assert_eq!(antigravity_transcript_id(Path::new("not-a-uuid/.system_generated/logs/transcript_full.jsonl")), None);
        assert!(antigravity_transcript_file(Path::new(&format!("/h/.gemini/antigravity-cli/brain/{id}/.system_generated/logs/transcript_full.jsonl"))));
        assert!(!antigravity_transcript_file(Path::new(&format!("/h/.gemini/antigravity-cli/brain/{id}/transcript_full.jsonl"))));
        assert!(!antigravity_transcript_file(Path::new(&format!("/h/.gemini/other/brain/{id}/.system_generated/logs/transcript_full.jsonl"))));
    }
}
