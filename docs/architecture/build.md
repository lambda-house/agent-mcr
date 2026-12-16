# Build

## Build Commands

```bash
npm install              # Install dependencies
npm run dev              # Start Vite dev server (port 1420)
npm run tauri dev        # Run full Tauri desktop app in dev mode
npm run build            # TypeScript check (app, then packages/) + Vite build
npm test                 # Frontend unit tests (Vitest)
npm run build:app        # Build Agent MCR.app (release, ad-hoc signed)
npm run build:win        # Build a per-user Windows NSIS installer
scripts/rebuild.sh       # macOS: pull main, build the app, restart the harness service, relaunch the window
scripts/release-version.sh 202612.12.1  # set the release and package versions
```

The gate and the Windows compile gate are in `CLAUDE.md`. Windows needs the MSVC Rust toolchain, C++ build tools and WebView2. CI (`ci.yml`) runs the checks on Linux and Windows; cross-compiling from macOS runs no Windows tests. There is no linter for the frontend.

### `scripts/rebuild.sh` (MCR-252)

- It is for a checkout whose build tree the app runs from, because the LaunchAgents point into its bundle (`MCR_CLONE` names another). It refuses off main, with local changes, or when the installed units run another copy of the app.
- It leaves the runner alone, so hosted sessions survive, and says when the runner's own code changed since the last build (`runner_files`: add a file there when the runner comes to depend on it).
- Only `--runner` restarts the runner, which ends every session: after a typed confirmation, never from a terminal the app hosts. The build and each restart are the owner's to start.

### Profiling build (MCR-155)

The cargo feature `profiling` puts Tauri's `devtools` (the Web Inspector) into a release build, for the bench (MCR-331). It is never a default, never set on the `tauri` dependency, and named by no release job or build script. Build it with `npm run tauri -- build --bundles app --features profiling` into the bench's own demo build, never the installed app.

## Releases (MCR-251)

A tag `vYYYYMM.DD.N` runs `.github/workflows/release.yml`; no branch push or pull request does. A release is the owner's word. `check` refuses a tag that isn't on main or whose version the tree doesn't carry, the three `build` jobs make the files, and `publish` signs and publishes. The comments in the workflow and in `packaging/` say how.

### What the approval is, and is not

- `publish` runs in the GitHub environment `release` and waits for the owner's approval. That stops a release from a pushed tag, and only that: do not describe it as more.
- It doesn't stop a change of the workflow from reaching main: main takes pull requests with a green `check` only (MCR-195), but a delivering lead merges them without a prompt (MCR-143). A `release.yml` without the environment can land there, and a version tag can be moved to an older commit (MCR-254).
- It doesn't stop a program that holds the owner's GitHub token, as agents run as the owner: such a program can approve the deployment or change the environment. An approval gives the secrets to whatever the tagged commit's workflow does in that job, so it could take the signing identity too.
- A job outside the environment gets none of its secrets, so a workflow that leaves the environment out can't sign.

### Rules for the workflow

- `check-environment.sh` runs before anything is built and again as `publish`'s first step. GitHub creates a missing environment without protection, and a re-run of `publish` alone keeps `check`'s earlier result.
- The build jobs run third-party code (npm, cargo), so they get `contents: read` only: no certificate, secret, OIDC token or cache. Only `publish` signs, where no third-party code runs. That is why Tauri's own signing isn't used.
- Pin each action by its full commit SHA and set `persist-credentials: false` on each checkout. Give each secret to the one step that uses it.
- Use the standard runners only; the larger ones are billed.
- `publish` needs all three builds. Each artifact must hold exactly its file and `SHA256SUMS`, with the checksum that its build job gave as an output, so a file that another job put in its place is refused. That shows which job made the file, not that the job was honest.
- A signature holds its time, so a second signing makes another disk image. A re-run that finds the release signs nothing and goes on to the tap, but only when the release holds exactly the files this workflow attested at this tag's commit. A draft is a publish step that did not finish, and it stops the job.
- Artifacts are kept 7 days. A later approval fails; run all jobs again.
- A tag without its section in `CHANGELOG.md` is refused (`changelog-section.sh`).
- The cask removes the LaunchAgents under `zap` only. Homebrew runs `uninstall` directives at `brew upgrade` too, and removing the runner there would end every hosted session. `update-tap.sh` never takes the tap back to an older version.

### The packages

- One script builds and checks the package of each system, so a release runs what a pull request already ran: `packaging/windows/build-and-smoke.ps1` and `packaging/linux/build-and-smoke.sh`. `windows-installer.yml` and `linux-packages.yml` run them on pull requests that touch what decides a package; add a new such file to both lists.
- Those two workflows run on `pull_request`, never `pull_request_target`, with no secret and no environment, and publish nothing.
- The Windows script is PowerShell, because a Windows checkout may give a `.sh` file CRLF endings. It refuses to run where Agent MCR is installed, because its uninstall would remove that.
- macOS gets one universal app (Apple silicon and Intel) for macOS 26 or later. The Windows installer is per user and unsigned: there is no certificate (MCR-278). The Linux package is for x86_64, built on Ubuntu 22.04 for its old glibc (2.35).
- Linux gets a .deb and no AppImage. The runner and the service know the app by its program path (`peer.rs`), and an AppImage runs from a new path at each start, so its own units would refuse it. Tauri's AppImage bundling also runs linuxdeploy from unpinned builds.
- After apt replaced the file, Linux names a running program `/usr/bin/agent-mcr (deleted)`. Ask for this program's path through `peer::current_exe`, never `std::env::current_exe`.

## Signing (MCR-9)

The published app and disk image are signed with the Developer ID, use the hardened runtime, and are notarized and stapled, so both open on a Mac that is offline. `packaging/release/sign-macos.sh` does it, also on the owner's Mac with a stored profile (`NOTARY_PROFILE`); it publishes nothing.

- `tauri.conf.json` keeps `signingIdentity: "-"`: every build stays ad-hoc signed and needs no certificate.
- No entitlements. The ad-hoc builds already ran under the hardened runtime without any; the web view's JIT runs in WebKit's processes, and the runtime doesn't restrict a child process such as an agent.
- The app holds one binary, which one `codesign` call signs. A helper or framework would need its own signature first; the script refuses other code in the bundle.
- The script passes only when codesign's notarization check holds and `spctl` answers `source=Notarized Developer ID`. Only where `spctl --status` says `assessments disabled` does codesign's check stand alone.
- `notarytool submit --wait` exits 0 for a refusal, so the script asks for the status itself. A team's first submissions can take hours.
- The certificate goes into a keychain of the job's own. If that can't be removed, the job fails before the attestation, the release and the tap.
- `peer.rs` knows a caller by its program path, which a signature doesn't change.
- An agent that asks for the microphone, the camera or Apple Events is answered for Agent MCR, the responsible process, which declares none of them.
- Not checked: that the Keychain stops asking after an upgrade between two signed versions (MCR-257).
