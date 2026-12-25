//! What looks like a credential in text an agent or a terminal produced
//! (MCR-124 M9, MCR-125). Defence in depth beside "no secrets" in the
//! guides: such text is kept on disk or pasted elsewhere. A refusal names the
//! place and never repeats the match.
//!
//! `cockpit::looks_secret` is this function (re-exported), so the cockpit
//! and Copy as task refuse the same shapes.

use serde_json::{json, Value};

/// The prefixes of the tokens and keys this operator's tools use, followed by
/// enough token characters to be one, an AWS key id, a bearer token, and a
/// private key block.
pub fn looks_secret(s: &str) -> bool {
    let token = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    let run = |rest: &str, ok: &dyn Fn(char) -> bool| rest.chars().take_while(|c| ok(*c)).count();
    const PREFIXES: [&str; 13] = ["xoxb-", "xoxp-", "xapp-", "ghp_", "gho_", "ghs_", "ghu_", "ghr_", "github_pat_", "sk-ant-", "sk-proj-", "sk-svcacct-", "glpat-"];
    for (at, _) in s.char_indices() {
        let rest = &s[at..];
        // A word that starts here, not the middle of one
        let starts = s[..at].chars().next_back().is_none_or(|c| !token(c));
        if starts && PREFIXES.iter().any(|p| rest.starts_with(p) && run(&rest[p.len()..], &token) >= 16) {
            return true;
        }
        if starts && rest.starts_with("sk-") && run(&rest[3..], &|c: char| c.is_ascii_alphanumeric()) >= 20 {
            return true;
        }
        if starts && rest.starts_with("AKIA") && run(&rest[4..], &|c: char| c.is_ascii_uppercase() || c.is_ascii_digit()) >= 16 {
            return true;
        }
        if rest.starts_with("Bearer ") && run(&rest[7..], &|c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~' | '+' | '/' | '=')) >= 20 {
            return true;
        }
    }
    s.contains("-----BEGIN") && s.contains("PRIVATE KEY")
}

/// Where `value` does not fit `T`, and what fits there, for the refusal of
/// arguments an agent sent: serde's own message quotes the value it stumbled
/// over, which can be a credential in a field of another type (MCR-445).
/// `path` may be empty.
pub fn misfit<T: serde::de::DeserializeOwned>(path: &str, value: &Value) -> String {
    let (place, fits) = place(path.to_string(), value, &|v| v, &|v| {
        let text = v.to_string();
        let mut wrong = Wrong::of(&serde_json::from_value::<T>(v).err()?);
        // Only a text has a position, and `Value`'s message has none in its words
        wrong.after = serde_json::from_str::<T>(&text).err().map_or(0, |e| text.len().saturating_sub(e.column()));
        Some(wrong)
    });
    let space = if place.is_empty() { "" } else { " " };
    format!("{place}{space}does not fit the schema: expected {fits}")
}

/// A settings file as `T`, or why not, as `misfit` says it: a file edited by
/// hand can hold a credential too. Of a text that is no JSON serde's own
/// words, which quote none of it.
pub fn from_slice<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    serde_json::from_slice::<T>(bytes).map_err(|e| {
        if !e.is_data() {
            return e.to_string();
        }
        match serde_json::from_slice::<Value>(bytes) {
            Err(e) => e.to_string(),
            // A `Value` keeps one of two fields of the same name, so only the text shows that
            Ok(value) if serde_json::from_value::<T>(value.clone()).is_ok() => format!("a field is there twice, at line {}", e.line()),
            Ok(value) => format!("{}, at line {}", misfit::<T>("", &value), e.line()),
        }
    })
}

/// What serde found wrong, without the value.
struct Wrong {
    /// Only that a field `T` needs is not there
    missing: bool,
    fits: String,
    /// How much of the text stands after the object it was found in: of a
    /// missing field the end of the object that lacks it
    after: usize,
}

impl Wrong {
    /// From the part of serde's message that serde wrote itself: the name of a
    /// missing field is `T`'s own; of any other the end, the value is before it.
    fn of(e: &serde_json::Error) -> Wrong {
        let text = e.to_string();
        if let Some(field) = text.strip_prefix("missing field `").and_then(|rest| rest.split('`').next()) {
            return Wrong { missing: true, fits: format!("the field `{field}`"), after: 0 };
        }
        Wrong { missing: false, fits: text.rfind(", expected ").map_or_else(|| "another form".into(), |at| text[at + ", expected ".len()..].to_string()), after: 0 }
    }
}

