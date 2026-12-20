# Auto mode

## What it does

- The operator names folders ("roots") in `auto-mode.json`. Below a root, a Claude Code session starts in `auto`, and a Codex session gets Codex's own approval review and, on macOS, Unix sockets in one folder.
- `auto_mode.rs` finds the root and writes Claude's trust record; `Launch` in `agents.rs` decides what a root does to a line; `codex_sockets.rs` and `codex_review.rs` check Codex before it starts.

Related: [agent-contract.md](agent-contract.md) (rungs), [profiles.md](profiles.md), [plan-first.md](plan-first.md), [inference.md](inference.md).

## Roots (`auto_mode::matching_root`, MCR-152)

`{"roots":["~/work"]}` in the Agent MCR config directory: `~/Library/Application Support/agent-mcr`, `%LOCALAPPDATA%\agent-mcr` or `${XDG_CONFIG_HOME:-~/.config}/agent-mcr`. No file or an empty list: no roots.

**Rules**
- Only the operator edits the file; each launch reads it.
- A root is absolute or starts with `~/`. One that resolves to the home folder, to a folder above it, or to one that holds Agent MCR's config directory is logged and ignored: it would cover everything, the file itself included.
- The first root left that holds the canonical folder of the session, by whole path components, counts.
- Never the root Supervisor, and only an agent whose envelope says what a root does to it (`Surface::uses_auto_root`).
- An error about it is fixed words; details go to the service's log.
- A file that can't be read or is invalid refuses a Claude launch. A Codex launch keeps its plain line and says so in `effectiveMode`, and it reads the file only where a root could change its line.
- `effectiveMode` (`whoami`, `overview`, the Live row) describes the launch, with failures and, of the file, only roots, matched or ignored. The operator can change a running session's mode. It is null for a session older than the field.

## Claude Code under a root

**Rules**
- A root promotes the rungs in `Surface::promotes_under_root`, Ask and Edit, to `auto` (MCR-407). Bare sessions too.
- A `plan` profile keeps its mode. A session that plans first starts in `plan` with the allowed servers and folder trust in place, for the mode picked after the plan.
- Profile validation, pins, tool denies, delivery rules and owner words still apply.
- A promoted line also allows the MCP servers named in `allowedMcpServers`, none by default (MCR-25). A rule goes by name, whoever configured the server.
- One bad name refuses the file: without its list a session would still run in auto. None may hold `supervisor` (`terminal_write`, MCR-76).

**Accepted:** an SRE session under a root runs `kubectl` without asking. Besides the denies the role itself names (best-effort), only Kubernetes RBAC and Claude's classifier limit it.

**The trust record** (`trust_cwd`): `projects.<canonical folder>.hasTrustDialogAccepted` in `~/.claude.json`, or in `.claude.json` below an absolute `CLAUDE_CONFIG_DIR` the service sees.
- Only for a session the root promotes, never on an inference endpoint (owner, 10 Dec 2026).
- The file is Claude's. Write it only under Claude's own lock (the folder `<config>.lock`, waited for up to 2 s, never stolen), read again under the lock, and install it atomically.
- A restart prepares trust before it hangs up the old process; if that fails, the old one keeps running. A fresh launch goes on without it, and Claude may ask.
- The record stays after the root is removed.

## Codex: Unix sockets under a root (`codex_sockets.rs`, MCR-162)

On macOS a workspace-write session under a root runs in the permission profile `agent-mcr-sockets` in place of `--sandbox workspace-write` (`codex_socket_words`). `--ask-for-approval on-request` stays. Linux, Windows, read-only profiles and the root Supervisor keep their sandbox: Seatbelt is the only one this was verified against.

