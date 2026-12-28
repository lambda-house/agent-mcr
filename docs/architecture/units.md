# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, `harness/unit_runtime.rs`).

## Modes and consent

- Local (default) needs no remote, opt-in or approval. No delivery rights.
- Work starts from a Jira issue or workgraph item; only an item's check and start ask memory, under one sign-in. After a switch past the spawn a member may read another item. Until its lead ends, even revoked, only it may push unit branches, open one PR and merge it.

One native dialog confirms each operator Work launch, plus missing opt-in and charter, in one save a refusal before dispatch undoes. Page clicks prove nothing (MCR-795). Consent lasts over restarts and sign-ins until repository, remote, base, build, CI or charter changes (MCR-797). Launches and `check` reread the remote. Only the vault's receipt proves a revoke: a same-user vault writer could undo one. Unit calls take member and run from their launch record. A run gets only the auto-mode root, servers and trust its start showed.

A Work run's manifest records what its question showed, item text as a digest. A start rebuilds it; a difference starts nothing. Members read it. It gives no rights and attests nothing. PR checks: what workflows at the base commit name.

## Review and recovery

An open P1 or P2 bars approval; Work needs an issue per open P3. Findings are never typed into prompts.

Members attest Git and CI. Work's `check` compares approved and recorded PR heads. It stops no command: protect the branch.

Revoking damaged history blocks it. Restore only a receipt-matching backup. A run is listed in its checkout, but holds its issue and PR number in all with that remote's host and path (an SSH alias is another). Histories before MCR-797 hold an item by name anywhere; in the same folder a PR number, and a Jira key while Live lists the lead. A new lead keeps its charter's engineers; those and unjudged validators of earlier ones end. A full history (8 MB) needs another folder.

## Launch from Live

Live's + starts the saved revision's Local lead where a session may start. At a checkout's top on a branch, members get worktrees. Elsewhere all share the folder: one engineer at a time, no commits, a read-only validator; overlaps are not held (MCR-682).

The [Work pane](work.md)'s form starts Work at a granted checkout's top. Lead and engineers start at one [app-fetched](backend.md) commit of `origin`'s base. An issue's next run, or an ended run's new lead, needs all others ended unmerged; the clock orders them.
