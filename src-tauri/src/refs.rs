//! Refs (MCR-427): what a task, a report, a wait or a need is about, in one
//! of two forms. `<project>/w-<N>` names an item of a work-graph project of
//! the agents' memory (`memory::DEFAULT_MEMORY`, the one the Work pane
//! reads); `jira:<KEY>` names a Jira issue. Both are checked strictly, by
//! the same rules as the Work pane (`work::project_ok`, `JIRA_KEY` in
//! `utils/work.ts`): a ref is text to show and a key to join on, never a
//! command, and the one link it may become is the pane's fixed Jira link.

use serde::Deserialize;
use serde_json::Value;

/// At most this many refs on one call, as a need's refs (`cockpit::MAX_LIST`)
pub const MAX_REFS: usize = 8;

/// The longest ref of either form: a project of 40 characters, `/w-` and 7
/// digits (a Jira ref is at most 23); a need's refs give a recognised ref
/// this budget, not the cockpit's 40 (review r3, P3-3)
pub const MAX_LEN: usize = 50;

/// An item id of a work graph: `w-` and a number without a leading zero, at most 7 digits
pub fn item_ok(id: &str) -> bool {
    id.strip_prefix("w-").is_some_and(|n| !n.is_empty() && n.len() <= 7 && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A Jira key as the pane links it: `^[A-Z][A-Z0-9]{1,9}-[0-9]{1,7}$`
pub fn jira_key_ok(key: &str) -> bool {
    let Some((project, number)) = key.split_once('-') else { return false };
    let p = project.as_bytes();
    (2..=10).contains(&p.len())
        && p[0].is_ascii_uppercase()
        && p.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && (1..=7).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit())
}

/// The project and item of a work ref (`demo/w-12`), if it is one
pub fn work_item(r: &str) -> Option<(&str, &str)> {
    let (project, item) = r.split_once('/')?;
    (crate::work::project_ok(project) && item_ok(item)).then_some((project, item))
}

/// Whether `r` has the shape of either form
pub fn form_ok(r: &str) -> bool {
    work_item(r).is_some() || r.strip_prefix("jira:").is_some_and(jira_key_ok)
}

/// Whether `r` is a ref of either form that does not look like a credential
/// (`secret_shape::looks_secret`): a project name may take a token's shape,
/// and refs are kept on disk and shown (review r3, P2-2)
pub fn ok(r: &str) -> bool {
    form_ok(r) && !crate::secret_shape::looks_secret(r)
}

/// Whether `r` claims one of the two forms, so it must pass `ok`: a need's
/// refs also take other ticket keys and links (`cockpit.rs`)
pub fn claims_form(r: &str) -> bool {
    r.starts_with("jira:") || r.contains("/w-")
}

const FORMS: &str = "a ref is <project>/w-<N> (a work item of memory mcr-agents, e.g. demo/w-12) or jira:<KEY> (e.g. jira:MCR-30)";

/// The `refs` of a tool call: none when absent or null; else a list of at
/// most `MAX_REFS` entries as given, each a ref of a form above, duplicates
/// dropped in order.
/// Anything else refuses the call, naming what is wrong.
pub fn of_args(args: &Value) -> Result<Vec<String>, String> {
    let list = match args.get("refs") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(list)) => list,
        Some(_) => return Err(format!("refs is a list: {FORMS}")),
    };
    // The list as given, before any entry is read (review r1, P2-4)
    if list.len() > MAX_REFS {
        return Err(format!("refs has more than {MAX_REFS} entries"));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut refs: Vec<String> = Vec::new();
    for (i, r) in list.iter().enumerate() {
        let Some(r) = r.as_str().filter(|r| form_ok(r)) else {
            return Err(format!("refs[{i}] is not a ref: {FORMS}"));
        };
        // Named by its place, never repeated: nothing of it is kept, logged or answered
        if !ok(r) {
            return Err(format!("refs[{i}] looks like a credential (a token or a key), so the call is refused. Refs are kept on disk and shown: never put a secret in one"));
        }
        if seen.insert(r) {
            refs.push(r.to_string());
        }
    }
    Ok(refs)
}