**Rules**
- Never `--sandbox` and the profile on one line (`one_sandbox`): Codex then silently ignores the profile.
- The profile's files are workspace-write's as Codex renders it, with `.git`, `.codex`, `.agents` and `.aws` read-only. Codex's built-in `:workspace` was rejected because it leaves `.git` and `.codex` writable.
- Sockets only below `CODEX_SOCKETS` (`/private/tmp/agent-mcr-sockets`). The others in `/tmp` and `$TMPDIR` (a browser's, an agent daemon's, a JVM's) are ways out of the sandbox.
- Set `allow_local_binding` and both `dangerously_*` switches on the command line, also when false, so no lower config layer sets them.
- The proxy gets no allowed domain. Anything outside, `git push` and `gh` included, is refused there and goes on to whoever reviews.
- Writable besides that: the build caches of `CODEX_CACHES` (MCR-205). The owner accepts that each holds code later builds run outside any sandbox (17632). What would change every build stays closed (`CODEX_CACHES_CLOSED`), and the check proves it. `~/.cache` and `~/.npm` aren't granted: nothing needed them.

**TCP ports go with the firewall** (owner, 25 Nov 2026, 17284)
- Seatbelt can allow listening only on every address, and its `localhost` rule doesn't stop an accepted connection: a listener in the profile answered on the Mac's network addresses. The owner accepts that, with the macOS firewall as the mitigation.
- So a session may listen only if the firewall is on at launch. Only one whole, known answer of `socketfilterfw` counts as on (`firewall_from`, `FIREWALL_ANSWERS`); anything else means no ports.
- The state is read at launch. A firewall turned off later leaves the ports until a restart.

**The check before each launch** (`codex_sockets::check`)
- The words are not trusted alone: without Codex's proxy the same words mean the whole network and every Unix socket. So Codex itself runs our probe in this sandbox first, through the session's login shell, in its folder and with its environment. The module docs say what the probe must see.
- Everything fits in one `DEADLINE` of 2 s, and is decided before a restart hangs up the old session.
- A config, rules or managed file that could widen the proxy, or a folder that can't be listed, refuses the profile (`refusal`): Codex could still open by name a layer we didn't see.
- Only the fixed messages are shown (`MESSAGES`), never text of the probe, of Codex or of a config file.
- Refused means workspace-write with its network off on the command line (`CODEX_NETWORK_OFF`), never a refused launch. "Network off" is claimed only when a second probe saw it: managed requirements apply after the command line and may still grant it.

**What the check can't prove:** a domain granted by a cloud-managed requirement; exec rules a session saves or loads while it runs; a change between the check and the start, the firewall included; the fallback's network beyond what its probe saw; a difference the terminal makes, since the check runs without one. It trusts the owner's shell startup files, which could forge the probe's line, and the `codex` it finds: agents run as the owner.

**Facts about Codex** (codex-cli 0.172)
- It passes a profile's Unix sockets only with the network on and its managed proxy running, an experimental feature (`network_proxy`). Only the debug command `codex sandbox --allow-unix-socket` does it with the network off.
- `codex sandbox` takes the legacy `sandbox_mode` only without `-P` and `--cd` (`off_command`).

**In such a session**
- Run sbt with `--no-server -Dsbt.server.forcestart=true`: its server binds a socket in `$TMPDIR`.
- Postgres can't start (Seatbelt refuses `shmget`, and Codex has no setting for it). One started outside, with its socket below `CODEX_SOCKETS`, is reachable.

**Not verified live:** a launch that takes ports because the firewall is on, and whether the firewall then asks about a test binary.

## Codex: approval review under a root (`codex_review.rs`, MCR-518)

The exception to D6 (owner, 15 Dec 2026): an eligible session's sandbox escalations and tool approvals go to Codex's own reviewer (`approvals_reviewer='auto_review'`), on every system. The harness never answers.

**Rules**
- Eligible is a workspace-write session under a root (`Launch::codex_could_auto_review`). Never: the root Supervisor; an implementer and all below one (`ProfileRef::allows_auto_review`; a role this build can't read counts as one); a custom inference endpoint, its reviewer unverified; an executor below a delivering lead, since Codex can't enforce the delivery denies; a session whose sandbox check failed without showing the network off.
- Every other Codex launch pins `approvals_reviewer='user'`: the person's config could select the reviewer.
- Before a launch, and before a restart stops the old session, a helper asks Codex for its effective config there, within 2 s (`codex_review::check`): no model turn; only a fixed verdict leaves it.
- The operator reviews on a project's reviewer policy, a custom provider, the review feature off, a managed restriction, a folder cmd.exe can't pass, a failed or late helper, or any Codex config of an untrusted project (which can be trusted in the session).
- Codex calls its permission hook before it chooses a reviewer (0.177.3): only the terminal's approval signal marks a reviewed session as waiting.

**Who may pass it on**
- Each launch records it (`delegates_auto_review`). New executors and restarts check the whole chain above.
- The root Supervisor may, by the executor's own role. A lead that delivers may not.
- A normal restart and a runner restart both keep the session's recorded ceiling. Within it Codex can retry a failed capability check. A later refusal for the same conversation also blocks review. Resume from Past and fork require a grant from the newest recorded launch, with refusals winning ties.
- An older build can keep the display text (`effectiveMode`) while dropping grant fields on save. A missing grant tells us nothing about who reviewed earlier turns. Never infer one from that text, a backup or socket access. A fresh conversation goes through all checks again.
- Forgetting a session widens nothing (MCR-585): those below lose the right if it had none, else keep whom theirs came through (`review_via`). Not recorded: any withdrawal takes it.
- A running reviewed session is not bound below a lower ceiling.
- The operator can give it to a running Claude session in the app (MCR-548, `Store::review_step`). A withdrawal takes it from all that have it through that session, also in Past, but not a fork. No grant if a record shows an implementer ran it (`review_bar`). The dialog names an unknown past.
- Known limit: that past is lost when nothing of it is listed, or it ran between two `/new`.

**Diagnosing prompts** · Unix sockets and ports describe sandbox access. Codex still uses `on-request`. The reviewer setting selects who handles a request, subject to managed policy. An agent can explicitly request escalation even for a read. [Codex rules](https://developers.openai.com/codex/rules/) apply to command prefixes. A simple chain can be checked command by command, while redirection or substitution can leave a whole shell invocation that a saved `gh` prefix does not cover.

## A Codex session's own `TMPDIR` (`session_tmp.rs`, MCR-243)

Codex's sandbox may write the folder that `TMPDIR` names (codex-cli 0.174). That was the per-user temporary folder `T`, where xcrun's cache decides what `/usr/bin/git`, `clang` and `make` run for every program of the user. So on macOS each Codex session gets `<per-user cache folder C>/amcr/<session id>/` (owner, 5 and 6 Dec 2026). With the default profiles it can then write neither `T`, `C` nor a sibling's folder, unless its own working folder, which is writable, covers one of them.

**Rules**
- `Adapter::private_tmpdir` alone decides which agent gets one: every Codex launch, the root Supervisor included, but no agent install.
- Set `TMPDIR` in the line too (`session_argv`), for the session and every check line, as the last step before `exec`, after the startup files and the folder change: one that sets its own (a zsh `chpwd` hook) would win otherwise. `&&` starts nothing when a step fails.
- The root is below `C`, never `T`. Codex resolves the path when it starts, so whoever can rename a folder above it could point the write grant elsewhere; every Codex started outside Agent MCR can write `T`.
- The folder is made new, 0700, through a checked handle. Right before the spawn its path must still lead to it (`Made::still_named`), else the launch is refused.
- Keep the path short, in the `/var/folders/…` spelling. A Unix socket's path has at most 103 bytes, which leaves 36 for a name below `TMPDIR` (28 for a tool that writes `/private/var`).
- The service never deletes, renames or repairs such a folder, not even that of a launch that failed (owner, 18323). Automatic cleanup needs a design first (MCR-343).

**Removing one by hand:** its name is the session id, below `$(getconf DARWIN_USER_CACHE_DIR)amcr/`. First check that no Agent MCR instance runs that session (`scripts/cockpit-demo` shares the folder) and that `lsof +D <folder>` shows nothing. macOS doesn't clean `C` routinely; a safe boot clears it.

**Known limits**
- A writable root added by a profile or the operator that covers the cache folder opens every session's folder, and the path the next session's `TMPDIR` names.
- A bash or ksh `DEBUG` trap in a startup file runs before `exec` too, and can still set `TMPDIR`.
- A session started before this build keeps `T` until it restarts.
- A tool that asks macOS for its temporary folder (`confstr`) and ignores `TMPDIR` can be refused its writes: under the socket profile the answer is still `T`.
- A startup file that redefines `export` or `exec`, or aliases `codex`, is the operator's own code and isn't covered.
- Claude Code and Qwen Code keep the runner's `TMPDIR`: the harness gives them no sandbox, so they can write anything the user can. Any unsandboxed program can still poison xcrun's cache, which everything but the harness's own Git trusts ([supervisors.md](supervisors.md)).
