# Model servers

## What it does

The owner's model servers (Ollama, LM Studio, llama.cpp, vLLM, a gateway) are kept once and used by every agent that speaks their API (owner, 10 Dec 2026, MCR-408). `inference.rs` reads `inference.json` and decides which endpoint a launch uses; each adapter renders it, and `harness::endpoint_home` gives the session a home of its own.

Related: [agent-contract.md](agent-contract.md) (`Envelope::inference`, the guards), [profiles.md](profiles.md) (a role's `endpoint`), [opencode.md](opencode.md).

## The settings file

**Rules**
- Only the app writes it, through the service's `inference` op. `deny_unknown_fields` keeps a key out of it, and `keyed: true` is refused until MCR-409.
- A file that doesn't parse or validate is an error on every read. Never read it as nothing: a session could go to its vendor, or to the older file's host, instead of the one that is set. Settings → Inference shows the error, and a save replaces the file.
- A file that could not be read at all (`Unreadable::Io`: no permission, a link) is never saved over, also when it became unreadable while the page was open: `save` reads it again right before the rename. What another program of the same user does after that read is not stopped.
- It is read through `features::read_capped`: a link, a dangling one too, is refused. So only a name that is truly not there lets the 0.3.x file be read, and a FIFO can't hold a launch.
- A trailing `/v1` is refused for `anthropic-messages`, because Claude Code adds `/v1/messages` itself. A model id is one argv word that no CLI takes for an option. The limits stand as constants at the top of `inference.rs`.
- An error never lists the models an endpoint has: they are the operator's text, and an agent may be given the error (MCR-752).

**The 0.3.x file** (`local-model-server.json`, `Legacy`)
- It is read only where `inference.json` is absent, not where that is empty or broken, and stays in place for an older build. The first save writes `inference.json`.
- What 0.3.x accepted never stops a launch: a name or model id that isn't allowed now is cleaned or left out, and a server left with no model is not carried over.
- An agent gets it as its default only where a default model was chosen. With "The first", 0.3.x set no model and OpenCode kept its own choice.

## Which endpoint a launch uses

**Rules**
- `Settings::resolve`: the profile's `endpoint` first, with its `model` or the endpoint's default. A profile that names neither, and a bare launch, take the agent's default. Anything else runs on the agent's own provider.
- A profile with a model or a fallback model and no endpoint means the agent's own provider. So a default never overrides a role's model and never leaves a vendor fallback beside an endpoint.
- An endpoint that is gone, or that speaks another API, refuses the start. Never fall back to the agent's own provider silently.
- The file is read only where an endpoint can apply (`Settings::applies`), so a broken one stops only the launches it would decide. It is resolved before the launch, with no lock held.
- An endpoint launch carries only the endpoint's model (`Launch::line_profile`): a role's vendor `model` and `fallback_model` are left out, or a resumed conversation would ask the endpoint for a vendor's model.
- `profiles::check` reads no file, so it checks a role's `endpoint` by its form only. The Roles screen (`roles::view`) checks it against the settings as a launch will.

**Restart and resume**
- A restart runs where its session ran, never on today's default. `restart_route` takes the endpoint from the required session record (`Tracked::endpoint_home`) and refuses if the runner's metadata (`endpointHome`) disagrees.
- A restart looks for the conversation only where the session ran (`find_resumable_of`). A copy of the transcript in another home must never move a session to the vendor or onto an endpoint.
- An explicit resume asks the person's home first, then each endpoint home (`find_resumable_anywhere`), and runs where the conversation was found. A profile that names another endpoint is refused.
- What reads an agent's config or records for a session reads the session's home: Codex's socket check, `takes_note`, `top_level_thread`, `conversation_evidence`, subagents and context figures. If the endpoint home is gone or fails its check there is no home, never the person's in its place.
- The state file holds only the home's folder name. `endpoint_home_at` makes the path from it and checks it at each use.

## The guarantee: transport and the starting environment (owner, 10 Dec 2026)

Agent MCR never sends the person's credentials to an endpoint by itself: no key, auth header or personal agent config is in the session's starting environment or its client config. Three rounds cleared lists of variables, and each next review found an agent that loaded a credential back from its own `.env`, settings or login. So an endpoint launch is isolated instead of cleaned.

**Its own home**
- `endpoint_home` gives each endpoint and agent `<config>/endpoint-homes/<agent>-<endpoint>`, the same at every launch, so a conversation resumes there. Nothing is copied from the person's homes. It is shaped as a home (`Launch::home`), so code that looks for a conversation or `config.toml` below a home works on it.
- Every folder is opened by handle without following links, is the person's, and is 0700; nothing directly in them may be a link, which could feed in the person's own settings or logins. The steps stand at `endpoint_home` and `home_fs`. They fail closed and are no wall against a program of the same user.
- A seed file (`home_files`) is written whole and only where nothing is: never over what the agent keeps.
- No folder trust is written for it (`auto_mode::trust_cwd` is skipped), not even under an auto-mode root. Claude Code and Codex ask the operator in each new folder, every executor's worktree included, and Codex asks once to trust its hooks (MCR-74).

**An allowlisted environment**
- The agent runs under `env -i` after the login shell's files, with the `KEPT` names and the adapter's own variables (`exec_words`). It is a list of what is kept; never turn it into a list of what is cleared.
- `HOME` stays the person's, for the commands the agent runs.

**The folder that was checked**
- The session runs in an interactive login shell whose files may change folder or define a `cd` of their own. The line goes back into the checked folder right before the agent starts, and a clean `/bin/sh` starts the agent only if `/bin/pwd -P` is that folder (`launch_line`, `IN_FOLDER`). Otherwise nothing runs.
- Codex gets `--cd`, or a resume goes back to the folder its conversation remembers. OpenCode always opens a session in the folder it stored, so an endpoint line never continues one; a resume there (MCR-410) must first compare the stored folder in its database.
- Every path that goes into the line must be text without loss (`to_str`), or it would name another path there. If one is not, the launch is refused.

**Config above the session's folder** (`Adapter::endpoint_refusal`, `held_above`)
- The launch is refused while a folder above holds something the agent would read that can carry a credential, a header or an agent. The error names it. Which names, and how each agent was seen to read them, stands at each adapter's `endpoint_refusal`.
- For Claude Code and OpenCode every folder up to `/` is asked, with no project root looked for: a stale `~/.git` would move that root, and those agents don't stop at it. So a config at the root of the session's own repository refuses a launch from a subfolder too (accepted).
- For Codex the folders from the highest one with a `.git` down to the session's are asked, and a linked worktree's main checkout with the same folders there. Without a `.git` above, nothing above is read, so the person's `~/.codex` stops no ordinary repository (owner: "not checking all the way is fine").
- It fails closed: a folder that can't be listed to its end refuses. So does one that macOS keeps from the service, such as `~/Documents` above a project in it.
- The person's `~/.claude/agents` refuses too, although Claude Code did not read it with `CLAUDE_CONFIG_DIR` set (owner accepted).

## How each agent is pointed at an endpoint

- Every key and token is the fixed word `KEYLESS`, so no agent asks for a login or finds a key of the person's.
- **Claude Code** (`claude_endpoint_env`): every model variable names the endpoint's model, or a background request asks for a Claude model. `--setting-sources user,project` leaves out the folder's `.claude/settings.local.json`, which is the person's.
- **Codex** (`codex_endpoint_words`): the provider has no `env_key`, so Codex sends no key. codex-cli 0.174 refuses `wire_api = "chat"`, so its API is `openai-responses` only.
- **OpenCode** (`config`, `env`): OpenCode 2.4.5 replaces `{env:NAME}` and `{file:path}` anywhere in its config before it reads it, so a name with `{file:~/.codex/auth.json}` would bring that file in. A name may hold no brace, and the whole config text is asked again at every launch on both systems (`inference::substitutes`).
- **OpenCode's home**: `OPENCODE_TEST_HOME` moves what it reads of the home without changing `HOME` for its commands. The variable is undocumented and may change between versions, so MCR-417 checks it live. Its cache stays the person's: downloaded packages, no config.
- **Qwen Code takes no endpoint** (owner, 10 Dec 2026, MCR-428): 0.29.4 reads `~/.env` and `~/.qwen/.env` of the real home even with `QWEN_HOME` set, and walks upward for `.env` and settings files, and nothing turns either off. So its envelope lists no API; `profiles::check` and `resolve` both refuse one.

## Limits the owner accepted (10 Dec 2026): not part of the guarantee

- **Skills.** Codex 0.174 adds `~/.agents/skills` of the real home on any `CODEX_HOME`, and no setting leaves it out (`skip_host_skill_discovery` doesn't). OpenCode reads a `.agents` above the project. Each skill's name, description and path goes to the endpoint. They carry no credential, so no launch is refused.
- **Instructions above the folder** (`CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md`, OpenCode's) go to the endpoint for the same reason.
- **What is placed in an endpoint home after the check**: a link or hard link in a deeper folder, or `project_root_markers` in its `config.toml`, which would move Codex's root. Only the person, or a program running as the person, can do that.
- **Another account with write access** above the config folder can already change the person's files.
- **What the model reaches through its tools** belongs to the permission ladder (MCR-407). A shell tool can run the login profile again with the real `HOME`, or read `~/.codex/auth.json`, `~/.claude.json` or a key file.
- **The login shell runs before `env -i`.** What its files do (a credential helper, an agent started there) happens; only what they export is left out.
- **Project and org-managed config** is read as without an endpoint: checked-in settings, `.mcp.json`, `.env`, managed policy files.

## Known limits and not built

- Windows refuses every endpoint launch (`ENDPOINT_NOT_ON_WINDOWS`) until the runner can start a cleared environment (MCR-424). That took OpenCode's 0.3.x local model server away there, a known regression.
- Conversations in an endpoint home are missing from History, usage and transcripts until the session index walks those homes (MCR-425). Nothing is discarded.
- An earlier build drops `Tracked::endpoint_home` from the state file. It has no endpoints, so `STORE_SCHEMA` was not raised for it.
- Keys for endpoints: MCR-409.
