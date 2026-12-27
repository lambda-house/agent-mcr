# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, `harness/unit_runtime.rs`).

## Modes and consent

History is bound to the folder's path.

- Local (default) needs no remote, opt-in or approval. No delivery rights.
- Work starts from a Jira issue or a workgraph item; only an item's check and start ask memory, under one sign-in. After a switch past the spawn a member may read another item. The lead reads a Jira issue with its own tools. Until it ends, even revoked, only it may push unit branches, open one PR and merge it.

Native dialogs confirm Work's opt-in, charter, start and recovery launches. Consent lasts until revoked or replaced, over restarts and sign-ins, for that repository, remote, base, build, CI and charter only (owner, MCR-797). Launches and `check` reread the remote. Only the vault's receipt proves a revoke: a same-user vault writer can undo one. Unit calls take member and run from their launch record. A run gets only the auto-mode root, servers and trust its start showed.

## Review and recovery

The lead starts engineers and a fresh validator for tested work. One without a verdict blocks the next. Four verdicts or four lost validators stop review. An open P1 or P2 bars approval; Work needs an issue per open P3. Findings are data, never typed into prompts.

Members attest Git and CI. Work's `check` compares the approved and the recorded PR head. It stops nothing: protect the branch.

Revoking damaged history blocks it. Restore only a receipt-matching backup; Work then asks again. A run is listed in its checkout but holds its issue and PR number in all with that remote's host and path (an SSH alias is another). Histories before MCR-797 hold an item by name anywhere; in their folder a PR number, and a Jira key while Live lists the lead. A new lead keeps its charter's engineers; those and unjudged validators of earlier ones end; a draft or mark holds them. A full history (8 MB) needs a new folder.

## Launch from Live

Live's + starts the saved revision's Local lead where a session may start. At a checkout's top on a branch, members get worktrees. Elsewhere all share the folder: one engineer at a time, no commits, a read-only validator; overlaps are not held (MCR-682).

The form starts Work from a [Work pane](work.md) item at a granted checkout's top. Lead and engineers start at one [app-fetched](backend.md) commit of `origin`'s base. An issue's next run or an ended run's new lead needs all others ended unmerged; the clock orders them.
