# Sessions window

## What it does

- `SessionWorkspace.tsx` is the main window's one surface: Live, Past (the Journal), Units (Experimental), Integrations and the plugins' tabs. The Journal is `JournalView` of `packages/journal`.
- `sessions.rs` is the incremental index of the local transcripts of Claude Code, Codex, Qwen Code and Antigravity (`sessions/antigravity.rs`), with OpenCode's sessions read from its database (`sessions/opencode.rs`). `session_db.rs` keeps checkpoints and events in SQLite.
- `session_commands.rs` holds the grant and the commands. The same figures feed Live's rows ([context.md](context.md)) and the analysis server ([session-analysis.md](session-analysis.md)).

## Sessions workspace

### Access

- `Access.session_workspace` is a native grant of its own, independent of `agent_workspace` and of `session_memories`. Never grant general document reads for transcripts.
- The app fetches nothing from outside services for a transcript and holds no third-party credentials (MCR-24). Ticket keys found in transcripts are text: add no network client for them.
- There is no control of sessions outside the harness. The Journal shows Direct, Connections and ticket lookups only for a host that has `control`, `connections` or `context`; `journal.ts` has none of them, and it must stay so.
- `session_memory.rs` finds memory only in fixed places and checks each read again.
- An agent's status inferred from its files is never shown as verified liveness.

### The index

- Never discard history when a folder can't be listed: any error in the walk keeps it from pruning and from being reused (MCR-370). Only a folder or a store that is absent has no sessions.
- Deduplicate usage by response, also over a restart. Cache tokens are part of the input and reasoning is part of the output, never extra totals.
- Checkpoint and events are committed in one transaction. Events and parser maps stay in SQLite and load on demand; a summary carries no activity text.
- Database work runs on blocking threads only.
- `PARSER_VERSION` is raised only when a second read repairs stored figures: it reads every user's whole history again.
- A person's fork of a conversation is not a child agent.
- `opencode.rs` is taken in with `include!`, because the examples take `sessions.rs` by `#[path]`, where a child module's file is looked for elsewhere.

### Polling

- The Journal stays mounted under the other views, because its refresh also names the earlier sessions in Live and the palette: each 5 s while shown, each `LIVE_SNAPSHOT_MS` (60 s) while Live is (MCR-139).
- `sessions_journal_since` answers with what changed since the stamp the page holds, and with everything for a stamp it no longer knows. The whole snapshot was 2.9 MB of JSON on the owner's Mac, parsed every few seconds. Keep unchanged sessions the same objects (`applyJournalUpdate`), or an open detail pane reads its session again.
- An answer that comes after a revoke is dropped.
- Live asks `sessions_pick` for its hosted conversations only. The maps per name (`held`, `carried`, `start`) go only to one session's Usage pane (`stats_of`); a list gets `Context::brief`.

### OpenCode

- Its sessions are rows of `~/.local/share/opencode/opencode.db` (seen with 2.4.5). `XDG_DATA_HOME` and `OPENCODE_DB` move that file for OpenCode, and the index doesn't follow them (known limit).
- The store is opened read-only. A session's key is `<store>#<id>`, a row and not a file: the walk never lists it, and nothing may open it as a path.
- A store that can't be read, or a symlink, is an error that keeps OpenCode's indexed sessions and no others. One without this reader's tables (before 2.x) has no sessions and is no error.
- A message still being written ends the read, unless a complete response follows it. A message changed in place after it was read isn't seen, which is why none is read open. After a revert the session is read again from its start.
- `tokens.input` leaves out the cache and `tokens.output` the reasoning, so `Usage` adds them. The tokens of a compaction count as usage, not as the conversation's context.
- OpenCode records no context limit, no cache lifetime and a `cost` of 0.0, so the Usage pane shows none of these. The cost estimate is for Claude only (owner, 7 Dec 2026).
- The grant's question names OpenCode's database and Qwen Code; a grant given before they were added isn't asked again.

### What fills a context (MCR-47)

