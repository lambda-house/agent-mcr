# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, MCR-501, MCR-482). See `harness/unit_runtime.rs` and `units/delivery.rs`.

## Modes and consent

- Local (default, MCR-669) binds history to the repository path. It needs no Work sign-in, remote, opt-in or approval (MCR-676) and starts where a session may. The lead says how the unit works, asks for the task and records it once with the unit tool; the harness never types it. Members use local instructions and focused-work. None gets delivery rights. The tested branch and verdict are the operator's.
- Work (MCR-666) binds history to a project and sign-in. Reconnecting clears consent. Only its lead keeps delivery rights (MCR-136) to push unit branches, open one pull request and merge it, until its session ends, even after revocation.

Native consent covers Work's opt-in, charter and start, and each recovery launch. Every unit call identifies member and run from its launch record and rechecks identity and charter, and Work's opt-in. Edits invalidate Work's approval. Members run without auto mode. The lead may start in plan mode.

## Review and recovery

The lead starts engineers and requests a fresh validator for a commit reported built and tested. A verdict spends one of four rounds. Four validators lost before verdict stop review too. Open P1 or P2 findings prevent approval. Work requires a filed issue for each open P3 before merge. Findings are data, never typed into prompts. No evaluator or deployment runs.

Members attest to Git and CI results. Work's `check` compares the approved head with the last recorded PR head. It cannot stop shell commands. Branch protection still matters. Work ends at the recorded merge.

Revocation on damaged history blocks the project. Restore only a receipt-matching backup; Work then needs fresh consent. Builds before MCR-666 refuse histories containing delivery records. Replacement leads inherit live engineers. Missing launches need verification or closure. Conversation hashes bar resume. Final done closes idle members, lead last, even after opt-out.

## Launch from Live

A click on Live's + starts the saved revision's Local lead (MCR-676): no form, nothing asked, from the folder's branch as the app reads it, or not at all. Live names the folder in a failure, sends no start twice, opens only the lead the answer names and starts no Work unit for now. `unit_context` gives a run's binding. Row marks are hints. A repository is a checkout's top folder, for Work a granted one.
