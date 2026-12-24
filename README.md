<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <img src="docs/images/logo-light.svg" alt="Agent MCR" height="56">
  </picture>
</h1>

**Agent Mission Control Room.** A local harness for a group of coding agents on macOS or Windows.

Developed by Lambda House. Published by Paystream B.V.

![Agent MCR's Live view: the sessions of one folder with their state, context size and cost on the left, a session's terminal in the middle, and its Usage pane with context, cache, tokens and tool calls on the right](docs/images/live.png)

- **Sessions.** The Claude Code and Codex sessions on this machine: active and inactive, who started whom, models, tokens, tool calls, and ticket mentions.
- **Live.** Claude Code, Codex, Qwen Code and shell terminals running inside the app. They keep running when the app quits. Each shows what it is doing (working, idle, waiting for you), and the ones waiting for you are listed on top and raise a macOS notification. An earlier Claude Code, Codex or Qwen Code session can be resumed here.
- **Supervisor.** A Supervisor session in the app, or an outside agent you allowed, creates and resumes sessions, gives them tasks and follows the results through an MCP server (below). It can start a session in a git worktree of its own, as a hosted agent can for an executor it starts: the harness makes the checkout, and removes it when the Supervisor or that agent ends the session, unless it holds local changes, commits that are neither merged nor pushed, or ignored files outside `target`, `node_modules`, `dist` and the paths the request named as disposable, or another running session still uses it. It cannot answer permission prompts: those are yours.
- **Between sessions.** Every hosted agent gets the `mcr` tools: see its peers and their roles, message them, report to you that it needs you or that a piece of work is done, and leave notes for later sessions on a bulletin board.
- **Memory notes.** Beside a session: the memory notes Claude Code keeps for its folder (the index, then the notes by type, also in a git work tree), then the agents' other Markdown (instructions, rules, plans, skills), with what changed since you last read it.
- **Memory.** Experimental and off until you turn it on ([docs/FEATURES.md](docs/FEATURES.md)): sessions get the `mcr-memory` tools of a memory service you connect in Settings → Memories.
- **Planned.** A dependency graph, and a control in the app to start a session in a new git worktree.

## How it is built

