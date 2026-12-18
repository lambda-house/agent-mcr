# Antigravity adapter

## What it does

Antigravity (`agy`, MCR-319) is a C3 agent (`agents/plugins/antigravity.rs`, profile `antigravity`): started as `agy --mode accept-edits` with `--model`, `--effort` (`low`..`max`), `--settings` (`permissions.allow` for `mcp(agent-mcr_mcr/*)`, `permissions.deny` for `write_file(<config_dir>)` plus profile denies), turn hooks (`SessionStart`, `PreInvocation`, `PostToolUse`, `Stop`), `mcr` MCP via the global `agent-mcr` plugin (`agent_plugin.rs`, Settings → Agents), screen prompt/interrupt detection, and transcript indexing (`sessions/antigravity.rs` + `conversation_summaries.db`). What was run against `agy` is under "What the probe showed"; no deny rule was ("Deny rules").

Related: [agent-contract.md](agent-contract.md) (rungs, gaps), [consent.md](consent.md) (a missing agent), [harness-service.md](harness-service.md) (hooks and state).

## How it starts

**Decisions**
- The bare line is on the edit rung (owner, 10 Dec 2026), not on `auto` as the owner chose on 7 Dec. `auto` is `agy`'s own default, runs file edits and the commands `agy` judges safe, and is refused until D18a. The mode doesn't depend on the folder: Antigravity has no part in the auto-mode roots.
- `--settings` passes `permissions.allow` for `mcp(agent-mcr_mcr/*)` and `permissions.deny` for `write_file(<config_dir>)` plus profile denies (`hooks`/`mcpServers` are refused by `--settings`). On Windows there is no guard, and a profile with a deny rule is refused.

**Deny rules** (MCR-460, `translate_deny_rule`)
- A rule passes only where `agy`'s documented matching denies the same thing; any other refuses the profile, the executor that inherits it and the launch. Never pass one on as written: a rule that can't match looks like a guard and denies nothing.
- A command target is a literal word prefix, and a `*` inside it is a literal star. So `Bash(git push:*)` becomes `command(git push)`, while `Bash(git push * --force*)` and an exact `Bash(git push)` (which `agy` would widen) are refused.
- A file target is a path and covers everything below it; no glob form is documented. So `Edit(//work/data/**)` becomes `write_file(/work/data)`. A path relative to the project or the home is refused: nothing shows that `agy` reads it from the same folder.
- `Read(...)` is refused, as `agy`'s `read_file` deny also denies writes. `regex:`, `unsandboxed` and `download_url` rules are refused as unverified or without effect.
- The source is Google's page, https://antigravity.google/docs/permissions/?tab=cli (read 18 Dec 2026), and nothing else. **No deny was seen to hold in a live `agy`**, the config guard included. Still to run: the guard against the file tools and against a shell command that writes there, `command(git push)` against a push, and whether a project's or the user's settings can widen either.

**When `agy` is missing** (MCR-320, owner, 6 Dec 2026: the person must get enough to act on)
- The install panel shows as for the other agents (see [consent.md](consent.md), "A missing agent"). The program's name is not the agent's id: ask `agent_check::program` (`agentProgram` in the page).
- Google's scripts are copy-only: each ends in `agy install`, which edits the shell profile and purges aliases, and `install.sh` refuses the `--skip-path` flag that would stop it. Homebrew's cask (`brew install --cask antigravity-cli`) is what Install for me runs; `versioned` runs `agy --version`. On Windows nothing runs on a click (MCR-321): `--skip-path` is untried there.

## The plugin (MCR-319, owner, 6 Dec 2026)

`agy` takes hooks and MCP servers only from its own config folders, with no flag or variable for either. So the owner signed one exception to "Nothing is written into the user's own agent config files": a plugin the operator installs with a click.

**Rules**
- Agent MCR itself writes nothing below `~/.gemini`. `stage` writes the three files into its own config folder, and `agy plugin install <that folder>` puts them in place, on the operator's click, in a terminal they watch.
- `stage` looks at everything before it writes, refuses a link or a foreign file by name, and removes nothing but its own temporary file. A staging folder linked to Antigravity's plugins would otherwise be a write below `~/.gemini`.
- `state` reads the file system: never call it with the store locked. Anything that isn't exactly ours is `Foreign`, and Agent MCR offers nothing over it.
- Raise `VERSION` when the files' content changes, not with the app: an app update that changes none of them leaves an installed plugin current.
- Left out on purpose: a `PreToolUse` hook, because that event decides whether a tool runs and `--harness-hook` never decides (D6); a memory server, because a file installed once can't follow the memory switch (MCR-246); a rules file, which would tell every `agy` on the machine that Agent MCR hosts it; `--supervise`, which starts the service.

**Quiet outside a hosted session**
- The plugin is global: every `agy` on the machine runs its hook and its server. Neither may print, fail, start the service or the runner, or keep the service from its idle exit.
- The hook's input is read to its end on every way out (`hook_request`, `drain`), so `agy` never writes into a pipe nobody reads.
- The server line is `--harness-mcp plugin` (`plugin_bridge`), not plain `--harness-mcp`, which fails when the service is down and gives an unhosted agent the whole tool list when it is up. It is dispatched in `main.rs` before the config folder is made, so a folder that can't be written fails no unhosted `agy`.
- It asks with a `hello` that has `"plugin": true`, because every build answers `hello` without identifying the caller or starting a runner. No `plugin` part in the answer means not hosted. `who_quietly` answers it, and `agy-hook` too, without starting the runner.
- `AGENT_MCR_HARNESS` only says where to ask. A shell that inherited it and left its session isn't hosted; the kernel's ancestry decides.
- The hook is sent only to a service whose `hello` said `hosted` (`send_hook`). An earlier build would take it for any agent's hook and mark the session as reporting.