- `sessions::Context` and `StartParts` keep sizes in bytes and names, never the text. A transcript records tokens for a response, never for a part, so don't show a part in tokens.
- Claude Code (seen with 2.1.345) records its start: `api-request-shape` rows hold the system prompt and the tool definitions, `attachment` rows the skill listing, the deferred tools, the MCP instructions, the instruction files and the agent listing. Other agents record none: the pane shows no such section, not zeros.
- The listings are deltas and are added up until the first compaction, because a whole MCP server often connects late. A resume sends a list again, so a known server or skill keeps the larger of its figures, and a removed name takes nothing back: what was sent stays in the context until a compaction. Known limit: a server whose list grew in place is undercounted.
- `Indexed::read` parses only the kinds of Claude rows that `row` reads. Add a new kind to both: `compact_boundary` was once missing there, so the size after a compaction was never read (MCR-317).
- `carried` adds up what the context still holds of a tool's output at every response, since each response reads it again. It ranks tools by cost, `tool_bytes` by what they returned. Known limit: Claude Code's own context edits aren't seen, so `held` and `carried` are upper figures.
- Codex writes the same token count again on a rate-limit update: only one whose session total moved is a response.
- The list of all running sessions (`SessionsUsage.tsx`) uses the Live list's read and asks for nothing. Its figures are for a conversation's whole life, not a day: the index keeps no days.
- The fields are typed in `src/utils/contextParts.ts`, not yet in `packages/journal`'s `ContextStats`.

### Tile colours

- A colour is the person's mark in this window (`utils/tileColours.ts`): never sent to the service.
- It belongs to the running session and marks each conversation that session holds. Kept by conversation alone, it was lost at `/clear`.
- Never prune colours by what the lists show: a closed chat is briefly in neither list, and one older than the history leaves it.
- A chat without a colour shows its nearest ancestor's, and nothing is stored for it. The root Supervisor's is never passed down. Amber for "needs you" wins over the stripe.
- Ask whether anything changed before writing the settings: a write of unchanged settings is still a write.

### Memory reader windows

They get a validated `memoryDocument` URL and read-only copies of the preferences (`utils/documentWindow.ts`). They never write the main workspace, own its watchers or take its launch paths. Native menu events go to the focused window.

### Live conversation (MCR-500)

The page side is in [frontend.md](frontend.md).

- `live_conversation` checks the hosted session, adapter, conversation id and grant before the read and again before it answers. The page sends no path.
- A revoke raises `session_epoch`, so that a quick new grant can't revive a read that was under way. Lock the grant, then the index.
- A session marked `foreign` is refused even while a permission notice covers the mark. Endpoint homes, ended sessions, subagents, a missing or mixed identity, and a conversation with two sources fall back to the terminal.
- A later Codex metadata row may repeat the first id or name the parent that the first row declared. Any other id ends Live reads of that file, also after a checkpoint is loaded again.
- A page holds at most 50 previews and says when text was cut. A cursor of another revision gets a fresh recent page.
- A binding check asks the service for `sessions` with `conversationFor`. An older service ignores that and sends the full list, so check both replies the same way.
- Hooks and the harness stay the source of attention and liveness.

### Command results and edits in a conversation

- Commands and results are drawn as text (`ActivityDetail`), from the indexed previews only. Paths in them never cause a read.
- Completed means a paired exit code of zero, without an error or a running header that contradicts it. Never search stdout for a status line: earlier checkpoints did, so `live_page` builds such a transcript again (`sessions/live.rs`).
- A text header gives an exit code only to a matching built-in call, in the default or `functions` namespace. The namespace travels with the call, so that another server's tool of the same name can't supply a built-in edit.
- A call with a reply but no exit is not an unanswered request; show the two apart.
- A call or result recorded twice shows once; in doubt both show, so that no failure is hidden (MCR-504). Known limit: a page that starts after the first record can't know of it until the earlier page loads.
- An edit shows the requested change, even if the call failed. Clipped input, an unsupported patch or a diff over 300 lines shows the recorded preview.