![Agent MCR's architecture: the app (a Tauri 2 window with a React webview over Rust commands), the harness service with the agent contract, the roles and the tools between sessions, the runner with the hosted sessions, and teob memory shared by the agents](docs/images/architecture.svg)

A solid frame is built, a dashed one is a preview behind a feature flag ([docs/FEATURES.md](docs/FEATURES.md)), and a dotted one is planned.

The parts in detail: [ARCHITECTURE.md](ARCHITECTURE.md). The design it grows towards and its decisions: [docs/AGENT_HARNESS_DESIGN.md](docs/AGENT_HARNESS_DESIGN.md).

## Status

Preview (0.x): macOS on Apple silicon, from 0.2.2 on a Windows installer for x86_64, and from 202612.13.1 on a Linux .deb for x86_64. Windows support still needs validation on a real Windows machine. The builds are on the [releases page](https://github.com/lambda-house/agent-mcr/releases), and the macOS one is in Homebrew too (below). From 0.2.3 on, the macOS app and its disk image are signed with an Apple Developer ID and notarized by Apple; the earlier previews are not. The Windows installer is not code-signed. From 0.3.1 on, a copy Homebrew installed offers newer versions in the app. Which features it offers (Stable, Beta or Experimental) is chosen on the first run and in Settings → Features; [docs/FEATURES.md](docs/FEATURES.md) lists each feature's stage.

## Install

On a Mac, from version 0.2.0 on:

```bash
brew install --cask lambda-house/tap/agent-mcr
```

- **What you need.** A Mac with Apple silicon and macOS 26 (Tahoe) or later. It also needs Claude Code, Codex or Qwen Code, installed on their own. Install Claude Code with `curl -fsSL https://claude.ai/install.sh | bash` or `brew install --cask claude-code`, Codex with `brew install --cask codex`, and Qwen Code with `brew install qwen-code`. Claude Desktop does not add the `claude` command. Agent MCR starts the agents through your login shell, so `claude`, `codex` or `qwen` must be on the PATH it sets up. With fish as your login shell, Agent MCR uses `/bin/zsh` for them, so a PATH set only in fish's configuration is not seen: set it for zsh as well.
- **The first launch.** From 0.2.3 on, macOS opens Agent MCR after its usual question about an app downloaded from the internet. A preview before 0.2.3 is not notarized, so macOS refuses to open it at first: open it once, then go to System Settings → Privacy & Security and click **Open Anyway** next to Agent MCR, and enter your login password.
- **Background processes.** Before it starts its two background processes, the app asks (see Background processes, below).
- **Upgrades.** `brew upgrade --cask agent-mcr` installs a newer preview. macOS lets a terminal replace an app only with **App Management** permission: if an upgrade fails for want of it, allow your terminal under System Settings → Privacy & Security → App Management. After the upgrade from an earlier preview to 0.2.3, the first signed version, macOS may ask whether Agent MCR may use each stored sign-in it reads (memory and Slack, if you connected them), so it may ask more than once; the earlier previews asked this after every upgrade.
- **Uninstalling.** First end your sessions and choose **Remove background items** in Settings → Harnesses → Background processes. `brew uninstall --cask agent-mcr` alone quits and removes the app, but leaves the background processes and their sessions running, and their two LaunchAgent files pointing at an app that is gone. `brew uninstall --zap --cask agent-mcr` also removes those files, your settings and session history (`~/Library/Application Support/agent-mcr`) and the app's caches; it stops the background processes without letting the agents save first. If you connected memory or Slack, disconnect them in Settings first: their sign-ins are in your Keychain, which Homebrew does not touch.
- **Versions.** The 0.x versions and those up to 202612.12.1 are previews, published as GitHub pre-releases; from 202612.13.1 on, each is a full release, marked latest. From 0.2.0 on, each lists the disk image's SHA-256 in `SHA256SUMS` (from 0.2.2 on, the Windows installer's too), and `gh attestation verify <file> --repo lambda-house/agent-mcr --signer-workflow lambda-house/agent-mcr/.github/workflows/release.yml` checks that this repository's release workflow built it.

On Windows, from version 0.2.2 on, download `Agent-MCR_<version>_x64-setup.exe` from the [releases page](https://github.com/lambda-house/agent-mcr/releases) and run it. This is a preview that has not been validated on a real Windows machine yet: the release workflow only installs and uninstalls it silently on GitHub's Windows runner.

- **What you need.** 64-bit Windows 10 (1903 or later) or Windows 11, and Claude Code, Codex or Qwen Code, installed on their own. The installer downloads Microsoft's WebView2 Runtime when Windows does not have it.
- **Where it goes.** For your user only, into `%LOCALAPPDATA%\Agent MCR`, without administrator rights. Uninstall it from Settings → Apps → Installed apps (on Windows 10, Settings → Apps → Apps & features).
- **The checksum.** Before you run it, compare its SHA-256 with the line for it in the release's `SHA256SUMS`: in PowerShell, `Get-FileHash .\Agent-MCR_<version>_x64-setup.exe` (it prints the hash in capitals). `gh attestation verify`, above, works for the installer too.
- **The first run.** The installer is not code-signed, so SmartScreen says "Windows protected your PC": choose **More info**, then **Run anyway**.

On Linux, from 202612.13.1 on, download `Agent-MCR_<version>_amd64.deb` from the [releases page](https://github.com/lambda-house/agent-mcr/releases) and install it with `sudo apt install ./Agent-MCR_<version>_amd64.deb`. This is a preview that has not been validated on a Linux desktop yet: the release workflow only installs and removes it in a clean Ubuntu 22.04 container.

- **What you need.** 64-bit (x86_64) Debian 12, Ubuntu 22.04 or later, or another distribution with apt and glibc 2.35 or later, and Claude Code, Codex or Qwen Code, installed on their own. apt brings WebKitGTK and GTK. The vault keeps its secrets in the desktop's Secret Service, such as GNOME Keyring, which must be running.
- **Upgrades and removal.** It does not update itself: install the next release's .deb the same way. `sudo apt remove agent-mcr` removes it.
- **The checksum.** `sha256sum --check --ignore-missing SHA256SUMS`, in the folder you downloaded it to, checks it. `gh attestation verify`, above, works for the .deb too.

## Releases

A release is the owner's. Pushing a tag such as `v202612.13.1` on main starts `.github/workflows/release.yml`; it checks the tag, builds the universal macOS app (Apple silicon and Intel), the Windows installer and the Linux .deb (x86_64) without any write access or certificate (the installer is installed and uninstalled silently on the Windows runner, the .deb with apt in a clean Ubuntu 22.04 container), and then waits for the owner's approval in the GitHub environment `release`. After the approval it signs the app with the Developer ID certificate and the hardened runtime, has Apple notarize the app and the disk image it makes from it (`packaging/release/sign-macos.sh`), and only then publishes the release (a full release, marked latest) with all three files and updates the cask in `lambda-house/homebrew-tap`, which stays macOS only. When any build fails, or Apple does not notarize the app, nothing is published. A pull request that touches the release workflow, `packaging/`, the version script, the Tauri configuration, the npm or Cargo manifests and lock files, `src-tauri/build.rs` or the icons runs `.github/workflows/windows-installer.yml` and `.github/workflows/linux-packages.yml`, which build and smoke-test the installer and the .deb with the same scripts (`packaging/windows/build-and-smoke.ps1`, `packaging/linux/build-and-smoke.sh`) and publish nothing. The release workflow refuses to build at all unless the environment `release` exists, has a required reviewer and accepts tags `v*` only, because GitHub would otherwise create it unprotected, and the publish job checks that again before it does anything. The Developer ID certificate, the notary key and the tap's deploy key are secrets of that environment.

The approval stops a release from a pushed tag, and only that. It does not stop a change of the workflow itself from reaching main: main takes pull requests with a green `check` only (MCR-195), but whoever can merge one, which includes a delivering lead session without a prompt, can put a `release.yml` there that publishes without the environment, and a tag on such a commit runs it; so can a version tag moved to an older commit of main whose workflow had no such check (MCR-254). Nor does it stop a program that holds the owner's GitHub token, and agents run as the owner: it can approve the waiting deployment or change the environment. Since the release is signed, the environment also holds the Developer ID certificate and the notary key. Only a job that runs in the environment gets them, so a workflow that leaves the environment out does not; an approval gives them to whatever the tagged commit's workflow does in that job, and a program that holds the owner's token can approve such a run itself.

Once, before the first release (repository admin):

1. Settings → Environments → New environment `release`. Under **Deployment protection rules**, tick **Required reviewers** and add yourself; leave **Prevent self-review** off (you push the tag and approve it); untick **Allow administrators to bypass configured protection rules**. Under **Deployment branches and tags**, choose **Selected branches and tags** and add a **tag** rule `v*`, nothing else.
2. In the same environment, add the secret `HOMEBREW_TAP_DEPLOY_KEY`: the private half of a deploy key with write access to `lambda-house/homebrew-tap`.
3. In the same environment, add the five secrets the signing needs. Without them the publish job refuses, and nothing is published.
   - `APPLE_CERTIFICATE`: the Developer ID Application certificate with its private key, exported from Keychain Access as a `.p12` and encoded with `base64 -i certificate.p12`; `APPLE_CERTIFICATE_PASSWORD`: the password of that `.p12`. Only the Account Holder of the Apple Developer team can create this certificate.
   - `APPLE_API_KEY_P8`: the text of an App Store Connect API key's `.p8` file (a team key with the Developer role; Apple lets you download it once); `APPLE_API_KEY_ID`: its key ID; `APPLE_API_ISSUER_ID`: the issuer ID shown above the list of keys.

Release numbers use `YYYYMM.DD.N`. The month and day have two digits. Start `N` at 1 each day and increment it for each additional release that day, up to 99. For example, the first release on 3 January 2027 is `202701.03.1`.

Run `scripts/release-version.sh YYYYMM.DD.N` and add a dated entry in CHANGELOG.md. Refresh the agent contract fixture with `AGENT_GOLDEN=update cargo test --manifest-path src-tauri/Cargo.toml golden`, review the generated changes for the new plugin version, and submit the changes to main. The script sets the public number in `VERSION` and the package and bundle metadata. Cargo, npm and Tauri omit a leading zero from the day in their package version. Tags, release assets, the Homebrew cask and the app use the public number. After merge, tag main with `vYYYYMM.DD.N`, push the tag, and approve the waiting deployment in the workflow run. If a build or the publish job fails, use **Re-run failed jobs**: it reuses the builds that passed. A re-run of the publish job that finds the release already published signs nothing again: it checks that this workflow attested the published files at the tag's commit and goes on to the cask. The builds are kept for 7 days (`retention-days` in the workflow): an approval or a re-run later than that finds nothing to publish and fails, and then only **Re-run all jobs** builds it again.

To try the signing on your own Mac, with the certificate in your login keychain: store the notary key once with `xcrun notarytool store-credentials agent-mcr --key <file.p8> --key-id <key ID> --issuer <issuer ID>`, then run `SIGN_IDENTITY="Developer ID Application: <name> (<team>)" NOTARY_PROFILE=agent-mcr packaging/release/sign-macos.sh "<path>/Agent MCR.app" <its version> <out folder>`. It works on a copy of the app, and it passes only when codesign finds the app and the disk image notarized and Gatekeeper accepts both. It publishes nothing.

## Build and run

Needs Node.js and Rust.

On macOS, install the Xcode command-line tools:

```bash
npm ci
npm run tauri dev        # development
npm run build:app        # src-tauri/target/release/bundle/macos/Agent MCR.app
npm test                 # frontend tests
cd src-tauri && cargo test
```

On Windows 10 1903+ or Windows 11 (x86_64), install the Microsoft C++ build tools, Rust's MSVC toolchain and WebView2 Runtime. In PowerShell, from the repository root:

```powershell
npm ci
npm run tauri dev
npm run build:win       # per-user NSIS installer under src-tauri/target/release/bundle/nsis
npm test
cd src-tauri
cargo test
```

The Windows installer is unsigned; SmartScreen may warn. Its WebView2 bootstrapper downloads the runtime when needed.

The app opens on **Sessions**. Reading transcripts is switched on in the app, after a native confirmation.

## Background processes

Hosted agents keep running when the app quits, because they don't run inside it. Two processes of the same binary do that work: the **runner** holds the terminals, the **harness service** tracks sessions and gives agents their tools. macOS starts them through two files in `~/Library/LaunchAgents` (`cc.lambdahouse.agent-mcr.runner.plist` and `…harness.plist`). They listen on sockets private to your user, never on the network, and exit ten minutes after the last session ends.

- The app asks before it installs or starts them. Nothing else can: an outside supervisor is refused until you have allowed them.
- **Settings → Harnesses** has **Background processes**: what runs, since when, from which files.
- **Stop everything** there ends every session and both processes. They stay off until you allow them again.
- Quit (menu or Cmd-Q) tells you how many sessions keep running and offers to stop them. Quitting from the Dock doesn't ask.

To uninstall: **Remove background items** in the same panel, or from a terminal

```bash
'/Applications/Agent MCR.app/Contents/MacOS/agent-mcr' --stop-background --uninstall
```

then move the app to the Trash. Session history and settings stay in `~/Library/Application Support/agent-mcr`; delete that folder to remove them too. Installed with Homebrew, first remove the background items here, then `brew uninstall --cask agent-mcr`; `brew uninstall --zap --cask agent-mcr` also deletes the settings and session history.

## Supervising from an outside agent

Give one Claude Code session outside the app the supervisor tools (the **Supervisor** button in the Live view copies this command with the right path):

```bash
claude mcp add --scope user agent-mcr-supervisor -- '/path/to/Agent MCR.app/Contents/MacOS/agent-mcr' --supervise
```

Then tick **outside agents** at the bottom of the Live view and confirm the dialog. Without it, only the Supervisor session inside the app has these tools.

It then has `session_create` (with `resume` for an earlier session), `session_resumable`, `session_list`, `task_assign`, `task_wait`, `terminal_read`, `attention_list` and the rest. The app doesn't have to be open: the tools start the harness service themselves.

To move a session you run in another terminal into the harness, close it there, then resume it from the Live view or with `session_create(resume: <id>)`.

## What is protected, and what is not

Every agent runs as your OS user. The harness limits what an agent can do through the harness; it can't wall one of your programs off from another.

- Terminals (`runner.sock`) take requests only from Agent MCR itself: the app and its harness service. Any other program, and anything started inside a hosted session, is refused. So is every other user.
- Starting, restarting and listing sessions (`harness.sock`) is the app's. A hosted session has the `mcr` tools and nothing else. A hook report counts for the session its process runs in, whatever it claims.
- The supervisor tools belong to the Supervisor session. Agents outside the app get them only while **outside agents** is ticked. A program that a hosted agent starts and detaches from its session looks like an outside one, so leave the box off while agents work in folders you don't trust.
- The Supervisor asks you before it types into a terminal (`terminal_write`), and it can't give a shell a task: both would run a command nobody approved. For the same reason a task can't start with `!`, `#` or `/`.
- These checks stop a plain command from reaching the sockets. They don't stop a program written to get around them, because it runs as you. A shell command you approve in one agent can still do whatever you can, including to other sessions.
- On macOS the two LaunchAgents (`~/Library/LaunchAgents/cc.lambdahouse.agent-mcr.runner.plist` and `.harness.plist`) do not start at login and remain after deleting the app. Remove them by hand. On Windows, the app starts detached background processes instead.
- A link inside an opened folder that points out of it is followed only to Markdown files and images.

## Where data lives

The config directory is `~/Library/Application Support/agent-mcr/` on macOS and `%LOCALAPPDATA%\agent-mcr\` on Windows. It holds:

- `access.json`: what you've allowed
- `sessions/index.sqlite`: the transcript index, which contains private transcript content
- `read-state/`: the "changed since you read it" copies of agent documents
- `analysis/mcp.sock`: the analysis MCP socket, while it's switched on
- `runner.sock`, `harness.sock` and their logs: the two background units that host terminals and track sessions
- `harness-state.json`: session states and tasks; `claude-hooks.json`: the hooks passed to hosted Claude sessions

Browser-side settings are stored per app.

## Analysis MCP

A local agent can query the session index read-only. See [docs/SESSION_ANALYSIS_MCP.md](docs/SESSION_ANALYSIS_MCP.md).
