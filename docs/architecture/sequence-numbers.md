# Sequence numbers

State sequence numbers (MCR-293). Code: `harness_seq.rs` (`harness::seq`, a child module so that it reads the store's own fields) and its calls in `harness.rs`.

The code uses D1 to D6, N1 to N21, I1 to I12 and §2 to §4 as names: don't renumber them. A bare D number elsewhere in `harness.rs` is mostly a decision of `docs/AGENT_HARNESS_DESIGN.md`, not of this file.

## What it does

- Each tracked session gets durable numbers that mirror decisions the service already makes: it entered `idle`, `waiting` or `exited`. A waiter pins a number and learns of at least one qualifying entry into a state after it, even if the state was short.
- The waiting itself is not built: `Harness::seq_wait` holds the rules of §4, and only tests call it. MCR-294 gives it a tool. Today the numbers are only shown, as `seq`.
- A number is as reliable as the state the service shows, and no more. There is **no task-finish number** (owner, 6 Dec): `idle` with `turn_end` does not say that the work is done.

## §2 Entries, sources and the public view

**Rules**

- The numbers decide nothing. `apply_hook`, `apply_look`, `trim`, `pump`, `nudge` and `next` decide as they would without them; the pass (`Store::number`) runs after `trim` and before `write`, under the guard of `update`.
- An entry happens only in an update that changed the session's evidence: the fields of `Evidence`, redacted as `saved` writes them. Then the rest of the file changes too, and no entry needs a write of its own (D6).
- A new entry takes one number when the state changes, or when the same state starts or stops qualifying (an upgrade, a downgrade). A downgrade leaves the latch (`idle`, `waiting`) where it is: the earlier entry did happen.
- A writer that moves a state goes through `set_state_as` with its `Source`; one that sets a permission mark also sets `tags.mark`. A changed state without a tag becomes `carried`, which never qualifies: a forgotten tag can only under-report. Keeping the old source there was tried, and made a qualifying `idle` that nobody had decided.
- A subagent's dialog stays untagged on purpose: `plan` reads `child_asks`, and only a **newly** admitted ask is `child`. `keep_child_marks` setting `waiting` again for an ask that was already open decides nothing.
- Only `start` and `turn_end` qualify for `idle`, only `dialog` and `child` for `waiting` (`latch_of`). Guesses from the screen, the harness's own writes and restored states never do: the agent did not say them.
- A state that `trim` hid under a subagent's dialog is kept in `hidden` and shown with `via: reveal` when the dialog ends. Only six pairs can be hidden (`hidden_pair`): `created` writes a record without children, `carried`, `restored` and `screen` are no writer's decision, and `trim` never hides `exited`.
- A state string this build does not know is kept as it is, takes any source but `exit` and never qualifies.

**The view (`seq_view`)**

- `numbers` is storage only. It goes into the state file's image (`seq::image`) and into no other serialisation: no `harness` field, tool result, notice or log. What goes out is `seq`, built from the projection (the image last written), never from the live record.
- `sessions()` takes a row's state and its `seq` under one guard, so that they belong together.
- `available: false` comes with `why`: `last published` (a write failed, numbers wait for a write, or the shown state is not the published one), `unpublished`, `no numbers` or `untracked`. 0 means "none in this epoch" and can be compared; `null` cannot.
- A latch above n proves at least one entry since n. It gives neither their count nor their order.

## §3 Durability

- **D1 One owner.** `seq::own` takes `harness.lock` before the socket is looked at or the store is opened, and holds it for the life of the process. A contender retries for 2 s and then refuses to serve at all. There is no takeover. The socket checks stay, for builds without the lock.
- **D2 The mark** (`harness-numbers.json`: epoch and `reserved`) is written at open only, before the store mutex exists, and no number above `reserved` is given. So the state write stays the only file-system call under that mutex. Epochs rest on 64 fresh random bits, drawn only there.
- **D3 Open** continues an epoch only from a file of layout 4 to 6 read with no loss and a mark of the same epoch that covers it; `open` has the conditions. The new reservation (a block of 2^32) is installed before any number. Numbers start above the **old** `reserved`, never from the file's `seq`, which lags behind when numbers were given and not written (D5).
- Everything else is a new epoch: rows renumbered as `carried` (an ended one `exit`), latches 0. It is shown only once a state write carries it, so a file that was merely read never gives a number to pin.
- **D4 A run without numbers** follows when the mark can neither be read nor kept aside, or cannot be installed, when no randomness comes, or when the reservation is used up. All entries of one update get a number or none do. Decisions go on; each write carries the disabled form (`epoch: null`), so the next open starts a new epoch. A frozen run gives no numbers either, and writes nothing.
- **D5 Published means written.** The written image becomes the projection under the guard of `update`; then the guard drops, the waiters wake, and only then `Perf` counts. A waiter never sees a number that is not on disk. After a failed write the latches go on in memory.
- **D6 No extra writes.** `write` compares the image without `numbers` with the last *successful* one (MCR-335). If only the numbers differ, they stay pending and the store unpublished until something else changes, however long that takes. Forcing a write there was rejected.

**What a crash leaves**

| Cut | Next open |
|---|---|
| Before the mark is installed | Continues: no number was given |
| Mark installed, no state write yet | Continues above the new `reserved` |
| A write failed, or numbers were pending | Continues; those entries are lost (N15) |
| New epoch's mark installed, its first state write not done | The pair mismatches: a new epoch. The lost one was never shown |
| Run without numbers, its write done | New epoch |
| Run without numbers, its write failed or skipped | D3 on the old pair: it may continue, with the gap of N17 |

**Reading the file.** `seq::take` removes and checks the numbers before any session is read: a damaged number never costs its session. One contradiction (`Row::problem`, or a number claimed by two rows) puts the numbers on the loss list, which means a copy aside and a new epoch. No single row is repaired.

### Layout

`STORE_SCHEMA` reached 5 for Units conversation records and 6 for handovers. Layouts 4 to 6 retain sequence numbers. Sequence numbers required version 4, because an earlier build writes the file back without them and an old pin would then resume on numbers it never saw. Every other layout is a new epoch. A layout-3 file is copied aside before the first write; if that fails, the run is frozen. A file without the store's `numbers` is the disabled form, no loss. `harness-seq.json` and `harness-seq.lock` in a state folder come from a private build: never read or write them.

## §4 The consumer's rules (for MCR-294)

A **pin** is (id, `born`, epoch, n), as a result gave it. A **fresh call** has none, a **continuation** brings one, an **admitted wait** passed the checks and still waits.

**Rules**

- The order of the checks in `seq_fresh` and `seq_check` is part of the contract. In short: 1 malformed pin or another id; 2 the caller may not watch; 3 an admitted wait whose session was removed; 4 not available: keep waiting, never compare stale fields; 5 another epoch, before any number is compared; 6 another `born`; 7 n out of range; 8 entered since; 9 current; 10 exited; 11 one last check at the deadline.
- `bad_request`, `bad_pin`, `unauthorized` and `unknown_target` say nothing about the target: no state, epoch or number. Only `unavailable` carries a `seq` that is not current, and never a pin.
- A fresh call on an exited session is refused with `ended`, whatever it waits for.
- The removal of a session is no revocation. A wait admitted on it gets what that lifetime had **published** (`Observation`), so the result does not depend on whether it woke before the removal. The observation is never served to another call, nor replaced by a session made again under the same id. An exit that was not written yet is not reported.
- `seq_wait` calls `authorized` and `listed` under the store's guard. The caller MCR-294 adds must pass ones that take no other lock and make no blocking call (the runner, a file).
- No `update` runs under a held guard; `wait_for`'s checks only read.
- MCR-294 may refuse an agent that never gives a qualifying entry: ask `adapter(profile)`.

**What a waiter must never conclude**: that the agent can take input now, that a turn or a task ended, or which turn ran; anything from another epoch, id or lifetime; that a number is a time or a count; that an entry that does not qualify came from the agent; that a session reported `target_gone` did not exit.

## §5 Invariants

- I1 No decision differs from a service without numbers. `harness_baseline.rs` compares a trace with one written before them; its head names the intended differences.
- I2 One number per entry, strictly rising in an epoch, none given twice across opens. I3 A latch equals `entered` exactly when the session is in that state and the entry qualifies.
- I4 A return from a prompt seen on the screen never qualifies; one from a subagent's dialog only as its hidden source. I5 The results of §4.
- I6 The view changes only after a successful write, and `numbers` never leaves the store. I7 The open rule and the crash cuts. I8 One owner.
- I9 No file-system call under the store mutex but the state write, no `update` under a held guard, waiters before counting. The test flag sees only the places that ask it (`no_guard`, `held`).
- I10 Each damaged number is caught and its session kept. I11 Every file written reads back clean, and old layouts migrate. I12 No extra writes.

## Not covered: N1 to N21

Limits of the contract, named to the owner before it was built. In N1 to N8, N10 to N12 and N14 the service's own decision is wrong or missing, and the numbers mirror it. The others are limits of the numbering.

| # | Case | What a waiter wrongly concludes, or misses |
|---|---|---|
| N1 | A late or stale end: an old `Stop`, Codex's asynchronous notify | That the session is idle, while a newer turn runs |
| N2 | A repeated end. No entry on a qualifying `idle`; an upgrade on another one. Two ends in one millisecond leave the evidence the same: no entry | It misses the second end, or takes the upgrade for a turn that ended after its pin |
| N3 | A lost start hook | "Idle now" while the agent works; a pin taken in that turn times out |
| N4 | A `Stop` that another Stop hook continues | It returns at the first `idle` |
| N5 | A lost end or dialog hook; an interrupt without a hook | It times out, although the agent sits at its input or at a dialog |
| N6 | A late or doubled prompt, tool or dialog hook; a vetoed prompt; a plan dialog announced that does not open | A state after its action is over, or that a dialog went that is still open |
| N7 | The harness writes `working` before its delivery, which may not be taken, and `idle` when it took a claim back | It times out on `idle`. The mark of MCR-292 is the signal |
| N8 | `SessionStart` before the agent reads keys (MCR-303) | That the agent can take input |
| N9 | A `Stop` while a peer owes a reply; the task stays `working` | That the work is finished |
| N10 | A dialog answered, or a subagent gone, with no later hook | "Waiting now" while nobody is asked |
| N11 | Dialogs known only from the screen (`guess`), the harness's own marks | `waiting` times out |
| N12 | A dialog of another thread, a foreign conversation or a subagent | That the session's own agent is blocked; the wait does not say who asks |
| N13 | A turn that ended under a subagent's dialog | The reveal looks like an end after the pin. A `restored` or `screen` return is not taken as idle |
| N14 | A Codex thread taken wrongly while the transcripts don't name the right one; a foreign conversation; launches without hooks | Any of N1 to N12 |
| N15 | The service was down, or crashed with entries not written | It misses a short state; the state after the restart can be stale |
| N16 | Failed writes, then a good one; a session removed during a wait | How many entries there were; any entry not written before the removal |
| N17 | A run without numbers that left the old pair untouched | The old epoch continues without `discontinuity`, and that run's entries are missing |
| N18 | A new epoch | That an `idle` session is not idle, until a writer changes its evidence |
| N19 | A state folder put back by hand, forged hooks, power loss (there is no fsync) | Older or untrue values in the same epoch |
| N20 | A downgrade to 0.1.1, which drops the whole store on any error and keeps no copy | Not supported: copy the state folder first |
| N21 | A session removed or made again, seen by a continuation | `target_gone` does not say whether it exited; a fresh call can meet the new session under the old id |

Left to other issues: the tool, its scope and rate limit (MCR-294); provable completion, readiness and which turn ran; fsync.
