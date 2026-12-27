# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, `harness/unit_runtime.rs`).

## Modes and consent

History is bound to the folder's path.

- Local (default) needs no remote, opt-in or approval. The lead asks for the task once. No delivery rights.
- Work starts from a Jira issue or a workgraph item; only an item's start asks memory. Its lead reads a Jira issue with its own tools. Until its session ends, even revoked, only its lead may push unit branches, open one PR and merge it.

Native dialogs confirm Work's opt-in, charter, start and each recovery launch. Consent lasts until revoked, over restarts and sign-ins, for that repository, remote, base, build, CI and charter only (owner, MCR-797). Launches and `check` read the remote anew. Only the vault's receipt proves a revoke: a same-user vault writer could undo one. Unit calls take member and run from their launch record. A run gets only the auto-mode root, servers and trust its start showed.

## Review and recovery

The lead starts engineers and requests a fresh validator for tested work. One without a verdict holds back the next. Four verdicts, or four lost validators, stop review. An open P1 or P2 bars approval; Work needs an issue per open P3. Findings are never typed into prompts.

Members attest Git and CI. Work's `check` compares the approved head with the recorded PR head. It stops no command: branch protection matters.

Revoking damaged history blocks it. Restore only a receipt-matching backup; Work then asks again. Only the checkout a run started in lists it, but an issue's run holds it in every checkout with that remote. Histories by Work project (before MCR-797) only hold issues: an item by name anywhere, a Jira key in the same folder while Live lists the lead. Replacement leads inherit engineers of their charter; others and unjudged validators end. A full history (8 MB) needs another folder. Final done closes idle members, lead last.

## Launch from Live

A click on Live's + starts the saved revision's Local lead wherever a session may start. At a checkout's top on a branch, members get worktrees. Elsewhere all share the folder: one engineer at a time, no commits, a read-only validator; overlapping units are not held (MCR-682). Without Git nothing starts.

The form starts Work from a [Work pane](work.md) item, at a granted checkout's top. Lead and engineers start at one [app-fetched](backend.md) commit of `origin`'s base. An issue's next run needs the last ended with no merge recorded.
