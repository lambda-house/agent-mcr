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
/// `T` must read an empty object and a list with one entry: every field has
/// a default. `path` may be empty.
pub fn misfit<T: serde::de::DeserializeOwned>(path: &str, value: &Value) -> String {
    let (place, fits) = place(path.to_string(), value, &|v| v, &|v| serde_json::from_value::<T>(v).err().map(|e| expected(&e)));
    let space = if place.is_empty() { "" } else { " " };
    format!("{place}{space}does not fit the schema: expected {fits}")
}

/// The end of serde's message, which serde wrote itself; the value is before it.
fn expected(e: &serde_json::Error) -> String {
    let text = e.to_string();
    text.rfind(", expected ").map_or_else(|| "another form".into(), |at| text[at + ", expected ".len()..].to_string())
}

/// The first place in `value` that is `wrong` when it stands alone. `within`
/// puts what stands there back where it is in the whole.
fn place(path: String, value: &Value, within: &dyn Fn(Value) -> Value, wrong: &dyn Fn(Value) -> Option<String>) -> (String, String) {
    match value {
        // A list or an object where neither belongs is itself the place
        Value::Array(all) if wrong(within(json!([]))).is_none() => {
            for (i, v) in all.iter().enumerate() {
                let one = |v: Value| within(json!([v]));
                if wrong(one(v.clone())).is_some() {
                    return place(format!("{path}[{i}]"), v, &one, wrong);
                }
            }
        }
        Value::Object(all) if wrong(within(json!({}))).is_none() => {
            for (key, v) in all {
                let one = |v: Value| within(Value::Object([(key.clone(), v)].into_iter().collect()));
                if wrong(one(v.clone())).is_some() {
                    // A field `T` does not have is named by the sender
                    let name = if looks_secret(key) { "(name not shown)" } else { key };
                    let dot = if path.is_empty() { "" } else { "." };
                    return place(format!("{path}{dot}{name}"), v, &one, wrong);
                }
            }
        }
        _ => {}
    }
    (path, wrong(within(value.clone())).unwrap_or_else(|| "another form".into()))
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
