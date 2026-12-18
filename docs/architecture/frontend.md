# Frontend

## What it does

- React 19 and TypeScript in `src/`. `App.tsx` assembles the window from plugins: the reader's, the journal's, Agent MCR's own (`documents.tsx`), and those in `src/plugins`. It draws the workbench's `Workbench`; the rest of `App.tsx` is the Tauri side.
- A window has one surface. The main window is Sessions (Live, Past, Units, Integrations and the plugins' tabs). A memory reader window is the Documents surface with one document, no list and no scans.
- Live, its layout and the cockpit: [sessions-workspace.md](sessions-workspace.md), [cockpit.md](cockpit.md). The terminal pane: [tools.md](tools.md).

## Frontend (src/)

The alias `@/*` is `src/*`, set in both `tsconfig.json` and `vite.config.ts`.

### Stores

- `reader.ts` must not import anything that imports the app store, and `store/index.ts` imports `reader.ts` first. At the first run the reader takes tabs, zoom and settings out of `mdviewer-storage`, before the app store rewrites that key.
- The main window opens no document, so `keepTabs` (`readerTabs.ts`) takes the saved tabs out of the store and writes them back as they were read. They wait there for a build that shows documents again, and no command can act on a document nobody sees.
- Unsaved edits never outlive the app: tabs are saved with `isDirty: false`, and documents and editor states are in memory only.
- Look up Tauri functions when they are called, not when a module loads (`readerHost.ts`, `agents.ts`): tests replace that module with only what they use.
- `sessionsLayout.ts`: a saved layout that can't be drawn (`isPanesLayout`), or that holds a pane its view doesn't draw (`fitsView`), becomes the view's default, and `setLayout` takes neither.
- Panels of one kind read one state, once for all panes and only while one is on screen (`sharedPoll`). An answer asked for before a change must not undo the change's answer; `memoryConnection.ts` has the same rule.

### Live's panes

- A session opens in the chosen pane if that can take one, else in the first that can, else in a new one; never in the list or a panel (`utils/paneLayout.ts`).
- A terminal is mounted only while its pane is visible, has a size and Live is shown (MCR-139, MCR-140). A hidden one detaches from the runner, so that no terminal works unseen; its screen goes to `TerminalPane`'s `keep`.
- A session's pane is kept alive: splitting, swapping or closing other panes moves its terminal and never remounts it. Give the pane's root no `key`, because a changing one would remount it.
- Live and the Journal stay mounted (`keepMounted: 'always'`); Units stays mounted after its first visit to keep a draft until the feature is switched off or the window closes. Other built-in views mount only while shown.

### The Conversation view (MCR-500)

`LiveConversation.tsx` reads a session's transcript over its terminal; `ConversationComposer.tsx` is a draft beside it.

- The terminal is the default and the truth. Behind the reader it keeps its size and its output, and is inert. Attention and waiting state come only from the harness: a prompt that exists only in the terminal can be absent from the transcript. A prompt or an unsent line shows the terminal, also while a first read is pending.
- Each page is checked against the hosted id, provider, conversation id and revision. A changed binding, a foreign marker, a lost grant or a failed read removes the feed and closes the editor; a document that was hidden needs a fresh check.
- The editor never writes to the terminal, adds Enter, retries, or clears its text. The operator copies the draft and pastes it. Direct sending was rejected: even a fresh idle hook can't rule out a prompt that only the terminal shows or one that appears before the write, and `terminal_input` has no atomic check for it.
- Drafts are in the workspace's memory only, by hosted id, provider and conversation id. They never enter the harness or the hold notices, and closing the workspace loses them. Switching the view's Beta flag off keeps them, and the pane says so.
- Never infer a successful exit from a preview or an arbitrary reply. A failure stays visible when its call is collapsed or on an earlier page.

**What a message may put into the page** (MCR-506). Raw HTML is off; media, controls and every class, id or data attribute that its text sets are removed.

- A link has no `href`: the navigation guard allows the app's own addresses, so with one the web view could navigate, preview or drag. Only an address that parses as `http`, `https` or `mailto` becomes a link. Its title is the parsed address, never the Markdown's title, and a click opens exactly that.
- Bare text that only looks like a host (`README.md`) stays text.
- In a message the service cut, the last line is plain text and only links that someone wrote stay links: what is gone can change where a bare address ends or whose issue `#88` is.
- Known limit: in a cut message, a written link that goes over the line break before the last line, or stands in a table header whose separator row is cut, can open another address than in the whole message.
- No label shows who wrote a message (MCR-507): the person's own have a background, and hidden text names the speaker to a screen reader.

### Agent documents and the Memory pane

`SessionDocuments.tsx` shows the documents of a session's folder, then the agents' own; `documentsOf` (`utils/sessionDocs.ts`) chooses them. Its ids are still `documents` (the SDK's `toggleDocuments`, the saved `hs-side`). The `agent-docs` pane (`AgentPane` of `packages/agents`) belongs to the Documents surface, so no window shows it now.

- Everything comes from the backend's one scan (`agent.rs`), so this pane adds nothing to the allowlist.
- A file from the agents' folders belongs to a session's folder only by the `folder` the backend names, never by where it lies: a session inside `~/.claude` must not list other projects' memory.
- Nothing about a folder above is listed, except a memory whose `sharedWith` names this folder. That is the backend's word only.
- A memory whose project is unknown (`folder` null) is shown nowhere. In the home folder or above it, only what is about that very folder is listed, because every project lies below it.
- A link opens only another document of the same list. The window never navigates.
- Reading is turned off in one place, `AgentDocumentsAccess.tsx` in Settings. It is the grant's only off switch: keep it.
- The copy from the last read goes through `noteLinks` like the note itself, or every `[[name]]` would be marked as changed. Keep one `changes` host while the same note is open: the reader takes a new one for leaving the document.
- `memoryType` and `sharedWith` are typed in the app (`SessionDoc`) until `AgentEntry` in `packages/agents` has them (upstream first).

**Shared memory** (MCR-462, `share_memory`). Claude Code keeps one memory for a git repository, so a session in a work tree or a subfolder reads the main work tree's.

- `repo_root` tells the main work tree from `.git` alone. It runs no git process, lists no folder and grants nothing. It asks nothing outside the resolved home folder or in a folder macOS guards (`guarded`), and follows no link below home (`no_links`), so a session there lists no shared memory.
- Known limit: a hand-written `.git` file can list the notes of another repository of the same person below the home folder. It opens no file outside the scan, and these checks are no wall between one person's programs.
- Known limit: on Windows `small_text` opens without the flags that refuse a link or a pipe put there between its two checks.
- Only Claude Code's memories are shared: how Qwen Code names a work tree's is not known.

**Facts.** Claude Code keeps `MEMORY.md` (the index each session gets) and one note a fact in `~/.claude/projects/<encoded path>/memory`. A note's frontmatter has `name`, `description` and, under `metadata`, `type` and `originSessionId`; earlier notes have `type` at the top level. Qwen Code keeps the same shape in `~/.qwen/projects`. This is neither the journal's "User memories" (`session_memory.rs`) nor the memory service (`memory.rs`).

### Commands, settings and the window's top row

- `buildMenu` (`utils/commands.ts`) is the one list of commands: the menu, the native menu, the palette and the keys all read it, so a new command or shortcut goes only there. `run` must be safe when `enabled` is false, because shortcuts don't check it.
- A native menu event looks at `enabled`, not at the surface. So a command on documents (`onDocuments`), Back/Forward and the zoom's fallback also say `enabled` false and do nothing where no document is shown.
- The palette works in Sessions only. `TerminalPane` lets its key through to the app (`isPaletteKey`).
- A new setting goes into its owner's tab: the workbench's, the reader's, the journal's, a plugin's, or Agent MCR's (`SettingsTabs.tsx`). `withSettingsSection` adds a section to a shared package's tab without changing `packages/`.
- On macOS the main window's top bar is its title bar (MCR-138). `tauri.macos.conf.json` replaces the window list of `tauri.conf.json` whole, so change both. Its `trafficLightPosition` is what the sizes in the workbench's `titleBar.ts` are measured for (MCR-145). What goes into the bar is `NO_DRAG`, so only its empty space drags the window.
- Memory's status has one source, `memoryConnection.ts`, for Settings and the Live list's card ([memory.md](memory.md)). The card shows only while memory is on, or a sign-in lapsed or is under way (MCR-246). A service of an earlier build, whose status has no `on`, gets neither the switch nor Connect.

### Controls and styles

- A button that answers or submits is a form button: primary for what goes ahead, secondary for the rest, destructive for a final refusal. A pane's tools and navigation are ghost buttons.
- App CSS never targets `ui-*` classes: a control that needs another look gets a prop in `packages/ui`. An element rule that could reach a shared control skips it without changing its weight: `.session-cockpit button:where(:not([class^="ui-"],[class*=" ui-"]))`.
- Menus render in place, so a descendant rule over a menu's owner reaches its items: use a child combinator (`.hs-actions > button`) or the same exclusion.
- The order of the stylesheets in `main.tsx` matters: tokens, `ui.css` (its base look is in `@layer base`, so every other rule wins), the workbench's, the reader's, the agent documents', then `index.css`. `journal.css` loads where `SessionWorkspace` imports it, before `sessions.css`.
- Each colour is a variable: a shared one from the tokens, or a feature's own from its `:root` block (the top of `index.css` or `reader.css`).

## Shared packages (`packages/`)

`packages/` is a squashed `git subtree` of `lambda-house/mdviewer-mj`'s, shared with MDViewer. The layers, rules and sync commands are in `packages/README.md`; the plan is the shared UI spec, `20261122_ui-concept.md` in mdviewer-mj.

- Never change `packages/` here first: change mdviewer-mj and merge with `git subtree merge --squash`. A change that had to be made here goes back as a patch before anything else touches that package.
- Shared code imports nothing from the app: no `src/`, `@/`, `@tauri-apps/*` or app store. It gets what it needs through host interfaces (`readerHost.ts`, `agents.ts`, `journal.ts`).
- Harness features (Live, Reports, Slack, the cockpit) stay in `src/`, and the MDViewer features removed here never go into `packages/`.
- A pane whose content is expensive to make again (terminal, editor, rendered document) is `keepAlive`.
- Markdown (`packages/reader/src/markdown.ts`): `html: false`, and every custom renderer rule escapes what it emits with `escapeHtml`. Mermaid's `secure` list keeps a diagram from setting `themeCSS` or fonts, because a `url()` there would fetch without the "Load images" consent.
- Find's highlights are changed in place: WebKitGTK doesn't repaint replaced ones (`FindBar.tsx`).
- `closeGroup` refuses to close the only copy of unsaved changes.
