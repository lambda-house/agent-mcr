//! A bounded view of the same book read that feeds the tracker. No journal
//! reads on Live's list path and no task text in the tracker's record.
use super::{plan, Book};
use crate::harness::Store;
use crate::tracker::{Record, Step};
use serde_json::{json, Value};

pub(super) fn line(text: &str) -> String {
    text.chars().take(160).map(|c| if c.is_control() || plan::unseen(c) { ' ' } else { c }).collect()
}

impl Book {
    pub(super) fn tile(&self, record: &Record) -> Value {
        let Some(first) = self.records.iter().find(|e| e.run_id == record.run) else { return Value::Null };
        let repository = self.pins.get(&first.digest).and_then(|pin| pin["binding"]["repository"].as_str()).filter(|path| path.len() <= 4096);
        let mut rounds = Vec::new();
        let mut pr = None;
        let mut phase = "building";
        let mut exhausted = false;
        let checked = self.checked(&record.run).map(|(head, _)| head);
        for fact in &record.facts {
            match &fact.step {
                Step::PullRequest { pr: number, .. } => pr = Some(*number),
                Step::Verdict { round, verdict, p1, p2, p3 } if rounds.len() < 4 => {
                    let head = record.launches.iter().find(|l| l.session == fact.session).and_then(|l| l.head.as_ref()).map(|h| h.chars().take(7).collect::<String>());
                    rounds.push(json!({"round":round,"validator":line(&fact.session),"head":head,"verdict":line(verdict),"counts":[p1,p2,p3]}));
                    exhausted = Some(*round) == record.max && verdict != "approve";
                    phase = match verdict.as_str() {
                        "approve" if record.local => "approved",
                        "approve" => "waiting for checks",
                        _ => "building",
                    };
                }
                // The gate still allows the checked PR head while a different one is being built.
                Step::CheckAllowed { head, .. } if checked.as_ref() == Some(head) => phase = "checks passed",
                Step::Ready { head: Some(head) } if checked.as_ref() == Some(head) => {}
                Step::Ready { .. } | Step::CriteriaRecorded { .. } => phase = "building",
                _ => {}
            }
        }
        if self.merged(&record.run) {
            phase = "merged";
        } else if exhausted {
            phase = "round limit reached";
        } else if self.base_moved(&record.run).is_some() {
            phase = if record.max == Some(rounds.len() as u64) { "round limit reached" } else { "new review needed" };
        }
        // A lost validator consumes no round. Only the last launch can still be reviewing.
        let reviewing = record.launches.iter().rev().find(|l| l.seat == "validator")
            .filter(|l| !rounds.iter().any(|r| r["validator"] == l.session)).map(|l| line(&l.session));
        json!({"repository":repository,"issue":line(&first.issue),"local":record.local,"pr":pr,
            "phase":phase,"reviewing":reviewing,"max":record.max,"rounds":rounds})
    }
}

impl Store {
    pub(in crate::harness) fn mark_unit_runs(&self, rows: &mut [Value]) {
        for row in rows {
            let Some(run) = row["meta"]["unitRun"].as_str() else { continue };
            let Some(session) = row["id"].as_str().and_then(|id| self.sessions.get(id)) else { continue };
            if session.unit_run.as_deref() != Some(run) { continue; }
            if let Some(shown) = self.runs.get(run).filter(|s| !s.tile.is_null()) {
                row["unit"] = shown.tile.clone();
            } else if session.unit_project.is_some() {
                // The launch is known even if startup recovery is slow or the
                // book is unavailable. Reserve the same tile without guessing a phase.
                let repo = row["harness"]["worktree"]["repo"].as_str().or_else(|| row["cwd"].as_str()).filter(|p| p.len() <= 4096);
                row["unit"] = json!({"repository":repo,"issue":format!("Unit run {}", run.chars().take(8).collect::<String>()),
                    "local":session.unit_project.as_deref().is_some_and(|p| p.starts_with(super::LOCAL)),"pr":null,"phase":"Run details unavailable","reviewing":null,"max":null,"rounds":[]});
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::harness::lock;
    use crate::harness::unit_runtime::{tests::verdict_of, told::tests::Rig};

    #[test]
    fn live_follows_confirmed_reviews_and_uses_no_report_text() {
        let rig = Rig::started("livetile", Some(json!({"kind":"workItem","project":"demo","id":"w-3"})), true);
        let lead = &rig.lead;
        let tile = || {
            let mut rows = [json!({"id":lead,"meta":{"unitRun":rig.run}})];
            lock(&rig.h.store).mark_unit_runs(&mut rows);
            rows[0]["unit"].take()
        };
        assert_eq!(lock(&rig.h.store).sessions[lead].unit_title.as_deref(), Some("The item"));
        assert_eq!(tile()["issue"], "demo/w-3");
        assert_eq!(tile()["phase"], "building");
        super::super::tests::plan_for(&rig.h, lead);
        let engineer = rig.engineer();
        let head = rig.commit();
        rig.unit(&engineer, json!({"action":"ready","head":head})).unwrap();
        let validator = rig.review(&head);
        assert_eq!(tile()["reviewing"], validator);
        assert_eq!(tile()["max"], 4);
        let finding = json!({"severity":"P3","title":"private words","where":"here"});
        rig.unit(&validator, verdict_of("approve", json!({"findings":[finding]}))).unwrap();
        let view = tile();
        assert_eq!(view["phase"], "waiting for checks");
        assert_eq!(view["pr"], 7);
        assert!(view["reviewing"].is_null());
        assert_eq!(view["rounds"], json!([{"round":1,"validator":validator,"head":&head[..7],"verdict":"approve","counts":[0,0,1]}]));
        assert!(!view.to_string().contains("private words"));
        rig.unit(lead, json!({"action":"followup","finding":"1.1","issue":"jira:MCR-1235"})).unwrap();
        rig.unit(lead, json!({"action":"check","head":head,"pr":7,"ci":"passed"})).unwrap();
        assert_eq!(tile()["phase"], "checks passed");
        rig.unit(lead, json!({"action":"merged","commit":"e".repeat(40)})).unwrap();
        assert_eq!(tile()["phase"], "merged");
        assert_eq!(line(&"🙂".repeat(200)).chars().count(), 160);
        rig.stop();
    }
}
