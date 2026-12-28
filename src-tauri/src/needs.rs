//! What needs the operator (MCR-568, MCR-724): the one list behind the "N need
//! you" button, the list it opens and the cockpit. Pure: the cockpit's rows and
//! what the service knows of each session go in, both taken under one lock.
//! Whether a report is open is read from the report, never from a session's
//! mark, and a row and a report are matched by id, never by words.
//! Nothing here decides what a click may do; `cockpit.rs` does.

use std::collections::BTreeSet;

use serde_json::{json, Value};

/// An open `needs_human` report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Open {
    pub id: String,
    pub text: String,
    pub since: u64,
    pub repeats: u32,
    pub answer_from: String,
}

/// What of one session may ask for the operator.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub id: String,
    pub ended: bool,
    /// Its reports were made by the hosted Supervisor, which publishes under the part of the root
    pub root: bool,
    pub report: Option<Open>,
    /// It asks at a prompt: since when, and the words on its mark; none when
    /// they may hold a command line, which the app has from the session list
    pub prompt: Option<(u64, String)>,
    /// Another mark that waits for the operator: since when, and its words
    pub mark: Option<(u64, String)>,
    /// That mark has no row in the cockpit whatever else is shown: a notice
    /// that was not taken, a conversation the harness did not start
    pub unlisted: bool,
    /// Messages or tasks wait at its input box: since when, and why
    pub work: Option<(u64, String)>,
    /// The work item of the unit run it leads changed, and it did not record that it read the new text: since when (MCR-796)
    pub item: Option<u64>,
    /// What the watchdog found (D20): since when, and the rule's words
    pub flags: Vec<(u64, String)>,
}

impl Look {
    /// It waits for the operator. An ended session only by its open report
    pub fn waits(&self) -> bool {
        self.report.is_some() || (!self.ended && (self.prompt.is_some() || self.mark.is_some() || self.work.is_some() || self.item.is_some() || !self.flags.is_empty()))
    }
}

/// Published, and neither answered since nor of a session that is gone.
fn stands(a: &Value) -> bool {
    a.get("ownerTyped").is_none() && a.get("sessionEnded").is_none()
}

fn cites(a: &Value, report: &str) -> bool {
    a["live"]["report"]["id"] == report
        || ((a["derived"] == "report" || a["live"]["reportOpen"] == true) && a["source"].as_array().is_some_and(|s| s.iter().any(|r| r == report)))
}

/// Every action with `waits`, whether it counts, and a row for each session
/// that waits for the operator and that no row which counts speaks of.
/// `endedReport` and `asker` name the session whose open report a row holds:
/// one that ended, or one whose card is behind.
pub fn rows(actions: &[Value], looks: &[Look]) -> Vec<Value> {
    let mut out: Vec<Value> = actions
        .iter()
        .map(|a| {
            let mut a = a.clone();
            a["waits"] = json!(stands(&a));
            a
        })
        .collect();
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    for look in looks.iter().filter(|l| l.waits()) {
        let id = look.id.as_str();
        let about = |a: &Value| a["where"]["session"] == id || (a["where"]["session"].as_str().unwrap_or("").is_empty() && (a["by"] == id || (look.root && a["by"] == crate::cockpit::ROOT)));
        let own = |a: &Value| a["by"] == id || (look.root && a["by"] == crate::cockpit::ROOT);
        let row = |key: String, kind: &str, derived: &str, title: &str, since: u64, detail: &str| json!({ "id": key, "kind": kind, "derived": derived, "where": { "session": id }, "since": since, "title": title, "detail": detail, "waits": true });
        if let Some(r) = &look.report {
            let speaks = out.iter().position(|a| stands(a) && cites(a, &r.id));
            // Its own card, though the operator typed there or the session ended since
            let behind = out.iter().enumerate().position(|(i, a)| !taken.contains(&i) && !stands(a) && own(a) && cites(a, &r.id));
            match (speaks, behind) {
                (Some(i), _) if !look.ended => {
                    taken.insert(i);
                }
                (Some(i), _) | (None, Some(i)) if !taken.contains(&i) => {
                    taken.insert(i);
                    out[i]["waits"] = json!(true);
                    out[i][if look.ended { "endedReport" } else { "asker" }] = json!(id);
                }
                _ => {
                    let (key, title) = if look.ended { (format!("report:{id}:{}", r.since), "It ended with an open report for you") } else { (format!("report:{}", r.id), "It needs you") };
                    let mut own = row(key, "report", "report", title, r.since, &r.text);
                    own["source"] = json!([r.id]);
                    if r.repeats > 0 {
                        own["repeats"] = json!(r.repeats);
                    }
                    if !r.answer_from.is_empty() {
                        own["answerFrom"] = json!(r.answer_from);
                    }
                    if look.ended {
                        own["endedReport"] = json!(id);
                    }
                    taken.insert(out.len());
                    out.push(own);
                }
            }
        }
        if look.ended {
            continue;
        }
        if let Some((since, text)) = &look.prompt {
            match out.iter_mut().find(|a| stands(a) && about(a) && (a["derived"] == "prompt" || a["live"]["prompt"].is_u64())) {
                // The cockpit's row names no reason: what the agent asks is on the mark
                Some(a) if a["derived"] == "prompt" && a.get("detail").is_none() && !text.is_empty() => a["detail"] = json!(text),
                Some(_) => {}
                None => out.push(row(format!("prompt:{id}"), "answer_prompt", "prompt", "It asks for your answer in its terminal", *since, text)),
            }
        }
        // A row of the harness's own on this session says already that it wants a look
        let seen = |a: &Value| stands(a) && about(a) && (a.get("derived").is_some() || ["prompt", "held", "report", "waits"].iter().any(|k| !a["live"][*k].is_null()));
        if let Some((since, text)) = look.mark.as_ref().filter(|_| look.unlisted || !out.iter().any(seen)) {
            out.push(row(format!("mark:{id}"), "human_wait", "report", "It needs a look in its terminal", *since, text));
        }
        // What waits at the input box is said on the session's first row, or in one of its own (MCR-693, MCR-706)
        if let Some((since, text)) = &look.work {
            match out.iter_mut().find(|a| seen(a)) {
                Some(a) => a["work"] = json!(text),
                None => out.push(row(format!("work:{id}"), "human_wait", "report", "Messages or tasks wait at its input box", *since, text)),
            }
        }
        if let Some(since) = look.item {
            out.push(row(format!("item:{id}"), "human_wait", "report", "The work item of its run changed", since, "The run goes on, and its merge check refuses until the lead recorded that it read the new text. Unit runs shows the run."));
        }
        // Last, and only of a session no other row brings the operator to: its own row in the list of sessions has each flag
        if let Some((since, text)) = look.flags.first().filter(|_| !out.iter().any(|a| stands(a) && about(a))) {
            let more: Vec<&str> = look.flags[1..].iter().map(|(_, text)| text.as_str()).collect();
            out.push(row(format!("flag:{id}"), "human_wait", "report", text, *since, &more.join(". ")));
        }
    }
    out
}

