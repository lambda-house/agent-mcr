# Context

## Context figures (MCR-149)

### What it does

- `whoami`, `session_status` and every node of `overview` carry `context`: the session's context size, cache age, rounds and token use, from its transcript. `contextNote` goes with it. The guide's topic `context` (`CONTEXT_GUIDE`) explains each figure to agents.
- The harness service reads the transcripts itself, with a parser for numbers only (`transcript_stats.rs`). It never uses the app's index or its parser, so a change here doesn't reset the app's history.
- The record format is the adapter's (`Adapter::records`): Claude Code, Codex, [Qwen Code](qwen.md) and [Antigravity](antigravity.md). Other agents have no figures.

### What is kept

- Numbers, in memory only. Never keep a prompt, title, folder, ticket key, or the name of a tool, skill or agent. The one string from a record is the latest model name, cut to `MAX_MODEL`; a Codex policy is a name from `mode_now.rs`; response ids are kept as hashes.

### Reading

- No file is read on a request's thread. One worker (`Contexts`) reads what was asked for in slices, the least recently served first, so one long transcript keeps no other waiting. A request waits at most `CONTEXT_BUDGET`, on a condition variable and never on a file. Never hold the map's lock across file I/O.
- Figures are never those of a part of a file. A session not read to its end in time gets the figures of its last full read, with `complete: false` and their age, or only `rounds`.
- `Follow` reads on from its offset and starts over when the file is no longer what it read (`rewritten`). Known limit: a rewrite in the middle of a file that also grew isn't seen.
- A hosted agent can report any path, so a path counts only when the file names the session's conversation and lies inside the agent's real transcript folder (`locate`). `open_confined` opens each folder from the root down without following a link, so neither a swapped link nor a named pipe leads anywhere. Every other reader of agent files in the service opens regular files only (`open_regular`).
- Known limit: a person whose `~/.claude` is a link gets `context: null` (`real_root`). Ended and forgotten sessions have none either.

### Counting

- A response counts once, though it is recorded in several rows; a repeated row moves no time. Cached tokens are part of the input and reasoning is part of the output: never add them again.
- `cacheTtlSeconds` is `assumed` (one hour) for Codex and Qwen Code, which record none, and `cacheLikelyWarm` is an estimate. `tokensEstimated` says that the size after a compaction is an estimate.
- `inputEquivalent` uses the list-price ratios of the token study (`CLAUDE_EQ`, `CODEX_EQ`). It is null for Qwen Code and Antigravity: not studied.
- `unattributedTurns` are responses that belong to no round the harness knows. They are never merged into the first round.

### `freshRecommended`

For an executor (a session with a supervisor that leads none), it lists the limits of rules 11 and 13 of the comms contract that the session breaks: `REUSE_ROUNDS`, `REUSE_IDLE_MS`, `ROUND_TURNS`, `ROUND_MS` and any compaction. It is null for other sessions, and while the figures aren't complete.

Not built (MCR-150): limits in the profiles, rule 13's 3 hours of work, and the same answer at `task_assign`.
