# Session tracker

[D20](../AGENT_HARNESS_DESIGN.md), MCR-721. See `tracker/` and `harness_tracks.rs`.

## What it does

- A top session and its descendants share a track (`trk-…`), shown as Timeline, distinct from cockpit tracks.
- It records membership, state and source, reports, waits, needs, messages, tasks, [flags](watchdog.md), unit runs, owner input activity and memory work ids. It decides nothing.
- Only the harness service opens `tracker/journal.sqlite` in the config directory. Timeline (flag `track`) reads through it. Only the top session and Supervisor tools may use `track_read`.
- State counts measures from a known date. Unknown run measures are null with a reason.

## Rules

**The aggregate**
- `track.rs` reads no clock, file, store or screen. Commands supply time. Writes carry service ids. Repeats get the first answer. Reuse for another command fails.

**Facts and their numbers**
- Before each write `Store::facts` compares live members and increments the root's counter under lock. A skipped number yields a `gap`.
- **With the store locked only call nonblocking `push`**. One thread writes facts in order. Never delay `terminal_input` for the journal.
- Number joins and changes before ends so replacing the last member keeps the track open.

**A failed append**
- It is tried again under the same id, then counted (`failed` in `stats`). Waiting facts above 10,000 are dropped and counted.
- A journal the engine cannot open or refuses (a later schema) is left alone; the service runs without it.

**Items: reports, waits, needs, messages, tasks** (`harness_items.rs`)
- The store decides: each update compares its items with a mirror of the track's (`Items::changes`) and sends what differs. A lost fact is a difference again once the track was read back.
- At a start the two repair each other: which is later is not known, so what is open in the journal comes back and what is closed in either stays closed.
- What parts of no session ask (the Supervisor) is in the service's own track.
- A track's item list holds a message or a task only while open. Neither keeps an ended track open.
- A message comes back from the journal as it was told and read. **A task comes back failed (`NOT_KNOWN`), never queued:** the journal cannot show that its text was not typed.
- A plan's text, text that looks like a token, names and the harness's own messages are taken out before a fact exists.

**Short-term work history** (`work.rs`)
- Check the live tree before and after reading. Hosted `work_status` callers see only themselves and current descendants, including unit members under their lead. A ref query also shows former members to the track root and Supervisor tools. Leaving a track does not imply completion.
- Assigned and self-linked refs omit sign-ins. Starts record claims that may requeue before delivery. Replay keeps open tasks and up to 32 outcomes and 32 ref changes per member here, without task text, results or assigner ids. Moves, older snapshots and lost or unread data can leave gaps.

**Unit runs** (`unit_runtime/told.rs`)
- The unit's history decides. After each step the track is shown the run's whole record and takes what it lacks, so a repeat adds nothing. No step waits or fails with it.
- After a start or a failed step the units' timer reads a live lead's run again. Refused checks are in no history: a lost one stays lost.
- A Local run's task and a shared folder's head stay out.

**The start**
- Each track gets what the store holds (`Sweep`), and each difference is an event marked `swept`. The service waits 2 s for this, then serves. The count goes on from the larger of the two.
- When the state file's sessions could not be read (MCR-99) the track records `unread` and ends no absent member.

**Members**
- A member has a stable key; its session ids are aliases. A restart and a resume keep both (`Store::mark_for`); a resume opens an ended track again. A fork, and a second session on a running conversation, are new members.
- A session is a member of its unit run's lead's track, else of the one its supervisor chain ends at. When its lead is removed it goes on in its own track, and both journals name the move.

**The end of a track**
- Deleted 90 days after its last fact (`delete_old_tracks`). `Store::ended_tracks` dates it, the start dates the rest from now. A date never goes back. An open item keeps it while a record names it.
- First no record names it, so nothing more is told; then the journal deletes it. A later resume gets a new track.

**The journal never holds** an unsent line, plan text, terminal output, memory content, a token, a session's name, folder or status text.

## The engine

- `teob` and `teob-local` come from the mirror `teob-cc/teob-rs`, pinned by commit.
- The journal's address is `sqlite:` and the percent-encoded path: `sqlite://` takes a Windows drive for a host (CORE-1038).
- The engine keeps the last 256 answers per track. Only the feeder repeats an id, right after it failed.

## Known limits

- Input that never arrives (a lost hook) is not in it.
- On macOS a power cut can undo an append.
- A session that ran through an earlier build gets a new track; the old stays.
- Going back to 202612.26.1, a track with newer events is refused (a gap later); a long one can lose run numbers.
- A track is swept only while a session names it, or one ended in the last seven days.
- Never deleted: the service's own track, and one no record or date names. Freed pages keep text until reused.
- A wrong clock deletes early or late.