**What a hook may say**
- `trim_agy` is a list of what is kept (`AGY_FACTS` and the tool's name), never of what is dropped. The person's prompt, a tool's arguments, paths and any field a later Antigravity adds stay in the hook's process.
- The service checks the same again (`agy_payload`), so a caller can add nothing. No path is taken from a hook: the transcript's place is to be computed from the id.
- A copy of `agy` that the session's agent starts inherits the variables and loads the same plugin. The kernel's depth tells them apart: the service writes `hook-depth` itself and drops a caller's (`served_payload`). Like the ancestry it is no wall between same-user programs.
- `Harness::hook` routes `agy-hook` for `antigravity` (filtering nested runs via `ANTIGRAVITY_AGENT` / `hook-depth`); `send_hook` bounds it to 3 s, and `Harness::look` detects screen prompts and interrupts.

## What the probe showed

`agy` 1.5.25, signed in, 7 Dec 2026, with a logging plugin. These are observations of that version, not promises. Where they differ from Google's docs, they hold.

**Install**
- `agy plugin install` copies the three files byte for byte into `~/.gemini/config/plugins/<name>/` and records it in `~/.gemini/config/import_manifest.json`; `uninstall` removes both and leaves `~/.gemini/antigravity-cli/mcp/<plugin>_<server>/`. So `state` could compare bytes too.
- `agy plugin validate <dir>` checks a folder as the loader reads it.

**Events**
- The loader knows six: `SessionStart`, `PreInvocation`, `PostInvocation`, `Stop`, `PreToolUse`, `PostToolUse`. None reports a permission prompt, so prompts come from the screen only.
- `SessionStart` comes at the first prompt of a new conversation, not at the program's start; after `/clear` at the next prompt, with a new `conversationId`. A start with `--conversation` fires none: the first hook is `PreInvocation`.
- `PreInvocation` fires per model call; with `invocationNum` 0 it is a turn's start. A turn that ends by itself ends with `Stop` (`fullyIdle` true, `terminationReason` `NO_TOOL_CALL`).
- Esc during a turn or a rejected dialog ends it with no `Stop` (`⎿  Interrupted · What should Antigravity CLI do instead?`), so turn ends are also read from the screen. Ctrl+C twice exits with no hook; print mode ends without `Stop` at a blocked tool.
- `PreToolUse` fires before a permission dialog; `PostToolUse` only after the tool ran, with its whole result.

**Process and time**
- A hook and the server are direct children of `agy` and inherit its environment, so `AGENT_MCR_SESSION` and `AGENT_MCR_HARNESS` reach both. The working folder is the plugin's; the payload's `cwd` is the workspace.
- A nested `agy` started by another hosted agent inherits its `AGENT_MCR_SESSION`; the service ignores it via `ANTIGRAVITY_AGENT` / `hook-depth`.
- A shell tool's command gets `ANTIGRAVITY_AGENT=1`, which a top-level `agy`'s hooks don't have. That a nested copy carries it is inferred, not run: test it before relying on it.
- Empty stdout and exit 0 are accepted for all six events, `PreToolUse` included.
- Hooks run in line with the agent, and one that outlives its `timeout` (5 s in `hooks.json`) is killed. `send_hook` can take about 10 s at worst, so a slow service delays every turn.

**Payloads and MCP**
- Every event has `conversationId`, `rootConversationId`, `cwd`, `modelName`, `lastUserInput` and `transcriptPath` (`~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript_full.jsonl`).
- The tool events add `stepIdx` and `toolCall` (`id`, `name`, `args`); `Stop` adds `fullyIdle`, `continuationActive`, `terminationReason`, `error` and `executionNum`. Tool names seen: `run_command` (`CommandLine`), `read_file`, `call_mcp_tool` (`ServerName` is `<plugin>_<server>`, `ToolName`, `Arguments`).
- Only the hooks get `ANTIGRAVITY_CONVERSATION_ID`. The server learns a call's conversation from `_meta` (`antigravity.google/conversation_id`).
- The client sends `server/discover` first and goes on after a method-not-found error.
- Each call of a plugin's tool asks permission. `--settings '{"permissions":{"allow":["mcp(<plugin>_<server>/<tool>)"]}}'` allows one for a single session and writes nothing. `--settings` refuses `hooks` and `mcpServers`, so the plugin stays the only way in for those.

**Screens**
- Idle: an input box `>` between two rules, with `? for shortcuts` at the bottom left; a typed, unsent line takes that text away. Working: a braille spinner line and `esc to cancel`.
- A command's dialog: `Requesting permission for:`, `Run this command?`, then `1. Yes, run command`, `2.` always in this conversation, `3.` always (written to `settings.json`), `4. No, cancel`. In `auto` a `touch` ran without it.
- An interactive start in a folder that isn't listed as trusted asks `Do you trust the contents of this project?`, also when a folder above it is listed. Print mode doesn't ask.

## Known limits and not built

- A command deny is best-effort. By Google's page, `agy` matches the prefix through pipelines and wrappers such as `env`, but a line with `$(...)`, a redirection or a flag that runs a program (`git -c core.pager=`) is compared only as a whole and otherwise asks.
- A creator whose denies hold a wildcard can't start an Antigravity executor, as the executor inherits them. A delivering lead with the force-push denies is one.
- An installed plugin names the program's path, so after a return to an earlier build that program runs as its hook and server and knows neither rule. The plugin must be removed first (`agy plugin uninstall agent-mcr`), and the settings row has to say so.
