//! One local preset. Only the definition travels. No approval or project
//! binding can be read from YAML or written by these commands.
pub mod charter;
pub mod definition;
#[allow(dead_code)] // The run reads the merge gate; deployment and its test stay unrecorded (MCR-666).
pub mod delivery;
#[allow(dead_code)] // The run store consumes the snapshot accessors.
pub mod skills;

use crate::features;
use definition::{Definition, FEATURE_DELIVERY};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE: &str = "feature-delivery.json";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    yaml: String,
    revision: String,
}

fn enabled(dir: &Path) -> Result<(), String> {
    if !features::on(dir, None, features::WORK_UNITS) {
        return Err("Turn on Agent Units in Settings → Features.".into());
    }
    Ok(())
}

fn directory() -> Result<PathBuf, String> {
    let dir = crate::get_config_dir().map_err(|e| e.message)?;
    enabled(&dir)?;
    Ok(dir)
}

/// The portable format is broader than the one pilot the operator chose.
pub fn parse_pilot(text: &str) -> Result<Definition, String> {
    let unit = Definition::parse(text)?;
    let pilot = Definition::parse(FEATURE_DELIVERY)?;
    let spec = &unit.spec;
    if unit.metadata != pilot.metadata || spec.members.len() != pilot.spec.members.len()
        || !pilot.spec.members.keys().all(|id| spec.members.contains_key(id))
        || !pilot.spec.relations.iter().all(|r| spec.relations.contains(r))
        || !pilot.spec.inputs.iter().all(|i| spec.inputs.contains(i))
    {
        return Err("Keep the Feature Delivery name, members, relations and inputs.".into());
    }
    if spec.members["engineer"].max_sessions > 3 || spec.delivery.max_rounds != 4
        || spec.delivery.complete_after != definition::CompleteAfter::DeployedTests
    {
        return Err("Feature Delivery requires at most three engineers, four review rounds and deployed tests.".into());
    }
    Ok(unit)
}

pub fn load_revision(dir: &Path) -> Result<(String, String), String> {
    enabled(dir)?;
    // JSON can escape a byte as six bytes. The YAML has its own smaller cap.
    let Some(bytes) = features::read_capped(&dir.join(FILE), (6 * definition::MAX_FILE + 256) as u64)? else {
        return Ok((FEATURE_DELIVERY.into(), "shipped".into()));
    };
    let preset: Preset = serde_json::from_slice(&bytes).map_err(|_| format!("Cannot read {FILE}"))?;
    if preset.revision.len() != 32 || !preset.revision.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("Invalid revision in {FILE}"));
    }
    parse_pilot(&preset.yaml)?;
    Ok((preset.yaml, preset.revision))
}

pub(crate) fn save(dir: &Path, yaml: String, previous: &str) -> Result<String, String> {
    static SAVE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = SAVE.lock().map_err(|_| "Cannot lock the preset")?;
    if load_revision(dir)?.1 != previous {
        return Err("The preset changed. Export your draft and reopen Units before saving.".into());
    }
    parse_pilot(&yaml)?.to_yaml()?;
    // Even an identical import must have a new identity. One atomic replace
    // keeps the definition and its revision together across a crash.
    let preset = Preset { yaml, revision: crate::runner::random_id() };
    let bytes = serde_json::to_vec(&preset).map_err(|e| e.to_string())?;
    crate::atomic_write(&dir.join(FILE), &bytes).map_err(|e| e.to_string())?;
    Ok(preset.revision)
}

mod local;
pub(crate) use local::resolve;
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub async fn units_load() -> Result<serde_json::Value, String> {
    let (yaml, revision) = load_revision(&directory()?)?;
    Ok(serde_json::json!({ "yaml": yaml, "revision": revision, "shipped": FEATURE_DELIVERY, "runtime": true }))
}

#[tauri::command]
pub async fn units_save(text: String, previous: String) -> Result<String, String> {
    save(&directory()?, text, &previous)
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Preview {
    Invalid { error: String },
    Valid {
        definition: Box<Definition>,
        gaps: Vec<String>,
        skills: String,
        digest: String,
        blockers: Vec<String>,
        inference: Vec<String>,
        guidance: Vec<String>,
        checked: &'static [&'static str],
    },
}

fn preview(dir: &Path, text: &str) -> Result<Preview, String> {
    enabled(dir)?;
    let unit = match parse_pilot(text) {
        Ok(unit) => unit,
        Err(error) => return Ok(Preview::Invalid { error }),
    };
    let snapshot = skills::Snapshot::pin(&unit)?;
    let (here, _) = resolve(dir, &unit);
    let charter = charter::preview(&unit, &charter::Project::default(), &here, None)?;
    let (mut gaps, mut blockers) = (Vec::new(), Vec::new());
    for blocker in charter.blockers {
        match blocker {
            charter::Blocker::Role(gap) => gaps.push(gap),
            other => blockers.push(other.to_string()),
        }
    }
    if unit.spec.members["evaluator"].role == "evaluator-claude"
        && !here.roles.contains_key("evaluator-claude")
        && dir.join("roles.yaml").symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        gaps.push("The evaluator's role evaluator-claude is not among your roles. A run starts no evaluator, so nothing is needed: automatic evaluation is unavailable.".into());
    }
    Ok(Preview::Valid {
        definition: Box::new(unit),
        gaps,
        skills: snapshot.preview(),
        digest: charter.digest,
        blockers,
        inference: charter.inference.iter().map(|(role, model)| format!("{role}: {model}")).collect(),
        guidance: charter.guidance,
        checked: &charter::ENFORCEABLE,
    })
}

