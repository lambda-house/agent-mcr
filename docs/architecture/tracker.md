# Session tracker

The session tracker (D20, MCR-721). Code: `tracker/` (`host.rs` the engine), `harness_tracks.rs`. Decision: [AGENT_HARNESS_DESIGN.md](../AGENT_HARNESS_DESIGN.md).

## What it does

- Each session with none above it has a *track*: an event-sourced entity whose journal records the lifecycle of that session and all below it, its members.
- It records joins, ends, restarts, states with their source, who is above whom, reports, waits, needs, messages, tasks, [flags](watchdog.md), unit runs, that the owner typed (not each line) and which work item a member wrote in memory. Nothing decides by a track.
- *Track* in code, ids `trk-…`; on screen *Timeline*. *Cockpit tracks* are something else.
- The journal is `tracker/journal.sqlite` in the config directory. Only the harness service opens it.
- It is read by the Timeline pane (flag `track`) and `track_read`, for the session at its top and who has the supervisor tools.
- The numbers (`tally.rs`, `runs.rs`) are counted in the state. A track of an earlier build says from when; a run's unknown measure is null with a reason, never 0.

## Rules

**The aggregate**
- `track.rs` reads no clock, file, store or screen: time comes in the command.
- Every writing command has an id the service made (`Id` in `host.rs`). A repeat gets the first answer; the id with another command is refused.

**Facts and their numbers**
- `Store::facts`, the last step of `update` before the write, compares the live members with those of the update before.
- Each track counts its own facts, in its root's record (`Tracked.track`, `Ended.track`), raised under the store's lock in the write that makes the change. A skipped number becomes a `gap` event: loss is recorded, not hidden.
- Facts are queued under the lock, so the journal has the store's order, and one thread writes them. **With the store locked only `push` is called**, which waits for nothing; nor is the journal waited for from `terminal_input`.
- Joins and changes are numbered before ends, or a track whose last member is replaced would end and open again.

**A failed append**
- It is tried again under the same id, then counted (`failed` in `stats`). Waiting facts above 10,000 are dropped and counted.
- A journal the engine cannot open or refuses (a later schema) is left alone; the service runs without it.

**Items: reports, waits, needs, messages, tasks** (`harness_items.rs`)
- The store decides: each update compares its items with a mirror of the track's (`Items::changes`) and sends what differs. A lost fact is a difference again once the track was read back.
- At a start the two repair each other: which is later is not known, so what is open in the journal comes back and what is closed in either stays closed.
- What parts of no session ask (the Supervisor) is in the service's own track.
- A track's state holds a message or a task only while open. Neither keeps an ended track open.
- A message comes back from the journal as it was told and read. **A task comes back failed (`NOT_KNOWN`), never queued:** the journal cannot show that its text was not typed.
- A plan's text, text that looks like a token, names and the harness's own messages are taken out before a fact exists.

**Unit runs** (`unit_runtime/told.rs`)
- The unit's history decides. After each step the track is shown the run's whole record and takes what it lacks, so a repeat adds nothing. No step waits or fails with it.
- After a start or a failed step the units' timer reads a live lead's run again. Refused checks are in no history: a lost one stays lost.
- A Local run's task and a shared folder's head stay out.

**The start**
- Each track gets what the store holds (`Sweep`), and each difference is an event marked `swept`. The service waits 2 s for this, then serves. The count goes on from the larger of the two.
- When sessions of the state file could not be read (MCR-99) the track records `unread` and ends no absent member.

**Members**
- A member has a stable key; its session ids are aliases. A restart and a resume keep both (`Store::mark_for`); a resume opens an ended track again. A fork, and a second session on a running conversation, are new members.
- A session is a member of its unit run's lead's track, else of the one its supervisor chain ends at. When its lead is removed it goes on in its own track, and both journals name the move.

**The end of a track**
- Deleted 90 days after its last fact (`delete_old_tracks`). `Store::ended_tracks` dates it, the start dates the rest from now. A date never goes back. An open item keeps it while a record names it.
- First no record names it, so nothing more is told; then the journal deletes it. A later resume gets a new track.

**The journal never holds** an unsent line, plan text, terminal output, memory content, a token, a session's name, folder or status text.

## The engine

- `teob` and `teob-local` come from the mirror `teob-cc/teob-rs`, pinned by commit.
- The journal's address is `sqlite:` with the path percent-encoded: `sqlite://` reads a Windows drive letter as a host (CORE-1038).
- The engine keeps the last 256 answers per track. Only the feeder repeats an id, right after it failed.

## Known limits

- An input that never arrives (a lost hook) is not in the journal.
- On macOS an append may not outlive a power cut.
- A session that ran through an earlier build gets a new track; the old stays.
- A track is swept only while a session names it, or one ended in the last seven days.
- Never deleted: the service's own track, and one no record or date names. Freed pages keep text until reused.
- A wrong clock deletes early or late.
