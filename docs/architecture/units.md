# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, MCR-501, MCR-482). See `harness/unit_runtime.rs`, `units/delivery.rs`.

## Modes and consent

- Local (default, MCR-669) binds history to the folder's path. It needs no Work sign-in, remote, opt-in or approval (MCR-676). The lead explains the unit, asks for the task and records it once; the harness never types it. Members use local instructions and focused-work, without delivery rights.
- Work (MCR-666) binds history to a project and sign-in. Reconnecting clears consent. Only its lead keeps delivery rights (MCR-136) to push unit branches, open one pull request and merge it, until its session ends, even after revocation.

Native consent covers Work's opt-in, charter and start, and each recovery launch. Every unit call takes member and run from its launch record and rechecks identity, charter and Work's opt-in. Edits invalidate Work's approval. Members run without auto mode; the lead may plan first.

## Review and recovery

The lead starts engineers and requests a fresh validator for work reported built and tested. Four verdicts, or four validators lost before one, stop review. Open P1 or P2 findings prevent approval. Work requires a filed issue for each open P3 before merge. Findings are data, never typed into prompts. No evaluator or deployment runs.

Members attest to Git and CI results. Work's `check` compares the approved head with the last recorded PR head. It cannot stop shell commands. Branch protection still matters. Work ends at the recorded merge.

Revocation on damaged history blocks the project. Restore only a receipt-matching backup; Work then needs fresh consent. Builds before MCR-666 refuse histories with delivery records. Replacement leads inherit live engineers. Missing launches are verified or closed. Conversation hashes bar resume. Final done closes idle members, lead last, even after opt-out.

## Launch from Live

A click on Live's + starts the saved revision's Local lead (MCR-676) wherever a session may start: no form, nothing asked. At a checkout's top on a branch the app reads, members get worktrees from it. Elsewhere all share the folder: one engineer at a time, no commits; a validator told to change nothing reviews it as it is. Unanswered Git starts nothing. Live names the folder in a failure, sends no start twice, opens only the lead the answer names and starts no Work unit. `unit_context` gives a run's binding. Row marks are hints. Work needs a granted checkout's top folder.
