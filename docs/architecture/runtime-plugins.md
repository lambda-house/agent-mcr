# Runtime UI Plugins & Hot Reload (`MCR-596`)

UI plugins load from `<config_dir>/plugins/<id>/` without rebuilding the app.

## Consent

A plugin runs in the window with **full app and Tauri IPC access**: no sandbox, nothing limits its code. So:

- The feature `runtime-plugins` (Experimental) is off by default. Off, no plugin is read, approved or runs.
- Each plugin needs the person's approval in a native dialog opened from Rust (`ui_plugin_approve`); the page never grants it. Rust builds the question from what it reads, and reads again after it.
- An approval is the SHA-256 of the id and exact file bytes, in `ui-plugin-approvals.json`. Any change needs a new one; an open window runs the approved version meanwhile. An unreadable file approves nothing and is never written over.
- **Rust keeps unapproved code from the page**: `ui_plugin_read` returns code only for the approved digest of the same read. Importing runs a module's top level, so `defaultDisabled` protects nothing.
- `ui_plugin_revoke` unloads it in every window. Its timers may stay until the window reloads.
- Linking a source lets the service run its build; approving a plugin allows no build. The result is approved only for a **trusted** link (MCR-685).
- **Trust** is per link, off by default, granted only in the native dialog of `ui_plugin_trust`; no service op or agent tool grants it. The approval entry holds the whole link (id, folders, command): any difference, unlinking or revoking ends it.
- **Only that build's output**: every build gets `plugins/.build-*` (0700) as `TMPDIR`, a trusted one for its output too: the service publishes and approves the bytes it reads there. Never the shared temporary folder: a sandboxed Codex may write it (MCR-243), and npm loads code from it. What else writes the plugins folder waits. What the build reads is trusted: source, working folder, packages.
- Window and service change approvals and links under `ui-plugin-approvals.lock`.
- No wall: any program of the same user outside a sandbox, an approved plugin included, can write these files and `.build-*`.

## Plugin Layout & Manifest

`<plugins>/<id>/` holds `manifest.json` (`{ id, name, version, hostApi, dev, description?, defaultDisabled? }`; `id` is the folder's name, `hostApi` is `"0"`), `index.js` (one ES module exporting `plugin` or default, made with `createPlugin`) and optional `style.css`, in `<head>` while the plugin is on.

## Shared Modules & `@agent-mcr/host` v0

- `initPluginHost()` (`src/plugins/host.ts`) sets `globalThis.__MCR_HOST__` before plugins load.
- The import map in `index.html` maps the 9 allowed specifiers to `public/plugin-shims/`; modules load from Blob URLs. WebView2: untested.
- `@agent-mcr/host` (`HOST_API_VERSION = "0"`) is **unstable** and holds only what `spatial-grid` imports.

## Loader, Watcher & Failure Rules

- **Path containment (`ui_plugins.rs`)**: rejects invalid ids, files >10 MiB, and symlinks that lead out of the plugin's folder.
- **Hot reload (`UiPluginWatcher`)**: watches `<config_dir>/plugins`, debounces 300 ms per id and emits `ui-plugin-changed`. `RuntimePluginManager` swaps once the files are approved; `dev` is only a label.
- **Errors**: a load or setup error rolls back what was registered, shows in Settings → Plugins, and leaves other plugins running. Ids of built-in or `required` plugins are refused.
- **A crash** in what a plugin draws, its palette hooks or session enrichers unloads the plugin (`src/plugins/contain.ts`); the window goes on (without an app wrapper: the full UI); it shows as a load error. The same files run again only on "Try again" or in a new window. Not contained: an endless loop, styles, a label that is no text.
- **No React Fast Refresh**: a swap remounts the plugin. `usePluginState` keeps view state (cleared on disable/removal; guard first-mount actions there); `useHostedSessions()` is the shared session poll (`null` before the first read: prune only when non-null).

## Authoring

`PLUGIN_GUIDE` in `harness.rs` (guide topic `plugins`) says how. `npm run plugin:build <name>` writes to the plugins folder or `MCR_PLUGINS_DIR`.

## Linked Plugin Sources (`MCR-610`)

- **Config (`src-tauri/src/plugin_links.rs`)**: `plugin-links.json` in `<config_dir>`; app-only (`plugin_links` / `plugin_links_rebuild`), never exposed to MCP/agent tools.
- **Service**: `PluginLinkManager` runs in `--harness` and keeps it alive while links exist only with background consent. Builds run in a process group/job killed on exit, timeout, unlink, edit, or `Drop`.
- **A source folder may never answer** (a share that went away), and the service must still start, serve and stop. Its check, walk and watcher run outside the state lock. Status says when edits are not watched, and warns after 2 s (folder) or 10 s (watcher). Builds wait only for the folder.
- **An event is no edit**: macOS replays old ones. It asks for a walk, made every 10 s too; a build is due when files differ from what the last build found. After a build only contents count.
- **Limits**: what hangs keeps its thread until it answers. Over 20,000 files only events count.