/// The row that stands while the session tracker's journal takes nothing (D20,
/// rule 5). It holds no session's words.
pub fn journal_down() -> Value {
    json!({
        "id": "journal", "kind": "external", "derived": "report", "waits": true,
        "title": "The history of your sessions is not being recorded",
        "detail": "Sessions, reports and questions work as before. See if the disk is full or the folder can't be written; the service's log says what went wrong. Restarting the service tries again.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(id: &str) -> Look {
        Look { id: id.into(), ..Look::default() }
    }

    fn open(id: &str) -> Option<Open> {
        Some(Open { id: id.into(), text: format!("text of {id}"), since: 5, ..Open::default() })
    }

    fn card(by: &str, id: &str, sources: &[&str]) -> Value {
        json!({ "id": id, "by": by, "title": "Which one?", "kind": "decision", "where": { "session": by }, "source": sources, "live": { "reportOpen": true }, "updated": 3 })
    }

    fn counted(rows: &[Value]) -> Vec<&str> {
        rows.iter().filter(|r| r["waits"] == true).map(|r| r["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn a_report_is_one_row_and_its_own_card_speaks_for_it() {
        let a = Look { report: open("r1"), ..look("a") };
        assert_eq!(counted(&rows(&[], std::slice::from_ref(&a))), ["report:r1"]);
        assert_eq!(counted(&rows(&[card("a", "n", &["r1"])], std::slice::from_ref(&a))), ["n"]);
        // The same words, and another report: two questions
        assert_eq!(counted(&rows(&[card("a", "n", &["r0"])], std::slice::from_ref(&a))), ["n", "report:r1"]);
        // The operator typed there, and the report is still open
        let mut behind = card("a", "n", &["r1"]);
        behind["ownerTyped"] = json!(9);
        let out = rows(&[behind.clone()], std::slice::from_ref(&a));
        assert_eq!((counted(&out), &out[0]["asker"]), (vec!["n"], &json!("a")));
        assert_eq!(counted(&rows(&[behind], &[look("a")])), Vec::<&str>::new());
    }

    #[test]
    fn an_ended_session_counts_by_its_open_report_only() {
        let gone = Look { ended: true, report: open("r1"), prompt: Some((1, "x".into())), work: Some((1, "y".into())), ..look("a") };
        let out = rows(&[], std::slice::from_ref(&gone));
        assert_eq!((counted(&out), &out[0]["endedReport"]), (vec!["report:a:5"], &json!("a")));
        let mut own = card("a", "n", &["r1"]);
        own["sessionEnded"] = json!(true);
        let out = rows(&[own], std::slice::from_ref(&gone));
        assert_eq!((counted(&out), &out[0]["endedReport"]), (vec!["n"], &json!("a")));
        assert!(rows(&[], &[Look { report: None, ..gone }]).is_empty());
    }

    /// MCR-693, MCR-694, MCR-706: a mark that hides the wait hides it no more.
    #[test]
    fn work_that_waits_is_said_whatever_mark_the_session_has() {
        let work = Some((7, "A message waits".to_string()));
        let out = rows(&[], &[Look { work: work.clone(), ..look("a") }]);
        assert_eq!((counted(&out), &out[0]["detail"]), (vec!["work:a"], &json!("A message waits")));
        let out = rows(&[], &[Look { work: work.clone(), report: open("r1"), ..look("a") }]);
        assert_eq!((counted(&out), &out[0]["work"]), (vec!["report:r1"], &json!("A message waits")));
        let out = rows(&[], &[Look { work, prompt: Some((1, "Run it?".into())), ..look("a") }]);
        assert_eq!((counted(&out), &out[0]["work"], &out[0]["detail"]), (vec!["prompt:a"], &json!("A message waits"), &json!("Run it?")));
    }

    /// MCR-796: beside any other row, as it is the operator's to know; gone with the session
    #[test]
    fn a_changed_work_item_has_a_row_in_fixed_words() {
        let a = Look { item: Some(9), report: open("r1"), ..look("a") };
        let out = rows(&[], std::slice::from_ref(&a));
        assert_eq!(counted(&out), ["report:r1", "item:a"]);
        assert_eq!((&out[1]["title"], &out[1]["since"]), (&json!("The work item of its run changed"), &json!(9)));
        assert!(!counted(&rows(&[], &[Look { ended: true, ..a }])).contains(&"item:a"));
    }

    #[test]
    fn a_notice_that_was_not_taken_has_a_row_beside_any_other() {
        let mark = Some((4, "A notice was not taken".to_string()));
        assert_eq!(counted(&rows(&[], &[Look { mark: mark.clone(), report: open("r1"), ..look("a") }])), ["report:r1"]);
        assert_eq!(counted(&rows(&[], &[Look { mark, unlisted: true, report: open("r1"), ..look("a") }])), ["report:r1", "mark:a"]);
    }

    #[test]
    fn what_the_watchdog_found_has_one_row_where_no_other_speaks_of_the_session() {
        let flags = vec![(4, "May be stuck".to_string()), (6, "It waits".to_string())];
        let a = Look { flags, ..look("a") };
        let out = rows(&[], std::slice::from_ref(&a));
        assert_eq!((counted(&out), &out[0]["title"], &out[0]["detail"], &out[0]["since"]), (vec!["flag:a"], &json!("May be stuck"), &json!("It waits"), &json!(4)));
        assert_eq!(counted(&rows(&[], &[Look { report: open("r1"), ..a.clone() }])), ["report:r1"]);
        assert!(rows(&[], &[Look { ended: true, ..a }]).is_empty());
    }

    /// Any marks and any cards (MCR-568): each session that waits has a row
    /// that counts, each open report exactly one, and no row comes twice.
    #[test]
    fn each_session_that_waits_has_a_row_and_each_report_one() {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut pick = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        for case in 0..5_000 {
            let looks: Vec<Look> = (0..4)
                .map(|i| Look {
                    id: format!("s{i}"),
                    ended: pick(4) == 0,
                    root: i == 0,
                    report: if pick(2) == 0 { open(&format!("r{i}")) } else { None },
                    prompt: (pick(4) == 0).then(|| (1, "p".into())),
                    mark: (pick(4) == 0).then(|| (2, "m".into())),
                    unlisted: pick(2) == 0,
                    work: (pick(4) == 0).then(|| (3, "w".into())),
                    item: (pick(4) == 0).then_some(4),
                    flags: (0..pick(3)).map(|f| (f, format!("f{f}"))).collect(),
                })
                .collect();
            let actions: Vec<Value> = (0..pick(5))
                .map(|n| {
                    let by = pick(5);
                    let by = if by == 4 { crate::cockpit::ROOT.to_string() } else { format!("s{by}") };
                    let cited = format!("r{}", pick(4));
                    let mut a = card(&by, &format!("n{n}"), &[&cited]);
                    a["live"]["reportOpen"] = json!(looks.iter().any(|l| l.report.as_ref().is_some_and(|r| r.id == cited)));
                    match pick(4) {
                        0 => a["ownerTyped"] = json!(9),
                        1 => a["sessionEnded"] = json!(true),
                        _ => {}
                    }
                    a
                })
                .collect();
            let out = rows(&actions, &looks);
            let keys: BTreeSet<_> = out.iter().map(|r| (r["by"].to_string(), r["id"].to_string())).collect();
            assert_eq!(keys.len(), out.len(), "case {case}: {out:?}");
            for l in &looks {
                let on = |r: &&Value| r["waits"] == true && (r["where"]["session"] == l.id.as_str() || l.report.as_ref().is_some_and(|o| r["source"].as_array().is_some_and(|s| s.iter().any(|c| *c == o.id.as_str()))));
                assert!(!l.waits() || out.iter().any(|r| on(&r)), "case {case}: {l:?} has no row in {out:?}");
                if let Some(r) = &l.report {
                    let made = out[actions.len()..].iter().filter(|a| cites(a, &r.id)).count();
                    let spoken = out[..actions.len()].iter().filter(|a| a["waits"] == true && cites(a, &r.id)).count();
                    assert!(made <= 1 && made + spoken >= 1, "case {case}: {r:?} in {out:?}");
                }
            }
        }
    }
}
