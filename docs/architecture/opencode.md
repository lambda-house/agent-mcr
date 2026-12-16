# OpenCode

## What it does

OpenCode reports no turns, and the harness can't name its conversation at launch. A plugin of OpenCode's own (`plugin` in `agents/plugins/opencode.rs`) tells the service which conversation a session holds, so the Usage pane knows whose figures to read (`src-tauri/src/sessions/opencode.rs`).

Related: [agent-contract.md](agent-contract.md) (its modes, config and gaps), [inference.md](inference.md) (model servers), [harness-service.md](harness-service.md) (whose conversation a session takes).

## The plugin

**Rules**
- It is written to `opencode-plugin/` in the config folder before every launch and named as a folder in `OPENCODE_CONFIG_CONTENT`; nothing goes into the person's own OpenCode config.
- It reports top-level conversations only: a child's `session.created` has a `parentID`. It says nothing without `AGENT_MCR_SESSION`, and no failure of the hook reaches OpenCode.
- Once subscribed it also lists the sessions and reports the newest one created since its own process began, because a launch with `--prompt` can create one before the plugin is active. Never report an older one: the service would mark it as not the session's.

## The hook (`agents::OPENCODE_HOOK`)

**Rules**
- It carries the conversation id and nothing else. `opencode_payload` makes the payload on both sides of the socket, so a caller can't add its own `conversation-found`.
- `send_hook` asks `hello` first and sends only to a service that lists the event (`knows_hook`). An earlier build would read it as any agent's hook and mark the conversation as not the session's own.
- The id dates itself (`opencode_ms`), and that date is the evidence for `takes_conversation`: an id from before the launch is marked foreign (MCR-179). The id keeps only about 795 days of the time, so the date is the latest one at or before the service's clock plus `OPENCODE_CLOCK_SLACK` (5 minutes); without the slack a clock set back a little would date a new id 795 days back.
- The hook binds or marks the conversation and changes nothing else: no state, no task, no `hooked` (`apply_hook`). It counts only for an adapter whose `conversation_hook` is this event.
- An `opencode` that the session's shell tool starts inherits the config and the plugin. `OPENCODE_SESSION_ID`, which OpenCode sets for those commands, is the adapter's `nested_marker`, so that copy's hooks say nothing.

## Facts about OpenCode (2.4.5, checked live on 7 Dec 2026)

- It loads a local plugin from a folder, never from a single file.
- Its server answers requests before its plugins are active; a bare `serve` loads them only when something asks for the plugin list. In the TUI the plugin was active before the first prompt's session.
- The first 12 hex digits of a conversation id are the complement of the low 48 bits of (creation time in ms × 4096 + a counter).

## Known limits

- A new conversation in the same terminal (`/new`) is followed. Going back to an older one in OpenCode's list creates nothing and is not seen.
- Each report is a process of its own: two in quick succession can arrive out of order and bind the older one until the next.
- `OPENCODE_SESSION_ID` is not cleared at launch, because what OpenCode does with an empty one isn't known. A runner that has it in its environment silences every OpenCode hook.
- A session can't be restarted or resumed: `restart_plan` takes only an agent that reports its turns, and the adapter resumes no conversation until MCR-410.
- Not built: OpenCode in the Journal's provider filter (`packages/journal`, Codex and Claude only; its resume line is `claude --resume` for every agent but Codex), and a reader for the harness's own context figures (`transcript_stats`, `context` in `whoami`).
