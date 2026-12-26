# Session tracker

The session tracker (D20, MCR-721). Code: `tracker/` (`track.rs` the aggregate, `host.rs` the engine) and `harness_tracks.rs` (`harness::tracks`, a child module so that it reads the store's own fields). The decision and the slices to come are in [AGENT_HARNESS_DESIGN.md](../AGENT_HARNESS_DESIGN.md), "Session tracker".

## What it does

- Each session with none above it has a *track*: an event-sourced entity whose journal records the lifecycle of that session and of all below it. Executors and unit members are members of their root's track.
- This slice (MCR-723) only records: joins, ends, restarts, states with their source, who is above whom. Needs, reports, messages, tasks and waits still live in the store and move in MCR-724 and MCR-725. Nothing decides by a track yet, and nothing shows one.
- **Names.** *Track* in code, ids `trk-…`. The cockpit's tracks are something else and are called *cockpit tracks*. On screen it will be *Timeline*, not Journal, which is a page of History already.
- The journal is `tracker/journal.sqlite` in the config directory. The harness service alone opens it, never the runner or the app: the engine allows one process a file.
- The app reads it with the op `track_history` (a track or a session, pages of at most 200). `stats` has the counters, numbers only.

Related: [sequence-numbers.md](sequence-numbers.md) (a state's evidence), [harness-service.md](harness-service.md) (the state file), [units.md](units.md) (unit runs).

## Rules

**The aggregate**
- `track.rs` reads no clock, file, store or screen: time comes in the command. The same commands give the same events, on any day.
- Every command that writes has an id the service made (`Id` in `host.rs`; the type leaves no way without one). A repeat gets the first answer; the same id with another command is refused.

**Facts and their numbers**
- `Store::facts` is the last step of `update` before the write: it compares the live members with those of the update before, so no writer has to remember to report a change. It runs after `Store::number`, whose numbers are a fact's evidence and nothing more.
- Each track counts its own facts. The count is in the record of the track's root (`Tracked.track`, and `Ended.track` when the session is gone) and is raised under the store's lock, in the write that makes the change. A number the track skips becomes a `gap` event: loss is recorded, not hidden.
- Facts are queued in memory under the lock, so the journal has the store's order, and one thread writes them. **With the store locked only `push` is called**, which waits for nothing; the journal is never waited for there, nor from `terminal_input`.
- Joins and changes are numbered before the ends of the same update, or a track would end and open again when its last member is replaced.

**A failed append**
- It is tried again under the same id, then counted (`failed` in `stats`) and never taken for a success. While the journal fails each fact is tried once, so that a full disk doesn't hold up the queue. More than 10,000 waiting facts are dropped and counted.
- A journal the engine cannot open or refuses (a later schema) is left as it is. The service runs without it and goes on counting, so the gap shows when it opens again.

**The start**
- Each track gets what the store holds (`Sweep`), and each difference is an event marked `swept`. The service waits 2 s for this, then serves: a slow journal must not look like a service that did not start. The count goes on from the larger of the store's and the journal's: the state file is not synced to the disk, and the journal is.
- When sessions of the state file could not be read (MCR-99) the track records `unread` and takes no absent member for ended.

**Members**
- A member has a stable key; its session ids are aliases. A restart and a resume from History keep the key and the track (`Store::mark_for`), and a resume opens an ended track again. A fork, and a second session on a conversation that already runs, are new members.
- A session is a member of the lead of its unit run, else of the session its supervisor chain ends at. When its lead is removed it goes on in a track of its own, and both journals name the move.
- `Mark` is in the state file only. `sessions` takes it out of a session's row.

**What the journal never holds:** an unsent line, plan text, terminal output, a token, a session's name, folder or status text. This slice has no free text at all.

## The engine

- `teob` and `teob-local` come from the public mirror `teob-cc/teob-rs`, pinned by commit. Raising the pin is a change of its own: an earlier build refuses a journal with a later schema, so there is no way back.
- The journal's address is `sqlite:` with the path percent-encoded. `sqlite://` reads a Windows drive letter as a host (CORE-1038).
- The engine keeps the last 256 answers per track, in each snapshot. Only the feeder repeats an id, right after it failed.

## Known limits

- An input that never arrives (a lost hook, a dialog only the screen shows) is not in the journal either. A track is as right as the state the service shows.
- On macOS an append outlives the service, not certainly a power cut.
- An earlier build drops the marks when it writes the state file. A session that ran through it starts a new track, and the old one stays open in the journal. The import of MCR-724 finds a track again by its session ids.
- A track is swept only while a record names it: a session, or one that ended in the last seven days.
- Ended tracks are kept: the engine cannot delete one entity's history yet (CORE-1026).
