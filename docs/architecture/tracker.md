# Session tracker

The session tracker (D20, MCR-721). Code: `tracker/` (`track.rs` the aggregate, `host.rs` the engine) and `harness_tracks.rs` (`harness::tracks`, a child module so that it reads the store's own fields). Decision and slices: [AGENT_HARNESS_DESIGN.md](../AGENT_HARNESS_DESIGN.md), "Session tracker".

## What it does

- Each session with none above it has a *track*: an event-sourced entity whose journal records the lifecycle of that session and of all below it. Executors and unit members are members of their root's track.
- It records joins, ends, restarts, states with their source, who is above whom, and reports, waits and needs. Messages and tasks follow in MCR-725. Nothing decides by a track yet, and nothing shows one.
- **Names.** *Track* in code, ids `trk-…`. *Cockpit tracks* are something else. On screen it will be *Timeline*: Journal is a page of History.
- The journal is `tracker/journal.sqlite` in the config directory. The harness service alone opens it: the engine allows one process a file.
- The app reads it with the op `track_history`. `stats` has the counters, numbers only.

Related: [sequence-numbers.md](sequence-numbers.md) (a state's evidence), [harness-service.md](harness-service.md) (the state file), [units.md](units.md) (unit runs).

## Rules

**The aggregate**
- `track.rs` reads no clock, file, store or screen: time comes in the command.
- Every command that writes has an id the service made (`Id` in `host.rs`). A repeat gets the first answer; the same id with another command is refused.

**Facts and their numbers**
- `Store::facts` is the last step of `update` before the write: it compares the live members with those of the update before, so no writer has to remember to report a change.
- Each track counts its own facts. The count is in the record of the track's root (`Tracked.track`, and `Ended.track` when the session is gone) and is raised under the store's lock, in the write that makes the change. A number the track skips becomes a `gap` event: loss is recorded, not hidden.
- Facts are queued in memory under the lock, so the journal has the store's order, and one thread writes them. **With the store locked only `push` is called**, which waits for nothing; the journal is never waited for there, nor from `terminal_input`.
- Joins and changes are numbered before the ends of the same update, or a track would end and open again when its last member is replaced.

**A failed append**
- It is tried again under the same id, then counted (`failed` in `stats`) and never taken for a success. While the journal fails each fact is tried once. More than 10,000 waiting facts are dropped and counted.
- A journal the engine cannot open or refuses (a later schema) is left as it is. The service runs without it and goes on counting.

**Reports, waits and needs** (`harness_items.rs`)
- The store decides and the track records: each update compares the store's items with a mirror of the track's, by the track's own `Items::changes`, and sends what differs. So no call can fail for the agent, and nothing is imported; a lost fact is a difference again once the track was read back.
- At a start the journal and the state file repair each other: which is later is not known, so what is open in the journal comes back and what is closed in either stays closed.
- What the Supervisor and other parts of no session ask is in the service's own track.
- A plan's text and any text that looks like a token are taken out before a fact exists.

**The start**
- Each track gets what the store holds (`Sweep`), and each difference is an event marked `swept`. The service waits 2 s for this, then serves. The count goes on from the larger of the store's and the journal's: the state file is not synced to the disk, and the journal is.
- When sessions of the state file could not be read (MCR-99) the track records `unread` and takes no absent member for ended.

**Members**
- A member has a stable key; its session ids are aliases. A restart and a resume from History keep both (`Store::mark_for`); a resume opens an ended track again. A fork, and a second session on a conversation that already runs, are new members.
- A session is a member of the lead of its unit run, else of the session its supervisor chain ends at. When its lead is removed it goes on in a track of its own, and both journals name the move.
- `Mark` is in the state file only. `sessions` takes it out of a session's row.

**What the journal never holds:** an unsent line, plan text, terminal output, a token, a session's name, folder or status text.

## The engine

- `teob` and `teob-local` come from the public mirror `teob-cc/teob-rs`, pinned by commit. Raising the pin has no way back: an earlier build refuses a journal with a later schema.
- The journal's address is `sqlite:` with the path percent-encoded. `sqlite://` reads a Windows drive letter as a host (CORE-1038).
- The engine keeps the last 256 answers per track, in each snapshot. Only the feeder repeats an id, right after it failed.

## Known limits

- An input that never arrives (a lost hook, a dialog only the screen shows) is not in the journal either.
- On macOS an append outlives the service, not certainly a power cut.
- An earlier build drops the marks when it writes the state file. A session that ran through it starts a new track, and the old one stays open in the journal. Its open reports, waits and needs are told to the new one.
- A track is swept only while a record names it: a session, or one that ended in the last seven days.
- Ended tracks are kept: the engine cannot delete one entity's history yet (CORE-1026).