/// The first place in `value` that is `wrong` when it stands alone. `within`
/// puts what stands there back where it is in the whole. What stands alone
/// lacks the fields beside it, so that alone makes no place wrong; it does
/// where the list or object it is in fits when empty, and where the field is
/// missing further in than there (MCR-743).
fn place(path: String, value: &Value, within: &dyn Fn(Value) -> Value, wrong: &dyn Fn(Value) -> Option<Wrong>) -> (String, String) {
    let empty = match value {
        Value::Array(_) => wrong(within(json!([]))),
        Value::Object(_) => wrong(within(json!({}))),
        _ => None,
    };
    let holds = empty.as_ref().is_none_or(|w| w.missing);
    let bad = |v: Value| wrong(v).is_some_and(|w| !w.missing || empty.as_ref().is_none_or(|e| w.after > e.after));
    match value {
        // A list or an object where neither belongs is itself the place
        Value::Array(all) if holds => {
            for (i, v) in all.iter().enumerate() {
                let one = |v: Value| within(json!([v]));
                if bad(one(v.clone())) {
                    return place(format!("{path}[{i}]"), v, &one, wrong);
                }
            }
        }
        Value::Object(all) if holds => {
            for (key, v) in all {
                let one = |v: Value| within(Value::Object([(key.clone(), v)].into_iter().collect()));
                if bad(one(v.clone())) {
                    // A field `T` does not have is named by the sender
                    let name = if looks_secret(key) { "(name not shown)" } else { key };
                    let dot = if path.is_empty() { "" } else { "." };
                    return place(format!("{path}{dot}{name}"), v, &one, wrong);
                }
            }
        }
        _ => {}
    }
    (path, wrong(within(value.clone())).map_or_else(|| "another form".into(), |w| w.fits))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fake credentials, put together at run time so that no scanner takes this file for a leak.
    fn fakes() -> Vec<String> {
        let body = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
        vec![
            ["xo", "xb-", "1234-", body].concat(),
            ["xa", "pp-", body].concat(),
            ["gh", "p_", body].concat(),
            ["git", "hub_pat_", body].concat(),
            ["sk", "-ant-", body].concat(),
            ["sk", "-", body].concat(),
            ["AK", "IA", "ABCDEFGHIJ234567"].concat(),
            ["Bear", "er ", body, ".", body].concat(),
            ["-----BEGIN RSA ", "PRIVATE KEY-----"].concat(),
            ["xo", "xp-", "1234-", body].concat(),
            ["gh", "o_", body].concat(),
            ["gh", "s_", body].concat(),
            ["gh", "u_", body].concat(),
            ["gh", "r_", body].concat(),
            ["gl", "pat-", body].concat(),
            ["sk", "-proj-", "Ab_cd-", body].concat(),
            ["sk", "-svcacct-", body].concat(),
        ]
    }

    #[derive(Default, serde::Deserialize)]
    #[serde(default, deny_unknown_fields)]
    #[allow(dead_code)]
    struct Form {
        name: String,
        count: u64,
        refs: Vec<String>,
        inner: Option<Box<Form>>,
        list: Vec<Form>,
    }

    #[test]
    fn a_misfit_names_the_place_and_what_fits_and_never_the_value() {
        for secret in fakes() {
            // Serde's own message holds the end of what it quotes; this one must not
            let tricky = format!("{secret}, expected {secret}");
            for (value, place) in [
                (json!({"count": secret}), "form.count "),
                (json!({"count": tricky}), "form.count "),
                (json!({"name": "fine", "refs": secret}), "form.refs "),
                (json!({"refs": ["fine", {"a": secret}]}), "form.refs[1] "),
                (json!({"inner": {"inner": {"count": secret}}}), "form.inner.inner.count "),
                (json!({"list": [{"name": "fine"}, {"list": [{"count": secret}]}]}), "form.list[1].list[0].count "),
                (json!({"name": {secret.clone(): secret}}), "form.name "),
                (json!({secret.clone(): 1}), "form.(name not shown) "),
                (json!({"inner": secret}), "form.inner "),
                (json!(secret), "form "),
            ] {
                assert!(serde_json::from_value::<Form>(value.clone()).is_err(), "{value}");
                let said = misfit::<Form>("form", &value);
                assert!(said.starts_with(place) && !said.contains(&secret) && !looks_secret(&said), "{said}");
            }
        }
        assert_eq!(misfit::<Form>("", &json!({"count": "x"})), "count does not fit the schema: expected u64");
        assert_eq!(misfit::<Form>("form", &json!({"refs": "x"})), "form.refs does not fit the schema: expected a sequence");
    }

    /// Every field without a default: one entry alone is never complete
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct Strict {
        name: String,
        count: u64,
        more: Vec<Strict>,
    }

    #[test]
    fn a_misfit_is_found_where_fields_are_required() {
        for secret in fakes() {
            for (value, said) in [
                (json!({"name": "fine", "count": secret, "more": []}), "form.count does not fit the schema: expected u64"),
                (json!({"count": secret}), "form.count does not fit the schema: expected u64"),
                (json!({"name": "fine", "count": 1, "more": [{"name": secret, "count": 1, "more": secret}]}), "form.more[0].more does not fit the schema: expected a sequence"),
                (json!({"name": secret, "more": []}), "form does not fit the schema: expected the field `count`"),
                (json!({"name": "fine", "count": 1, "more": [], secret.as_str(): 1}), "form.(name not shown) does not fit the schema: expected one of `name`, `count`, `more`"),
                (json!({}), "form does not fit the schema: expected the field `name`"),
            ] {
                assert!(serde_json::from_value::<Strict>(value.clone()).is_err(), "{value}");
                assert_eq!(misfit::<Strict>("form", &value), said);
            }
            assert_eq!(misfit::<Vec<Strict>>("list", &json!([{"name": "a", "count": 1, "more": []}, {"name": secret, "count": 1}])), "list[1] does not fit the schema: expected the field `more`");
        }
    }

    /// MCR-743: an object in a required field, at any depth and in a list or a map
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct Outer {
        first: String,
        inner: Strict,
        named: std::collections::BTreeMap<String, Strict>,
        last: Option<Box<Outer>>,
        end: u64,
    }

    #[test]
    fn a_missing_field_is_named_where_it_is_missing() {
        for secret in fakes() {
            let fine = json!({"name": secret, "count": 1, "more": []});
            let whole = |field: &str, value: Value| {
                let mut v = json!({"first": secret, "inner": fine, "named": {"a": fine}, "end": 1});
                v[field] = value;
                v
            };
            let lacks = json!({"name": secret, "more": []});
            for (value, said) in [
                (whole("inner", lacks.clone()), "form.inner does not fit the schema: expected the field `count`"),
                (whole("inner", json!({})), "form.inner does not fit the schema: expected the field `name`"),
                (whole("inner", json!({"name": secret, "count": 1, "more": [fine, lacks]})), "form.inner.more[1] does not fit the schema: expected the field `count`"),
                (whole("named", json!({"a": fine, "b": lacks})), "form.named.b does not fit the schema: expected the field `count`"),
                (whole("named", json!({secret.as_str(): lacks})), "form.named.(name not shown) does not fit the schema: expected the field `count`"),
                (whole("last", whole("inner", lacks.clone())), "form.last.inner does not fit the schema: expected the field `count`"),
                // The object itself lacks one too: the first that is found
                (json!({"inner": lacks}), "form.inner does not fit the schema: expected the field `count`"),
                // Its own, beside one that is whole
                (json!({"first": secret, "inner": fine, "named": {"a": fine}}), "form does not fit the schema: expected the field `end`"),
                (json!({"inner": fine}), "form does not fit the schema: expected the field `first`"),
            ] {
                assert!(serde_json::from_value::<Outer>(value.clone()).is_err(), "{value}");
                assert_eq!(misfit::<Outer>("form", &value), said);
            }
        }
    }

    /// A file edited by hand: the place in it, and for a text that is no JSON serde's words, which hold none of it
    #[test]
    fn a_file_that_does_not_fit_is_told_by_its_place() {
        assert_eq!(from_slice::<Form>(br#"{"count": 2}"#).unwrap().count, 2);
        for secret in fakes() {
            let quoted = json!(secret);
            for (text, said) in [
                (format!("{{\n  \"count\": {quoted}\n}}"), "count does not fit the schema: expected u64, at line 2"),
                (format!("{{\"count\": 1, \"count\": 2, \"name\": {quoted}}}"), "a field is there twice, at line 1"),
                (quoted.to_string(), "does not fit the schema: expected struct Form, at line 1"),
                (format!("{{\"name\": {quoted}"), "EOF while parsing an object at line 1"),
                (format!("{{\"count\": {quoted}, "), "EOF while parsing"),
            ] {
                let e = from_slice::<Form>(text.as_bytes()).err().unwrap();
                assert!(e.starts_with(said) && !e.contains(&secret), "{e}");
            }
            let bare = from_slice::<Form>(format!("{{\"name\": {secret}}}").as_bytes()).err().unwrap();
            assert!(bare.contains(" at line 1 column ") && !bare.contains(&secret[..8]), "{bare}");
        }
    }

    #[test]
    fn credential_shapes_are_found_and_ordinary_words_are_not() {
        for secret in fakes() {
            assert!(looks_secret(&format!("use {secret} now")), "{secret}");
        }
        for fine in ["the ghp_ prefix of a token", "ask-anthropic", "AKIA keys rotate", "a Bearer token", "risk-free", "task-antelope-1234567890123456789"] {
            assert!(!looks_secret(fine), "{fine}");
        }
    }
}