/// Refs a call declared, with the sign-in (`work::identity`) there was when
/// the call came in (review r2, P2-2): taken at the door, before any lookup
/// or spawn the call waits for, and carried with the refs to wherever they
/// are kept, so that a change of sign-in while the call is handled never
/// labels them with the later one
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Declared {
    pub refs: Vec<String>,
    /// The sign-in at the door; read only when `refs` is not empty
    pub under: String,
}

impl Declared {
    /// The refs of `args` (`of_args`), kept with `under`, the sign-in the
    /// call came in under
    pub fn of(args: &Value, under: &Entered) -> Result<Declared, String> {
        Ok(Declared { refs: of_args(args)?, under: under.0.clone() })
    }
}

/// The sign-in (`work::identity`) as a request came in at an entrance of
/// the service (review r3, P2-1): the only thing `Declared::of` takes. Made
/// by `Harness::enter` alone, at the control socket and the two bridges, as
/// each reads the frame and before any lookup
#[derive(Debug, Clone, PartialEq)]
pub struct Entered(String);

impl Entered {
    /// For `Harness::enter` only: a test holds every other place to it
    pub fn at_door(sign_in: String) -> Entered {
        Entered(sign_in)
    }
}

/// Refs as stored: a list of refs of the two forms, else none, without any
/// that looks like a credential (review r3, P2-2: one written by an earlier
/// build is dropped as it is read, so it is never shown or written again). A
/// bad value never costs the entry it belongs to (`read_store` drops an
/// entry it cannot read)
pub fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(list) if list.len() <= MAX_REFS && list.iter().all(|r| r.as_str().is_some_and(form_ok)) => list.iter().filter_map(|r| r.as_str().filter(|r| ok(r)).map(str::to_owned)).collect(),
        _ => Vec::new(),
    })
}

