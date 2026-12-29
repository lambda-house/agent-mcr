# Feature Delivery runs

The [service](harness-service.md) owns the Claude pilot (flag `work-units`).

## Consent

- Local (default) has no remote, opt-in, approval, delivery or draft.
- Work takes a Jira issue (lead reads it) or workgraph item. Only item checks, starts and looks ask memory. Looks compare text across sign-ins even if the item changed identity. Until the run ends, even revoked, only its lead may push unit branches, open and merge one PR.

One native dialog confirms Work launch, missing opt-in and charter. Refusal before dispatch undoes the save. Consent survives restarts and sign-ins per repository, remote, base, build, CI and charter until revoked or replaced. Launches and `check` reread the remote. Only a vault receipt proves revocation. A same-user writer can undo it. Starts cap auto-mode roots, servers and trust.

The question shows digest, counts, models and effort. A changed digest blocks launch. The manifest binds choices per run. An explicit model disables fallback. Only Claude checks account access.

Item edits bar `check` until the lead records reading them (Jira unchecked). The Supervisor, its lead or an operator session can fill the form by `unit_draft`. Replaced drafts expire. Drafts and manifests grant no rights.

## Runs

The lead adds missing criteria and starts engineers, then fresh validators after tests. An unjudged validator blocks another. Four verdicts or four losses end review. P1, P2 or unmet criteria bar approval. Corrections need reapproval, open P3s a Work issue. Never type findings into prompts.

Unassigned engineers wait for task_assign. Across leads, ready refuses pending delivery and review refuses open lead tasks unless allowOpenTask is set.

Members attest Git and CI. For a check command, Work’s `check` also compares the validator’s base with the lead’s fetched base. Protect the branch.

Revoke blocks damaged history. Restore only receipt-matching backups. History binds to the folder, issues and PRs across checkouts to the remote (SSH aliases differ). Before MCR-797 item names were global. New leads keep same-charter engineers and end others and unjudged validators unless held by unsent text or non-notification marks (any key without a record). At 8 MB change folders.

## Launch

Live's + starts Local. On a branch at checkout root each gets a worktree. Else one engineer shares the folder with a lead and read-only validator, no commits.

[Work](work.md) needs a granted checkout root. Lead and engineers share one [app-fetched](backend.md) origin base commit. Retrying or replacing a lead requires other runs ended unmerged.
