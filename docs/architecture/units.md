# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, `harness/unit_runtime.rs`).

## Modes and consent

- Local (default) binds history to the folder's path and needs no Work sign-in, remote, opt-in or approval. The lead asks for the task and records it once; the harness types none. Members use local instructions and focused-work, no delivery rights.
- Work binds history to a project and sign-in. Reconnecting clears consent. Only its lead keeps delivery rights: push unit branches, one pull request and its merge, until its session ends, even after revocation.

Native consent covers Work's opt-in, charter and start and each recovery launch. Every unit call takes member and run from its launch record and rechecks identity, charter and Work's opt-in. Members run without auto mode. Edits void Work's approval.

## Review and recovery

The lead starts engineers and requests a fresh validator for work reported tested. Only one without a verdict holds back the next; one open after its verdict, the lead's close. Four verdicts, or four lost validators, stop review. An open P1 or P2 bars approval. Work needs an issue filed for each open P3 before merge. Findings are data, never typed into prompts.

Members attest Git and CI results. Work's `check` compares the approved head with the last recorded PR head. It stops no command; branch protection matters. Work ends at the recorded merge.

Revoking damaged history blocks the project. Restore only a receipt-matching backup; Work then needs fresh consent. Builds before MCR-666 refuse histories with delivery records; before MCR-678, all newer. A run belongs to the checkout it started in: another does not list it, but pull request numbers compare project-wide. Replacement leads inherit live engineers of their charter; others are ended, unfinished checkouts kept. Missing launches are verified or closed. Nothing prunes a history: 8 MB hold 5,000 charters without delivery records. Final done closes idle members, lead last, even after opt-out.

## Launch from Live

A click on Live's + starts the saved revision's Local lead wherever a session may start. At a checkout's top on a branch the app reads, members get worktrees. Elsewhere all share the folder: one engineer at a time, no commits, a validator in manual mode with its denies; overlapping units and edits under review are not held (MCR-682). Git missing or silent starts nothing. Live sends no start twice and starts no Work unit. Work needs a granted checkout's top folder.