#[tauri::command]
pub async fn units_preview(text: String) -> Result<Preview, String> {
    preview(&directory()?, &text)
}

fn import(dir: &Path, path: &Path) -> Result<String, String> {
    enabled(dir)?;
    let bytes = features::read_capped(path, definition::MAX_FILE as u64)?.ok_or("File no longer exists")?;
    let text = String::from_utf8(bytes).map_err(|_| "Expected UTF-8 YAML")?;
    parse_pilot(&text)?;
    Ok(text)
}

#[tauri::command]
pub async fn units_import(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let dir = directory()?;
    let dialog = app.dialog().file().set_title("Import Feature Delivery draft").add_filter("YAML", &["yaml", "yml"]);
    let Some(file) = dialog.blocking_pick_file() else { return Ok(None) };
    import(&dir, &file.into_path().map_err(|_| "Invalid path")?).map(Some)
}

#[tauri::command]
pub async fn units_export(app: tauri::AppHandle, text: String) -> Result<bool, String> {
    let dir = directory()?;
    // Reparse the editor text, retaining map order even across JSON bridges.
    let yaml = parse_pilot(&text)?.to_yaml()?;
    let dialog = app.dialog().file().set_title("Export Feature Delivery").set_file_name("feature-delivery.yaml").add_filter("YAML", &["yaml", "yml"]);
    let Some(file) = dialog.blocking_save_file() else { return Ok(false) };
    let path = file.into_path().map_err(|_| "Invalid path")?;
    enabled(&dir)?;
    if !matches!(path.extension().and_then(|e| e.to_str()), Some("yml" | "yaml")) {
        return Err("Choose a .yaml or .yml file.".into());
    }
    crate::atomic_write(&path, yaml.as_bytes()).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn opt_in(dir: &Path) {
        fs::write(dir.join("features.json"), r#"{"preset":"alpha"}"#).unwrap();
    }

    #[test]
    fn disabled_by_default_and_rechecked_after_a_picker() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let file = dir.join("unit.yaml");
        fs::write(&file, FEATURE_DELIVERY).unwrap();
        assert!(load_revision(dir).is_err());
        assert!(preview(dir, FEATURE_DELIVERY).is_err());
        opt_in(dir);
        assert!(import(dir, &file).is_ok());
        fs::write(dir.join("features.json"), r#"{"preset":"alpha","on":{"work-units":false}}"#).unwrap();
        assert!(import(dir, &file).is_err());
        assert!(save(dir, FEATURE_DELIVERY.into(), "shipped").is_err());
        assert!(!dir.join(FILE).exists());
    }

    #[test]
    fn import_is_a_draft_and_identical_saves_change_identity() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        opt_in(dir);
        let file = dir.join("draft.yaml");
        let text = FEATURE_DELIVERY.replace("Feature delivery", "A different label");
        fs::write(&file, &text).unwrap();
        assert_eq!(import(dir, &file).unwrap(), text);
        assert!(!dir.join(FILE).exists());
        let first = save(dir, text.clone(), "shipped").unwrap();
        let second = save(dir, text.clone(), &first).unwrap();
        assert_ne!(first, second);
        assert!(save(dir, FEATURE_DELIVERY.into(), &first).is_err());
        let exported = parse_pilot(&text).unwrap().to_yaml().unwrap();
        assert!(!exported.contains(&second));
        fs::write(&file, exported).unwrap();
        assert_eq!(parse_pilot(&import(dir, &file).unwrap()).unwrap(), parse_pilot(&text).unwrap());
        for bad in [format!("{text}\napproved: true\n"), "x".repeat(definition::MAX_FILE + 1)] {
            fs::write(&file, &bad).unwrap();
            assert!(import(dir, &file).is_err());
            assert!(save(dir, bad, &second).is_err());
        }
        assert_eq!(load_revision(dir).unwrap(), (text, second));
        fs::write(dir.join(FILE), b"bad").unwrap();
        assert!(save(dir, FEATURE_DELIVERY.into(), "shipped").is_err());
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), b"bad");
    }

    #[test]
    fn only_the_claude_pilot_and_its_review_limits() {
        for (from, to) in [
            ("name: feature-delivery", "name: panel"), ("agent: claude", "agent: codex"),
            ("max_rounds: 4", "max_rounds: 8"), ("max_sessions: 3", "max_sessions: 4"),
            ("complete_after: deployed-tests", "complete_after: merge"),
        ] {
            assert!(parse_pilot(&FEATURE_DELIVERY.replace(from, to)).is_err(), "{from}");
        }
    }

    #[test]
    fn draft_charter_has_no_project_or_approval_and_reads_real_roles_and_skills() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        opt_in(dir);
        let read = |text: &str| serde_json::to_value(preview(dir, text).unwrap()).unwrap();
        let first = read(FEATURE_DELIVERY);
        assert!(first["gaps"].to_string().contains("starts no evaluator"));
        let lines = first["blockers"].to_string();
        assert!(lines.contains("not opted in") && lines.contains("not approved"));
        assert!(first["skills"].as_str().unwrap().contains("engineer (implementer)"));
        assert!(!first["inference"].as_array().unwrap().is_empty());
        let missing = read(&FEATURE_DELIVERY.replace("role: implementer", "role: absent"));
        assert!(missing["gaps"].to_string().contains("absent"));
        assert_ne!(missing["digest"], first["digest"]);
        fs::write(dir.join("roles.yaml"), "invalid").unwrap();
        assert!(read(FEATURE_DELIVERY)["gaps"].to_string().contains("implementer"));
    }
}
