# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, `harness/unit_runtime.rs`).

## Modes and consent

- Local (default) binds history to the folder's path and needs no Work sign-in, remote, opt-in or approval. The lead asks for the task and records it once; the harness types none. Members use local instructions and focused-work, no delivery rights.
- Work binds history to a project and sign-in. Reconnecting clears consent. Until its session ends, even if revoked, only its lead may push unit branches, open one PR and merge it.

Native dialogs confirm Work's opt-in, charter, start and each recovery launch. Unit calls take member and run from their launch record and recheck identity, charter and opt-in. A run gets only the auto-mode root, servers and trust its start showed. Edits void Work's approval.

## Review and recovery

The lead starts engineers and requests a fresh validator for work reported tested. One without a verdict holds back the next; one open after its verdict, the lead's close. Four verdicts, or four lost validators, stop review. An open P1 or P2 bars approval. Work needs an issue for each open P3. Findings are data, never typed into prompts.

Members attest Git and CI. Work's `check` compares the approved head with the last recorded PR head. It stops no command: branch protection matters. Work ends at the recorded merge.

Revoking damaged history blocks the project. Restore only a receipt-matching backup; Work then asks again. Older builds refuse newer histories. Only the checkout a run started in lists it; PR numbers compare project-wide. Replacement leads inherit engineers of their charter; others and unjudged validators end; unfinished checkouts stay. Missing launches are verified or closed. A full history (8 MB) needs another folder or project. Final done closes idle members, lead last, even after opt-out.

## Launch from Live

A click on Live's + starts the saved revision's Local lead wherever a session may start. At a checkout's top on a branch the app reads, members get worktrees. Elsewhere all share the folder: one engineer at a time, no commits, a read-only validator; overlapping units and edits under review are not held (MCR-682). Git absent or silent starts nothing. No start is sent twice.

A Work unit starts from an opened [Work pane](work.md) item, at a granted checkout's top. Lead and engineers start at one [app-fetched](backend.md) commit of `origin`'s base. An item's next run needs the last ended with no recorded merge.
