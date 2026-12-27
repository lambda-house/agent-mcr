# Delivery of messages and tasks

How a message's notice and a task's text get from the state file into a terminal, once (D20, MCR-725). Code: `pump`, `nudge`, `deliver_awaiting`, `resume_attempts` and `judge_attempts` in `harness.rs`.

Related: [typing-holds.md](typing-holds.md) (when nothing is typed), [tools.md](tools.md) (what a sender and a reader see), [harness-service.md](harness-service.md) (the state file).

**Rules**
- **Written down, then typed.** The claim (the task is `working`, the messages are `notified`) and the attempt (`Tracked.attempt`: what and when, never the text) go into the state file before the first byte goes out. When that write fails nothing is typed, the claim is taken back, and the operator is told once. A run that writes no state file (MCR-99) types no task and no notice.
- **Never typed twice.** Only an attempt of which it is known that nothing went out is released: the task is queued and the notice owed again. The writer says which (`WriteError::Nothing`), never the text of an error.
- An attempt with any other error, or one that a service start finds in the file, has no known end. It holds the session like an unsent line (`Unsent.unsure`). A turn of its own within `UNSURE_MS` shows that the text was sent. Without one the task fails with `NOT_KNOWN` and the messages stay unread and announced; the hold stays until the operator has looked at the box.
- Rejected: to type it again after a wait. The first text may stand in the box, or be at work.
- A task ends with its own turn. One typed while another turn began waits for the next (`behind_turn`). Some agents take the text into the running turn and start none, so after `UNSURE_MS` without a start it ends with that turn's answer; no notice is typed in that time.
- An unread message to a session that runs is never dropped, also above `MAX_MESSAGES`: a session's sends are limited (40 in ten minutes), the harness's own notices and Slack messages are not. One just read stays for `JUST_READ_MS`, as it may be given back.
- What `read_inbox` marked read is unread again when its answer could not be written or the call was cancelled (MCR-479).
- The line a hook adds after a tool call (D6, MCR-779) has its own mark, `Message::told`, and never sets `notified`: it may be lost on its way, so what stays unread still gets its typed notice.
- Text that looks like a token is refused to the sender of a message, task or status. Where there is no sender to refuse (Slack, the result of a task) a fixed line takes its place.

**Known limits**
- The state file is not synced to the disk. A power cut can lose the claim, but it ends the terminals too.
- An operator's own turn within `UNSURE_MS` is taken for the text's.
- After such an end the messages are announced again only with the next message.
