# Feature Delivery runs (Experimental)

The [service](harness-service.md) owns the Claude pilot (flag `work-units`, MCR-501, MCR-482). See `harness/unit_runtime.rs` and `units/delivery.rs`.

## Modes and consent

- Local (default, MCR-669) binds history to the repository path under a reserved project key. No Work sign-in or remote is needed. The task is data in the unit tool's status, never typed into a terminal. Members use local instructions and focused-work where assigned. No member gets delivery rights. Leave the tested branch and verdict for the operator.
- Work (MCR-666) binds history to a project and sign-in. Reconnecting clears consent. Only its lead keeps delivery rights (MCR-136) to push unit branches, open one pull request and merge it. The lead retains those rights until its session ends, even after revocation.

Native consent covers opt-in, charter and launches. Every unit call identifies the member and run from its launch record and rechecks identity, opt-in and charter. Edits invalidate approval. Members run without auto mode. The lead may start in plan mode. The operator answers prompts.

## Review and recovery

The lead starts engineers and requests a fresh validator for a commit reported built and tested. A verdict spends one of four rounds. Four validators lost before verdict also stop review. Open P1 or P2 findings prevent approval. Work requires a filed issue for each open P3 before merge. Findings are data, never typed into prompts. No evaluator or deployment runs.

Members attest to Git and CI results. Work's `check` compares the approved head with the last recorded PR head. It cannot stop shell commands. Branch protection still matters. Work ends at the recorded merge.

Revocation on damaged history blocks the project. Restore only a receipt-matching backup and require fresh consent. Builds before MCR-666 refuse histories containing delivery records. Replacement leads inherit live engineers. Missing launches need verification or closure. Conversation hashes bar resume. Final done closes idle members, lead last, even after opt-out.

## Launch from Live

Live's + starts the saved revision (MCR-670). The Units tab only edits it. One click and one native consent per step: approval starts nothing. Only `start` sends the task, kept out of preferences and plugin events. Live opens only the lead that answer names. `unit_context` gives a run's binding. Row marks are hints. A repository is a granted checkout's top folder.
