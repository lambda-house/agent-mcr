# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, `harness/unit_runtime.rs`).

## Modes and consent

History is bound to the folder's path.

- Local (default) needs no remote, opt-in or approval. No delivery rights.
- Work starts from a Jira issue or a workgraph item; only an item's start asks memory, under the sign-in that showed it. After a switch past the spawn a member may read another item. The lead reads a Jira issue with its own tools. Until its session ends, even revoked, only it may push unit branches, open one PR and merge it.

Native dialogs confirm Work's opt-in, charter, start and each recovery launch. Consent lasts until revoked, over restarts and sign-ins, for that repository, remote, base, build, CI and charter only (owner, MCR-797). Launches and `check` read the remote anew. Only the vault's receipt proves a revoke: a same-user vault writer could undo one. Unit calls take member and run from their launch record. A run gets only the auto-mode root, servers and trust its start showed.

## Review and recovery

The lead starts engineers and requests a fresh validator for tested work. One without a verdict holds back the next. Four verdicts, or four lost validators, stop review. An open P1 or P2 bars approval; Work needs an issue per open P3.

Members attest Git and CI. Work's `check` compares the approved head with the recorded PR head. It stops no command: branch protection matters.

Revoking damaged history blocks it. Restore only a receipt-matching backup; Work then asks again. Only a run's own checkout lists it, but it holds its issue and PR number in every checkout with that remote. Histories by Work project (before MCR-797) hold an item by name anywhere; in the same folder a PR number, and a Jira key while Live lists the lead. Replacement leads inherit engineers of their charter; others and unjudged validators end. A full history (8 MB) needs another folder.

## Launch from Live

A click on Live's + starts the saved revision's Local lead wherever a session may start. At a checkout's top on a branch, members get worktrees. Elsewhere all share the folder: one engineer at a time, no commits, a read-only validator; overlapping units are not held (MCR-682).

The form starts Work from a [Work pane](work.md) item, at a granted checkout's top. Lead and engineers start at one [app-fetched](backend.md) commit of `origin`'s base. An issue's next run, or an ended run's new lead, needs all others ended unmerged; the clock says which was last.