/// The schema of `refs` in a tool's input
pub fn schema() -> Value {
    serde_json::json!({
        "type": "array",
        "maxItems": MAX_REFS,
        "items": {"type": "string"},
        "description": "Optional: what this is about, at most 8. A work item of memory mcr-agents as <project>/w-<N> (demo/w-12), or a Jira issue as jira:<KEY> (jira:MCR-30)",
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_ref_is_a_work_item_or_a_jira_key_and_nothing_else() {
        for good in ["demo/w-12", "main/w-1", "a.b_c-d/w-9999999", "jira:MCR-30", "jira:AB-1", "jira:A1234567B9-1234567"] {
            assert!(ok(good), "{good}");
        }
        for bad in [
            "", "demo", "demo/", "/w-1", "demo/w-0", "demo/w-012", "demo/w-12345678", "demo/w-", "demo/W-1", "demo/x-1", "Demo/w-1", "-demo/w-1", "demo/w-1/w-2", "demo/w-1 ", " demo/w-1",
            "jira:", "jira:mcr-30", "jira:K-30", "jira:MCR30", "jira:MCR-", "jira:MCR-12345678", "jira:ABCDEFGHIJK-1", "jira:MCR-30 ", "jira:1MCR-30", "MCR-30", "https://teob.atlassian.net/browse/MCR-30",
            "demo/w-1\n", "jira:MCR-3\u{0}0", "javascript:alert(1)", "<b>demo/w-1</b>",
        ] {
            assert!(!ok(bad), "{bad:?}");
        }
        assert_eq!(work_item("demo/w-12"), Some(("demo", "w-12")));
        assert_eq!(work_item("jira:MCR-30"), None);
        // A project as long as memory takes, and no longer
        assert!(ok(&format!("{}/w-1", "a".repeat(40))) && !ok(&format!("{}/w-1", "a".repeat(41))));
    }

    /// The synthetic token of `a_refusal_never_repeats_an_entry_id_that_looks_like_a_credential`
    /// (harness.rs), put together at run time: a project name by the work
    /// graph's rule, and a credential by the detector's
    pub(crate) fn token_shaped() -> String {
        ["gh", "p_", "abcdefghij0123456789abcdef"].concat()
    }

    /// Review r3, P2-2: a ref may have a token's shape. It is refused by its
    /// place, its value never repeated, and one kept by an earlier build is
    /// dropped as it is read, the rest kept
    #[test]
    fn a_ref_that_looks_like_a_credential_is_refused_by_its_place_and_dropped_when_read() {
        let token = token_shaped();
        let r = format!("{token}/w-1");
        assert!(crate::work::project_ok(&token) && form_ok(&r) && crate::secret_shape::looks_secret(&r) && !ok(&r));
        let err = of_args(&json!({"refs": ["demo/w-1", r]})).unwrap_err();
        assert!(err.starts_with("refs[1] looks like a credential") && !err.contains(&token) && !err.contains("abcdefghij"), "{err}");
        #[derive(Deserialize)]
        struct Kept {
            #[serde(deserialize_with = "lenient")]
            refs: Vec<String>,
        }
        let kept: Kept = serde_json::from_value(json!({"refs": ["demo/w-1", r, "jira:MCR-30"]})).unwrap();
        assert_eq!(kept.refs, ["demo/w-1", "jira:MCR-30"]);
    }

    /// Review r1, P2-4: the cap is on the list as given, before an entry is read
    #[test]
    fn nine_copies_of_one_ref_are_more_than_eight() {
        let nine = vec!["demo/w-1"; 9];
        assert!(of_args(&json!({"refs": nine})).unwrap_err().contains("more than 8"));
        let mut eight_and_a_bad = vec![json!("demo/w-1"); 8];
        eight_and_a_bad.push(json!(1));
        assert!(of_args(&json!({"refs": eight_and_a_bad})).unwrap_err().contains("more than 8"));
    }

    #[test]
    fn refs_of_a_call_are_checked_whole_and_kept_in_order_once() {
        assert_eq!(of_args(&json!({})).unwrap(), Vec::<String>::new());
        assert_eq!(of_args(&json!({"refs": null})).unwrap(), Vec::<String>::new());
        assert_eq!(of_args(&json!({"refs": []})).unwrap(), Vec::<String>::new());
        assert_eq!(of_args(&json!({"refs": ["demo/w-2", "jira:MCR-30", "demo/w-2"]})).unwrap(), vec!["demo/w-2", "jira:MCR-30"]);
        assert!(of_args(&json!({"refs": "demo/w-2"})).unwrap_err().contains("refs is a list"));
        assert!(of_args(&json!({"refs": ["demo/w-2", 3]})).unwrap_err().contains("refs[1]"));
        assert!(of_args(&json!({"refs": ["demo/w-2", "MCR-1"]})).unwrap_err().contains("refs[1] is not a ref"));
        let nine: Vec<String> = (1..=9).map(|n| format!("demo/w-{n}")).collect();
        assert!(of_args(&json!({"refs": nine})).unwrap_err().contains("more than 8"));
        // Duplicates do not count against the bound
        let four_twice: Vec<String> = (1..=4).chain(1..=4).map(|n| format!("demo/w-{n}")).collect();
        assert_eq!(of_args(&json!({"refs": four_twice})).unwrap(), ["demo/w-1", "demo/w-2", "demo/w-3", "demo/w-4"]);
    }

    #[test]
    fn stored_refs_that_cannot_be_read_are_none() {
        #[derive(serde::Deserialize)]
        struct Holder {
            #[serde(default, deserialize_with = "lenient")]
            refs: Vec<String>,
        }
        let read = |v: Value| serde_json::from_value::<Holder>(v).unwrap().refs;
        assert_eq!(read(json!({"refs": ["demo/w-1"]})), vec!["demo/w-1"]);
        assert!(read(json!({})).is_empty());
        for bad in [json!("demo/w-1"), json!([1]), json!(["demo/w-1", "rm -rf"]), json!({"a": 1}), json!(null)] {
            assert!(read(json!({"refs": bad})).is_empty(), "{bad}");
        }
    }
}
