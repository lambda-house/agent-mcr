# Antigravity adapter

## What it does

Antigravity (`agy`, MCR-319) is a C3 agent. Its adapter supports model and effort settings, permission prompts and transcript indexing. Settings → Agents installs the global plugin for hooks and MCP.

See [agent contract](agent-contract.md), [installation](consent.md) and [harness service](harness-service.md).

## How it starts

**Decisions**
- Start in `accept-edits` in every folder (10 Dec 2026). Refuse `auto` until D18a. Auto-mode roots do not apply.
- `--settings` allows `mcp(agent-mcr_mcr/*)` and denies `write_file(<config_dir>)` plus role restrictions. Windows has no guard and refuses roles with denies.

**Deny rules** (MCR-460, `translate_deny_rule`)
- Require a [documented equivalent](https://antigravity.google/docs/permissions/?tab=cli) for every rule, including inherited rules, or refuse launch.
- Translate `Bash(git push:*)` to `command(git push)`. Refuse exact commands and embedded wildcards.
- Translate `Edit(//work/data/**)` to `write_file(/work/data)`. Reject relative paths and other globs.
- Refuse `Read` (agy also denies writes), `Write`, regex, unsandboxed and download_url.
- Live checks pending for file and shell writes to the config folder, push denial and settings precedence.

**Installation (MCR-320)**
- Resolve the program via `agent_check::program` (`agentProgram` on the page).
- Use Homebrew's `antigravity-cli` cask and check `agy --version`. Google scripts edit shell profiles and aliases and refuse `--skip-path`. Offer copy only, also on Windows (MCR-321).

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
- The service supplies kernel ancestry depth, discarding caller-provided depth. Same-user programs are outside this protection.
- Filter nested hooks via `ANTIGRAVITY_AGENT` and `hook-depth`. Allow 3 s for `agy-hook`. Detect prompts and interrupts on screen.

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

- Command matching is best-effort. Redirection and command substitution can trigger whole-line matching and a prompt.
- Inherited force-push wildcards prevent delivery leads from launching Antigravity executors.
- An installed plugin names the program's path, so after a return to an earlier build that program runs as its hook and server and knows neither rule. The plugin must be removed first (`agy plugin uninstall agent-mcr`), and the settings row has to say so.
