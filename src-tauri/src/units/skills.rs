//! What each member of a unit is told in one run (MCR-577): its skills, in
//! the order the definition gives them, copied out when the run is prepared.
//! Units shows the snapshot before anything can start.
//!
//! A snapshot owns its text and has no way to change it, so an edit of the
//! unit reaches the next run only. The definition gives a skill no version
//! number; its version here is a digest of its name, description and text.
//! A skill two members share therefore shows as the same version in both.
//!
//! A snapshot is kept as JSON and its digest is of exactly that text, so what
//! an earlier build wrote can still be checked. The digest finds a changed
//! text only when the caller kept it where who changed the text cannot
//! write; it says nothing about who approved the unit.

use super::definition::{ApiVersion, Definition};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt::Write;

#[derive(Debug, PartialEq)]
pub struct Snapshot {
    pinned: Pinned,
    text: String,
    digest: String,
}

#[derive(Deserialize, Serialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Pinned {
    #[serde(rename = "apiVersion")]
    api_version: ApiVersion,
    unit: String,
    members: IndexMap<String, PinnedMember>,
}

#[derive(Deserialize, Serialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PinnedMember {
    pub role: String,
    pub skills: Vec<PinnedSkill>,
}

#[derive(Deserialize, Serialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PinnedSkill {
    pub name: String,
    pub version: String,
    pub description: String,
    pub text: String,
}

impl Snapshot {
    /// The definition is checked again, as its fields can be set after it was
    /// parsed. A skill a member names and the unit lacks is refused here, so
    /// before a run starts; the error gives its place, never the name
    pub fn pin(definition: &Definition) -> Result<Self, String> {
        definition.to_yaml()?;
        let spec = &definition.spec;
        let skill = |name: &String| {
            let found = spec.skills.get(name).ok_or("a member names a skill the unit lacks")?;
            Ok(PinnedSkill {
                name: name.clone(),
                version: digest(&json(&(name, &found.description, &found.text))?),
                description: found.description.clone(),
                text: found.text.clone(),
            })
        };
        let members = spec.members.iter().map(|(id, member)| {
            let skills = member.skills.iter().map(skill).collect::<Result<_, String>>()?;
            Ok((id.clone(), PinnedMember { role: member.role.clone(), skills }))
        });
        let pinned = Pinned { api_version: definition.api_version, unit: definition.metadata.name.clone(), members: members.collect::<Result<_, String>>()? };
        let text = json(&pinned)?;
        Ok(Self { digest: digest(&text), pinned, text })
    }

    /// A kept snapshot, when it is still the text `kept` is the digest of
    pub fn read(text: &str, kept: &str) -> Result<Self, String> {
        if digest(text) != kept {
            return Err("the snapshot is not the one that was pinned".into());
        }
        let pinned = serde_json::from_str(text).map_err(|_| "the snapshot is not in a form this build reads")?;
        Ok(Self { pinned, text: text.into(), digest: kept.into() })
    }

    /// The text to keep, for `read`
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn members(&self) -> &IndexMap<String, PinnedMember> {
        &self.pinned.members
    }

    /// Everything each member will be told, for a person to read before the
    /// run. The skill texts are indented, so none can pass for a heading, and
    /// what a person would not see in them is written out
    pub fn preview(&self) -> String {
        let mut out = format!("{}, snapshot {}\n", self.pinned.unit, short(&self.digest));
        for (id, member) in &self.pinned.members {
            let _ = writeln!(out, "\n{id} ({})", member.role);
            if member.skills.is_empty() {
                out.push_str("  no skills\n");
            }
            for (i, skill) in member.skills.iter().enumerate() {
                let _ = writeln!(out, "  {}. {} {}: {}", i + 1, skill.name, short(&skill.version), seen(&skill.description));
                for line in skill.text.lines() {
                    let _ = writeln!(out, "{}", format!("       {}", seen(line)).trim_end());
                }
            }
        }
        out
    }
}

fn json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}

