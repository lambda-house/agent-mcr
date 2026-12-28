# Backend

## Backend (src-tauri/)

### What it does

- `main.rs` holds the Tauri commands, the allowlist of paths, the `localfile://` protocol for a document's images, and the navigation guard. `agent.rs` finds and watches the agents' own documents.
- Native dialogs open from Rust. The JavaScript dialog and opener plugins aren't exposed to the page, so it can't answer a dialog or open anything past the checks.

### The allowlist (`Access`, `AccessState`)

- Paths are granted only from Rust, on a user action: the folder picker (`pick_directory`), a link confirmed in a native dialog (`follow_local_link`) and an opened memory. Never grant a path because the page names it: a script injected into a document could then read anything.
- Nothing is granted for a dropped file, a path on the command line or a file the system hands over.
- Every command resolves its path to a `Target` (as named, and as it really is) and asks `check(target, Use)`. A path with `..` counts only as its real location.
- A symlink inside an opened folder may open only Markdown or an image outside it (`Use::fits_target`). Other text files are refused, as a config file with a token is text too: a cloned repository's `notes.md` may point at one.
- Session memory opens under two consents, the Sessions workspace's and its own. Only a Markdown file that the memory catalog in Rust lists is granted, never a database or a log behind generated text.

### The agent workspace

- It is on only after a native dialog (`enable_agent_workspace`), and off from **Settings → Session access**.
- While on, the agents' own documents count as opened: Markdown in fixed places under `~/.claude`, `~/.codex`, `~/.gemini` and `~/.qwen` (`agent::is_agent_document`). Extend `classify_rel` and its test together.
- In a folder where a session works, only what `agent::is_project_agent_file` names counts, never the folder's other Markdown, its listing or its images.
- Those folders are found in Rust at every scan and not saved (`session_folders`). The home folder and all above it are left out: a search there reads too much. The scan asks only a harness service that already runs: listing documents must not start one.
- A scan under way when the workspace goes off changes nothing after it. `arm_watch` arms the watch only while the workspace is on, under the watch's lock, and the off switch turns it off before it empties that slot. The page drops the answer of a scan that began before a Stop ended (`stops` in `src/agents.ts`).

### Files and links

- A save replaces the file atomically and keeps its encoding; one in an unknown encoding is refused, as it was decoded with losses (`encode_text`, `atomic_write`).
- The window never leaves the app's own pages (`navigation_guard`). Links go through `open_external` (web and mail only) or `follow_local_link`.
- Images from the web load only when the setting or the document's **Load images** allows it. The CSP lets them through, so the page's placeholder (`span.remote-image`) is what holds them back.
- The app's other requests: Homebrew's update check ([consent.md](consent.md)) and a Git fetch of a Work unit's base branch, on the operator's click only: Continue, Check again, Check project, start (MCR-794). Never in the checkout, whose config can name commands. Others need the owner (MCR-24).
