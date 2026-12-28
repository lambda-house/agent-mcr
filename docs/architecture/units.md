# Feature Delivery runs

The [service](harness-service.md) owns the Claude pilot (flag `work-units`).

## Modes and consent

- Local (default): no remote, opt-in, approval or delivery rights.
- Work starts from a Jira issue, which the lead reads with its own tools, or a workgraph item: its check and start alone ask memory, under one sign-in. After a later switch a member may read another item. Until its lead ends, even revoked, only it may push unit branches, open one PR and merge it.

Native dialogs confirm Work's opt-in, charter, start and recovery launches. Consent holds over restarts and sign-ins until revoked or replaced, for that repository, remote, base, build, CI and charter (owner, MCR-797). Launches and `check` reread the remote. Only the vault's receipt proves a revoke: a same-user vault writer can undo one. Unit calls take member and run from the launch record. A run gets only the auto-mode root, servers and trust its start showed.

A Work start's question shows its manifest's digest, no role, mode or limit; another digest refuses the start. It gives no rights and attests nothing. Later item edits go unnoticed.

## Review and recovery

The lead starts engineers, and a fresh validator for tested work. One without a verdict blocks the next; four verdicts or four lost stop review. An open P1 or P2 bars approval; Work needs an issue per open P3. Findings are data, never typed into prompts.

Members attest Git and CI. Work's `check` compares approved and recorded PR head and stops no command: protect the branch.

Revoking damaged history blocks it. Restore only a receipt-matching backup; Work then asks again. History is bound to the folder's path, but a run holds its issue and PR number in every checkout of that remote host and path (an SSH alias is another). Histories before MCR-797 hold an item by name anywhere; in the same folder a PR number, and a Jira key while Live lists the lead. A new lead keeps its charter's engineers; those and unjudged validators of earlier ones end. A full history (8 MB) needs another folder.

## Launch from Live

Live's + starts the saved Local lead where a session may start. At a checkout's top on a branch, members get worktrees. Elsewhere all share the folder: one engineer at once, no commits, read-only validator; overlaps aren't held.

The [Work pane](work.md) starts Work at a granted checkout's top, lead and engineers at one [app-fetched](backend.md) commit of `origin`'s base. An issue's next run, or an ended run's new lead, needs all others ended unmerged, in clock order.
