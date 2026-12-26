// Antigravity's session metadata and transcripts (`~/.gemini/antigravity-cli`).
// Each conversation writes JSONL records at
// `brain/<uuid>/.system_generated/logs/transcript_full.jsonl`, while titles,
// workspace URIs, parent links and live run state sit in
// `conversation_summaries.db`. Both are read-only here.
use crate::session_db::Database;
use sqlx::AssertSqlSafe;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub fn db_path(home: &Path) -> PathBuf {
    home.join(".gemini/antigravity-cli/conversation_summaries.db")
}

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub parent_id: String,
    pub status: String,
    pub not_fully_idle: bool,
    pub updated_ms: u64,
}

impl Summary {
    pub fn finished(&self) -> bool {
        self.status == "CASCADE_RUN_STATUS_IDLE" && !self.not_fully_idle
    }
}

/// Decodes a `file://` URI into a filesystem path (percent-decoding UTF-8 bytes
/// and normalizing Windows `/C:/...` drive prefixes).
pub fn decode_file_uri(uri: &str) -> Option<String> {
    let raw = uri.strip_prefix("file://")?;
    let path = if raw.starts_with('/') {
        raw
    } else {
        let rest = raw.strip_prefix("localhost/")?;
        return decode_file_uri(&format!("file:///{rest}"));
    };
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let decoded = String::from_utf8(out).ok()?;
    let b = decoded.as_bytes();
    if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        Some(decoded[1..].to_string())
    } else {
        Some(decoded)
    }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parses `conversation_summaries.db` timestamps (`YYYY-MM-DD HH:MM:SS[.ffffff]+00:00`
/// or RFC 3339) into Unix epoch milliseconds.
pub fn parse_db_time(s: &str) -> u64 {
    let s = s.trim();
    if s.is_empty() {
        return 0;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return dt.timestamp_millis().max(0) as u64;
    }
    let normalized = if s.len() > 10 && s.as_bytes()[10] == b' ' {
        format!("{}T{}", &s[..10], &s[11..])
    } else {
        s.to_string()
    };
    chrono::DateTime::parse_from_rfc3339(&normalized)
        .map(|dt| dt.timestamp_millis().max(0) as u64)
        .unwrap_or(0)
}

fn first_workspace_cwd(uris_json: &str) -> String {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(uris_json) else {
        return String::new();
    };
    items
        .iter()
        .filter_map(|v| v.as_str())
        .find_map(decode_file_uri)
        .unwrap_or_default()
}

fn row_to_summary(r: &[String]) -> Option<Summary> {
    if r.len() < 7 || r[0].is_empty() {
        return None;
    }
    Some(Summary {
        id: r[0].clone(),
        title: r[1].clone(),
        cwd: first_workspace_cwd(&r[2]),
        parent_id: r[3].clone(),
        status: r[4].clone(),
        not_fully_idle: r[5] == "1" || r[5].eq_ignore_ascii_case("true"),
        updated_ms: parse_db_time(&r[6]),
    })
}

fn open_summaries_db(home: &Path) -> Option<Database> {
    let path = db_path(home);
    if !path.is_file() {
        return None;
    }
    Database::open(&path, true, false).ok()
}

const SUMMARY_COLS: &str = "SELECT conversation_id, COALESCE(title,''), COALESCE(workspace_uris,'[]'), COALESCE(parent_conversation_id,''), COALESCE(status,''), CAST(COALESCE(not_fully_idle,0) AS INTEGER), COALESCE(last_modified_time,'') FROM conversation_summaries";

/// Loads all conversation summaries keyed by `conversation_id`. Missing or
/// unreadable databases return an empty map so file-only indexing still works.
pub fn load_summaries(home: &Path) -> HashMap<String, Summary> {
    let Some(mut db) = open_summaries_db(home) else {
        return HashMap::new();
    };
    let Ok(rows) = db.rows(SUMMARY_COLS, &[]) else {
        return HashMap::new();
    };
    rows.iter()
        .filter_map(|r| row_to_summary(r))
        .map(|s| (s.id.clone(), s))
        .collect()
}

/// Looks up one conversation summary by `conversation_id` (used for resume).
pub fn lookup_summary(home: &Path, id: &str) -> Option<Summary> {
    let mut db = open_summaries_db(home)?;
    let sql = format!("{SUMMARY_COLS} WHERE conversation_id=?1 LIMIT 1");
    // Constants only; the id is bound
    let rows = db.rows(AssertSqlSafe(sql), &[id]).ok()?;
    rows.first().and_then(|r| row_to_summary(r))
}

/// Lists subagent child conversations for `parent_id` modified at or after `since`.
pub fn list_subagent_summaries(home: &Path, parent_id: &str, since: u64) -> Vec<Summary> {
    let Some(mut db) = open_summaries_db(home) else {
        return Vec::new();
    };
    let sql = format!("{SUMMARY_COLS} WHERE parent_conversation_id=?1 ORDER BY last_modified_time DESC LIMIT 40");
    // Constants only; the id is bound
    let Ok(rows) = db.rows(AssertSqlSafe(sql), &[parent_id]) else {
        return Vec::new();
    };
    let mut out: Vec<Summary> = rows
        .iter()
        .filter_map(|r| row_to_summary(r))
        .filter(|s| s.updated_ms >= since)
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.updated_ms));
    out.truncate(20);
    out
}

/// Strips `<USER_REQUEST>\n...\n</USER_REQUEST>` wrapper tags from Antigravity
/// `USER_INPUT` payloads so titles and events keep only the user's message.
pub fn strip_user_request_tags(text: &str) -> String {
    let trimmed = text.trim();
    let inner = trimmed
        .strip_prefix("<USER_REQUEST>")
        .unwrap_or(trimmed);
    let inner = inner
        .strip_suffix("</USER_REQUEST>")
        .unwrap_or(inner);
    inner.trim().to_string()
}
