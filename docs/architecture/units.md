# Feature Delivery runs (`harness/unit_runtime.rs`, Experimental)

The run of an approved Claude Feature Delivery charter (flag `work-units`, MCR-501, MCR-482, MCR-666). The service owns it ([harness service](harness-service.md)); the merge rules are `units/delivery.rs`.

## Consent, history and cleanup

Native consent covers opt-in, charter and launches. Reconnect clears consent, edits void approval. Revoke on damage blocks the project. Restore only a receipt-matching backup with fresh consent required. Replacement leads inherit live engineers. Missing launches need verification or closure. Conversation hashes bar resume. Final done closes idle members, lead last, even after opt-out.

## Delivery (MCR-666, owner 18 Dec 2026)

After the operator starts a run, its members go on with the `unit` tool. The lead starts engineers and asks for a review of a head an engineer recorded as built and tested. The harness starts one fresh validator per head, and that validator records one verdict. Only the lead keeps its role's delivery (MCR-136): it pushes the unit branches, opens the one pull request and merges. Engineers and validators are denied push and merge.

- Who calls, and for which run, comes from the session's own launch record, never from an argument. Every call checks the sign-in, the opt-in and the approved charter again, so a revoke or an edited role stops the tool for all members. A member already running keeps its launch rights, the lead's push and merge too, until it ends.
- The records are the members' word. The harness asks neither git nor GitHub: a head, a pull request and green CI on the merge result are attested, not verified. `check` allows only the head the pull request was last recorded at, and stops no command. Branch protection and the operator's prompts are the wall.
- A round is a recorded verdict, four at most. A validator lost before its verdict spends no round; four lost end the reviews too. An approval is refused while a P1 or P2 is open; an open P3 needs a filed issue before `check` allows the merge.
- A finding's title and place are one plain line each, kept as data of the tool's answer and the Units pane. Never typed into a task (`plain_prompt`): a message to the lead holds fixed words and ids only.
- Members run without auto mode, and the lead's role may start it in plan mode: the operator still answers their prompts.
- No evaluator is started and no deployment is tested: a run ends at the recorded merge.
- A build before MCR-666 refuses a history that holds such records.
