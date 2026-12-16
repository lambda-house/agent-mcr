//! Check automatic approval review in the launch folder. Codex loads its own
//! config and managed requirements. No conversation or model turn is started.
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) const UNAVAILABLE: &str = "Codex could not confirm automatic review support";
pub(super) const DISABLED: &str = "Codex has automatic approval review disabled";
pub(super) const POLICY: &str = "Codex management policy restricts automatic approval review";
pub(super) const PROJECT: &str = "the project sets Codex's automatic review policy";
pub(super) const PROVIDER: &str =
    "the configured model provider has no verified automatic reviewer";
const OK: &str = "codex automatic reviewer available";
const MAX_OUTPUT: usize = 4096;

pub fn run_helper() -> bool {
    // The Windows parent first puts us in its job. A child created before
    // that assignment could outlive both this probe and its deadline.
    #[cfg(windows)]
    {
        use std::io::Read;
        let mut start = [0];
        if std::io::stdin().read_exact(&mut start).is_err() || start != [1] {
            println!("{UNAVAILABLE}");
            return false;
        }
    }
    let result = crate::codex_review_policy::probe();
    println!("{}", result.err().unwrap_or(OK));
    result.is_ok()
}

#[cfg_attr(test, allow(dead_code))]
pub fn check(
    dir: &Path,
    env: &[(String, String)],
    tmpdir: Option<&str>,
) -> Result<(), &'static str> {
    let until = Instant::now() + Duration::from_secs(2);
    let mut launch_env: Vec<_> = crate::runner::pty_env()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    launch_env.extend_from_slice(env);
    let exe = crate::peer::current_exe().map_err(|_| UNAVAILABLE)?;
    run(
        exe.to_str().ok_or(UNAVAILABLE)?,
        dir,
        &launch_env,
        tmpdir,
        until,
    )
}

fn verdict(success: bool, out: &str) -> Result<(), &'static str> {
    // The helper prints only a fixed verdict. Discard any login greeting.
    let last = out.lines().last().unwrap_or("");
    if success && last == OK {
        Ok(())
    } else {
        Err([DISABLED, POLICY, PROJECT, PROVIDER]
            .into_iter()
            .find(|reason| *reason == last)
            .unwrap_or(UNAVAILABLE))
    }
}

pub(super) fn requirements(answer: &Value) -> Result<(), &'static str> {
    let req = answer.get("requirements").ok_or(UNAVAILABLE)?;
    if req.is_null() {
        return Ok(());
    }
    if !req.is_object() {
        return Err(UNAVAILABLE);
    }
    let allows = |key: &str, word: &str| match req.get(key) {
        None | Some(Value::Null) => true,
        Some(value) => value
            .as_array()
            .is_some_and(|list| list.iter().any(|entry| entry.as_str() == Some(word))),
    };
    if !allows("allowedApprovalPolicies", "on-request")
        || !allows("allowedApprovalsReviewers", "auto_review")
        || req
            .pointer("/featureRequirements/guardian_approval")
            .is_some_and(|v| v.as_bool() != Some(true))
    {
        return Err(POLICY);
    }
    Ok(())
}

pub(super) fn feature(row: &Value) -> Result<(), &'static str> {
    match (
        row["name"].as_str(),
        row["stage"].as_str(),
        row["enabled"].as_bool(),
    ) {
        (Some("guardian_approval"), Some("stable"), Some(true)) => Ok(()),
        (Some("guardian_approval"), _, Some(false)) => Err(DISABLED),
        _ => Err(UNAVAILABLE),
    }
}

/// The check's line, for the login shell: it enters the folder with the same
/// words as the session it is for
#[cfg(unix)]
pub(crate) fn line(exe: &str, dir: &Path) -> Result<crate::agents::Line, &'static str> {
    let words = format!("{} {}", crate::agents::sh(exe), crate::codex_review_policy::FLAG);
    Ok(crate::agents::in_folder(dir.to_str().ok_or(UNAVAILABLE)?, &words))
}

#[cfg(unix)]
fn run(
    exe: &str,
    dir: &Path,
    env: &[(String, String)],
    tmpdir: Option<&str>,
    until: Instant,
) -> Result<(), &'static str> {
    let argv = crate::harness::session_argv(line(exe, dir)?, tmpdir);
    let ran =
        crate::bounded::run(&argv, Some(dir), env, until, MAX_OUTPUT).map_err(|_| UNAVAILABLE)?;
    verdict(ran.success, &ran.out)
}

#[cfg(windows)]
fn run(
    exe: &str,
    dir: &Path,
    env: &[(String, String)],
    _: Option<&str>,
    until: Instant,
) -> Result<(), &'static str> {
    use std::io::{Read, Seek, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    // The helper prints only its verdict here. Its own pipe from Codex
    // stays in memory; session configuration never goes to this file.
    let mut file = tempfile::tempfile().map_err(|_| UNAVAILABLE)?;
    let mut child = Command::new(exe)
        .arg(crate::codex_review_policy::FLAG)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(dir)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .stdout(file.try_clone().map_err(|_| UNAVAILABLE)?)
        .spawn()
        .map_err(|_| UNAVAILABLE)?;
    let job = match crate::runner::assign_job(Some(child.id())) {
        Ok(job) => job,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(UNAVAILABLE);
        }
    };
    let started = child
        .stdin
        .take()
        .is_some_and(|mut input| input.write_all(&[1]).is_ok());
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) if started => break Some(status),
            Ok(None)
                if started
                    && Instant::now() < until
                    && file.metadata().is_ok_and(|m| m.len() <= MAX_OUTPUT as u64) =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => break None,
        }
    };
    job.terminate();
    let _ = child.kill();
    let _ = child.wait();
    let status = result.ok_or(UNAVAILABLE)?;
    if file.metadata().map_err(|_| UNAVAILABLE)?.len() > MAX_OUTPUT as u64 {
        return Err(UNAVAILABLE);
    }
    let mut out = String::new();
    file.rewind()
        .and_then(|_| file.take(MAX_OUTPUT as u64).read_to_string(&mut out))
        .map_err(|_| UNAVAILABLE)?;
    verdict(status.success(), &out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_confirmed_reviewer_with_matching_management_policy_is_used() {
        assert_eq!(verdict(true, OK), Ok(()));
        assert_eq!(verdict(false, OK), Err(UNAVAILABLE));
        assert_eq!(verdict(false, POLICY), Err(POLICY));
        let row = serde_json::json!({"name":"guardian_approval", "stage":"stable", "enabled":true});
        assert_eq!(feature(&row), Ok(()));
        assert_eq!(
            feature(
                &serde_json::json!({"name":"guardian_approval", "stage":"stable", "enabled":false})
            ),
            Err(DISABLED)
        );
        assert_eq!(
            feature(&serde_json::json!({"name":"other", "stage":"stable", "enabled":true})),
            Err(UNAVAILABLE)
        );
        let response = |r: Value| serde_json::json!({"requirements":r});
        assert_eq!(requirements(&response(Value::Null)), Ok(()));
        assert_eq!(
            requirements(&response(
                serde_json::json!({"allowedApprovalPolicies":["on-request"]})
            )),
            Ok(())
        );
        for r in [
            serde_json::json!({"allowedApprovalPolicies":["never"]}),
            serde_json::json!({"allowedApprovalsReviewers":["user"]}),
            serde_json::json!({"featureRequirements":{"guardian_approval":false}}),
        ] {
            assert_eq!(requirements(&response(r)), Err(POLICY));
        }
        assert_eq!(requirements(&serde_json::json!({})), Err(UNAVAILABLE));
    }
}
