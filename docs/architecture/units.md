# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, `harness/unit_runtime.rs`).

## Modes and consent

- Local (default) needs no remote, opt-in or approval. No delivery rights.
- Work starts from a Jira issue or workgraph item; only an item's start asks memory. Until its session ends, even revoked, only its lead may push unit branches, open one PR and merge it.

One native dialog confirms each Work launch by the operator, plus opt-in and charter if missing, in one save a refusal before dispatch undoes. Page clicks prove nothing (MCR-795). Consent outlives restarts and sign-ins, until repository, remote, base, build, CI or charter changes (owner, MCR-797). Launches and `check` reread the remote. Only the vault's receipt proves a revoke: a same-user vault writer could undo one. Unit calls take member and run from their launch record. A run gets only the auto-mode root, servers and trust its start showed.

A Work run's manifest records what its question showed, an item's text as a digest. The service rebuilds it at start: callers name a digest, a difference starts nothing. Members read it (`unit`, `manifest`). It gives no rights and attests nothing. PR checks: what workflows at the base commit name, none, or unread.

## Review and recovery

An open P1 or P2 bars approval; Work needs an issue per open P3. Findings are never typed into prompts.

Members attest Git and CI. Work's `check` compares approved and recorded PR heads. It stops no command; branch protection matters.

Revoking damaged history blocks it. Restore only a receipt-matching backup; Work then asks again. Only the checkout a run started in lists it, but an issue's run holds it in every checkout with that remote. Histories by Work project (before MCR-797) only hold issues: an item by name anywhere, a Jira key in the same folder while Live lists the lead. Replacement leads inherit engineers of their charter; others and unjudged validators end. A full history (8 MB) needs another folder.

## Launch from Live

Live's + starts the saved revision's Local lead wherever a session may start. At a checkout's top on a branch, members get worktrees. Elsewhere all share the folder: one engineer at a time, no commits, a read-only validator; overlapping units are not held (MCR-682).

The [Work pane](work.md)'s form starts Work at a granted checkout's top. Lead and engineers start at one [app-fetched](backend.md) commit of `origin`'s base. An issue's next run needs the last ended with no merge recorded.