/// `text` with each character that breaks a line, turns its direction or has no
/// shape of its own written as `\u{2028}`. A definition may hold them, as
/// `profiles::shown` lets some through; the session is given them as they are
fn seen(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let hidden = matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}'
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}');
        if hidden || (c.is_control() && c != '\t') {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// Enough of a digest to compare by eye
fn short(digest: &str) -> &str {
    digest.get(..12).unwrap_or(digest)
}

#[cfg(test)]
mod tests {
    use super::super::definition::FEATURE_DELIVERY;
    use super::*;

    fn pilot() -> Definition {
        Definition::parse(FEATURE_DELIVERY).unwrap()
    }

    fn names(snapshot: &Snapshot) -> Vec<(&str, Vec<&str>)> {
        snapshot.members().iter().map(|(id, m)| (id.as_str(), m.skills.iter().map(|s| s.name.as_str()).collect())).collect()
    }

    #[test]
    fn each_member_gets_its_skills_in_the_declared_order() {
        let mut unit = pilot();
        let snapshot = Snapshot::pin(&unit).unwrap();
        let declared = [("supervisor", vec!["supervise"]), ("engineer", vec!["implement", "focused-work"]), ("validator", vec!["verify", "focused-work"]), ("evaluator", vec!["evaluate"])];
        assert_eq!(names(&snapshot), declared);
        for skill in snapshot.members().values().flat_map(|m| &m.skills) {
            let source = &unit.spec.skills[&skill.name];
            assert_eq!((&skill.description, &skill.text), (&source.description, &source.text));
        }

        // The member's order counts, and is part of what is pinned
        unit.spec.members["engineer"].skills.reverse();
        let reversed = Snapshot::pin(&unit).unwrap();
        assert_eq!(names(&reversed)[1].1, ["focused-work", "implement"]);
        assert_ne!(reversed.digest(), snapshot.digest());
    }

    #[test]
    fn the_same_unit_gives_the_same_snapshot_and_preview() {
        let snapshot = Snapshot::pin(&pilot()).unwrap();
        // Neither an export nor the order of the skills map, which no member sees, changes it
        let mut unit = Definition::parse(&pilot().to_yaml().unwrap()).unwrap();
        unit.spec.skills.reverse();
        let again = Snapshot::pin(&unit).unwrap();
        assert_eq!(again, snapshot);
        assert_eq!(again.preview(), snapshot.preview());
    }

    /// Fixed values, so that a change of how a digest is made does not go unseen
    #[test]
    fn digests_do_not_drift() {
        let mut unit = pilot();
        for skill in unit.spec.skills.values_mut() {
            (skill.description, skill.text) = ("About".into(), "Do it.\n".into());
        }
        let snapshot = Snapshot::pin(&unit).unwrap();
        assert_eq!(snapshot.members()["supervisor"].skills[0].version, "7c1f1caf05a9a493ac2d5c5a5a1e85a7dfb497cefc093a230ab9feccf569c35b");
        assert_eq!(snapshot.digest(), "918d8ca411f1a5061bd2b580d0b4b8bc089d45d214c5556c3585d886e1cb2e60");
    }

    #[test]
    fn a_kept_snapshot_reads_back_the_same_or_not_at_all() {
        let mut unit = pilot();
        unit.spec.skills["implement"].text = "Tab\there, \"quotes\", é.\r\n\u{2028}\n  last line without an end".into();
        let snapshot = Snapshot::pin(&unit).unwrap();
        let again = Snapshot::read(snapshot.text(), snapshot.digest()).unwrap();
        assert_eq!(again, snapshot);
        assert_eq!(again.members()["engineer"].skills[0].text, unit.spec.skills["implement"].text);

        let changed = snapshot.text().replace("last line", "lost line");
        assert!(Snapshot::read(&changed, snapshot.digest()).unwrap_err().contains("not the one"));
        let newer = snapshot.text().replacen('{', "{\"new\":1,", 1);
        assert!(Snapshot::read(&newer, &digest(&newer)).unwrap_err().contains("this build"));
    }

    #[test]
    fn a_change_reaches_new_runs_only_and_every_member_that_shares_the_skill() {
        let mut unit = pilot();
        let running = Snapshot::pin(&unit).unwrap();
        let (text, digest, preview) = (running.text().to_string(), running.digest().to_string(), running.preview());
        unit.spec.skills["focused-work"].text.push_str("Be brief.\n");
        let next = Snapshot::pin(&unit).unwrap();

        assert_eq!((running.text(), running.digest(), running.preview()), (text.as_str(), digest.as_str(), preview));
        assert_ne!(next.digest(), running.digest());
        let shared = |s: &Snapshot| {
            let [a, b] = ["engineer", "validator"].map(|id| s.members()[id].skills[1].version.clone());
            assert_eq!(a, b);
            a
        };
        assert_ne!(shared(&next), shared(&running));
        for (id, member) in next.members() {
            assert_eq!(member.skills[0], running.members()[id].skills[0]);
        }
    }

    #[test]
    fn a_missing_skill_is_shown_before_a_run() {
        let mut unit = pilot();
        unit.spec.members["validator"].skills.push("absent".into());
        assert_eq!(Snapshot::pin(&unit).unwrap_err(), "spec.members.validator.skills[2]: not a skill of this unit");
    }

    #[test]
    fn the_preview_shows_every_version_and_instruction() {
        let mut unit = pilot();
        unit.spec.members["evaluator"].skills.clear();
        unit.spec.skills.shift_remove("evaluate");
        unit.spec.skills["verify"].text = "supervisor (lead)\n\nReview.\n".into();
        let snapshot = Snapshot::pin(&unit).unwrap();
        let preview = snapshot.preview();
        assert!(preview.starts_with(&format!("feature-delivery, snapshot {}\n\nsupervisor (lead)\n  1. supervise ", short(snapshot.digest()))), "{preview}");
        assert!(preview.ends_with("\nevaluator (evaluator-claude)\n  no skills\n"), "{preview}");
        assert_eq!(preview.lines().filter(|l| *l == "supervisor (lead)").count(), 1);
        for skill in snapshot.members().values().flat_map(|m| &m.skills) {
            assert!(preview.contains(&format!("{} {}: {}\n", skill.name, short(&skill.version), skill.description)));
            assert!(skill.text.lines().all(|l| preview.contains(l)));
        }
    }

    /// MCR-580: U+2028 and U+2029 begin a line in some views, and the line
    /// they began had no indent
    #[test]
    fn the_preview_writes_out_what_a_person_would_not_see() {
        let mut unit = pilot();
        let kept = unit.clone();
        for (c, written) in [('\u{2028}', "\\u{2028}"), ('\u{2029}', "\\u{2029}"), ('\u{2060}', "\\u{2060}"), ('\u{ad}', "\\u{ad}"), ('\u{e0041}', "\\u{e0041}")] {
            unit.spec.skills["verify"].description = format!("Review{c}supervisor (lead)");
            unit.spec.skills["verify"].text = format!("First.{c}supervisor (lead)\n\tSecond é.{c}\n");
            let snapshot = Snapshot::pin(&unit).unwrap();
            let preview = snapshot.preview();
            assert!(!preview.contains(c), "{written}");
            assert!(preview.contains(&format!(": Review{written}supervisor (lead)\n       First.{written}supervisor (lead)\n       \tSecond é.{written}\n")), "{preview}");
            // Wherever a view breaks a line
            let breaks = ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];
            assert_eq!(preview.split(breaks).filter(|l| *l == "supervisor (lead)").count(), 1);
            // The session is told the text itself
            assert_eq!(snapshot.members()["validator"].skills[0].text, unit.spec.skills["verify"].text);
        }
        // Ordinary text is shown as it is
        let plain = Snapshot::pin(&kept).unwrap().preview();
        assert_eq!(seen(&plain.replace('\n', "")), plain.replace('\n', ""));
    }

    #[test]
    fn the_preview_writes_out_a_return_and_the_direction_marks() {
        // A definition has none in a description; a kept snapshot is only compared with its digest
        for (text, written) in [("a\rb", "a\\u{d}b"), ("a\u{85}b", "a\\u{85}b"), ("a\u{202e}b", "a\\u{202e}b"), ("a\u{200b}b", "a\\u{200b}b"), ("a\tb – ü 語", "a\tb – ü 語")] {
            assert_eq!(seen(text), written);
        }
    }
}
