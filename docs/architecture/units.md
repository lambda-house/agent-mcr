# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, `harness/unit_runtime.rs`).

## Modes and consent

- Local (default) binds history to the folder's path and needs no Work sign-in, remote, opt-in or approval. The lead asks for the task and records it once; the harness types none. Members use local instructions and focused-work, no delivery rights.
- Work binds history to a project and sign-in. Reconnecting clears consent. Only its lead keeps delivery rights: push unit branches, one pull request and its merge, until its session ends, even if revoked.

Native dialogs confirm Work's opt-in, charter and start and each recovery launch. Every unit call takes member and run from its launch record and rechecks identity, charter and opt-in. Members run without auto mode. Edits void Work's approval.

## Review and recovery

The lead starts engineers and requests a fresh validator for work reported tested. Only one without a verdict holds back the next; one open after its verdict, the lead's close. Four verdicts, or four lost validators, stop review. An open P1 or P2 bars approval. Work needs an issue for each open P3. Findings are data, never typed into prompts.

Members attest Git and CI. Work's `check` compares the approved head with the last recorded PR head. It stops no command: branch protection matters. Work ends at the recorded merge.

Revoking damaged history blocks the project. Restore only a receipt-matching backup; Work then asks again. Builds before MCR-666 refuse histories with delivery records; before MCR-678, all newer. A run belongs to the checkout it started in: another does not list it, but pull request numbers compare project-wide. Replacement leads inherit live engineers. Missing launches are verified or closed. Nothing prunes a history (8 MB, some 5,000 charters): then use another folder or project. Final done closes idle members, lead last, even after opt-out.

## Launch from Live

A click on Live's + starts the saved revision's Local lead wherever a session may start. At a checkout's top on a branch the app reads, members get worktrees. Elsewhere all share the folder: one engineer at a time, no commits, a manual-mode validator; overlapping units and edits under review are not held (MCR-682). Git missing or silent starts nothing. No start is sent twice.

A Work unit starts from an opened [Work pane](work.md) item, at a granted checkout's top with an `origin`. An item gets another run only after one that ended with no recorded merge.
