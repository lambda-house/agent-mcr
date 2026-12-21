# Runtime UI Plugins & Hot Reload (`MCR-596`)

External UI plugins load from `<config_dir>/plugins/<id>/` (`~/Library/Application Support/agent-mcr/plugins/<id>/` on macOS, `~/.config/agent-mcr/plugins/<id>/` on Linux, `%LOCALAPPDATA%\agent-mcr\plugins\<id>\` on Windows) without rebuilding the app.

## Consent

A plugin runs in the window with **full app and Tauri IPC access**: no sandbox, nothing limits its code. So:

- The feature `runtime-plugins` (Experimental) is off by default. Off, no plugin is read or runs, and running ones are unloaded.
- Each plugin needs the person's approval in a native dialog opened from Rust (`ui_plugin_approve`); the page never grants it. The question is built from what Rust reads, the plugin's own words cut and cleaned, and the files are read again after the answer.
- An approval is the SHA-256 of the id and exact file bytes, in `ui-plugin-approvals.json`. Any change, a rebuild too, needs a new one; an open window runs the approved version meanwhile. An unreadable file approves nothing and is never written over.
- **Rust keeps unapproved code from the page**: `ui_plugin_read` returns code only for the approved digest of the same read. Importing runs a module's top level, so `defaultDisabled` is no protection.
- `ui_plugin_revoke` unloads it in every window. Code that already ran may leave timers or listeners until the window reloads.
- Linking a source lets the service run its build; it never approves the result, and approving a plugin allows no build.
- No wall: any program of the same user, an approved plugin included, can write these files.

## Plugin Layout & Manifest

Each plugin folder `<plugins>/<id>/` (`id`: 1–64 chars `[a-z0-9][a-z0-9_-]*`) contains:

- `manifest.json`: `{ id, name, version, hostApi, dev, description?, defaultDisabled? }`. `manifest.id` must match the folder name and `hostApi` must match `"0"`.
- `index.js`: one ES module exporting `plugin` or default made with `createPlugin(...)`.
- `style.css` (optional): injected into `<head>` as `<style data-mcr-plugin="<id>">` on activation and removed on deactivation/unload.

## Shared Modules & `@agent-mcr/host` v0

- `initPluginHost()` (`src/plugins/host.ts`) sets `globalThis.__MCR_HOST__` before plugins load.
- The static import map in `index.html` maps the 9 allowed bare specifiers to shims in `public/plugin-shims/`; modules load from Blob URLs (CSP `blob:`). Windows / WebView2 is untested.
- `@agent-mcr/host` (`HOST_API_VERSION = "0"`) is **unstable** and holds only what `rex-mode` imports.

## Loader, Watcher & Failure Rules

- **Path containment (`src-tauri/src/ui_plugins.rs`)**: rejects invalid IDs, `manifest.id` mismatches, files >10 MiB, and symlinks resolving outside the plugin's dir or `<config_dir>/plugins`.
- **Hot reload (`UiPluginWatcher`)**: watches `<config_dir>/plugins`, debounces 300 ms per id and emits `ui-plugin-changed`. `RuntimePluginManager` reads the plugin again and swaps once its files are approved; `dev` is only a label.
- **Cleanup & errors**: `setup(api)` may return a cleanup function for disable/swap/`unregister`. Load/setup errors remove `<style>`, roll back partial registrations, surface in Settings → Plugins, and leave other plugins running. Collisions with built-in (`src/plugins/*/`) or `required` IDs are refused.
- **No React Fast Refresh**: Swaps remount the plugin tree. Keep view state in `usePluginState(pluginId, key, initial)` (cleared on disable/removal; guard first-mount actions there). `useHostedSessions()` is the shared live-session poll (`null` before first read, kept across swaps; prune only when non-null).

## Authoring & Dev Workflow

1. Create `plugins/<name>/` with `manifest.json`, `index.ts(x)`, and optional CSS.
2. `npm run plugin:build <name>` (or `plugin:dev` to watch) writes it atomically into `<config_dir>/plugins/<id>/`; or link the source in Settings → Plugins.
3. Turn the feature on and approve the build in Settings → Plugins, again after each rebuild.
4. Agents: guide `plugins`, `ui_plugins` (MCR-597).

## Linked Plugin Sources (`MCR-610`)

- **Config (`src-tauri/src/plugin_links.rs`)**: `plugin-links.json` in `<config_dir>`; app-only (`plugin_links` / `plugin_links_rebuild`), never exposed to MCP/agent tools.
- **Service**: `PluginLinkManager` runs in `--harness` and keeps it alive while links exist only with background consent. Builds run in a process group/job killed on exit, timeout, unlink, edit, or `Drop`.
- **A source folder may never answer** (a share that went away), and the service must still start, serve and stop. Each folder has its own check, walk and watcher outside the state lock. An answer on `harness.sock` does not mean that edits are watched: status says when they are not, and warns after 2 s for a folder, 10 s for a watcher. Builds wait only for the folder.
- **An event is no edit**: macOS replays old ones. It asks for a walk, made every 10 s too; a build is due when files differ from what the last build found. After a build only contents count.
- **Limits**: what hangs keeps its thread until the share answers. Above 20,000 files only events count.
