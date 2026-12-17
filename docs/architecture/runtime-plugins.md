# Runtime UI Plugins & Hot Reload (`MCR-596`)

External UI plugins load from `<config_dir>/plugins/<id>/` (`~/Library/Application Support/agent-mcr/plugins/<id>/` on macOS, `~/.config/agent-mcr/plugins/<id>/` on Linux, `%LOCALAPPDATA%\agent-mcr\plugins\<id>\` on Windows) without rebuilding the app.

## Spike

Tested live on macOS 26.2 (WKWebView) with an isolated home, app id, and `--runner`/`--harness`:

1. **Bare imports via static import map + Blob URL** worked in `tauri dev` and `custom-protocol` under production CSP (`script-src 'self' 'wasm-unsafe-eval' blob:`): React hooks ran with no invalid-hook errors or CSP violations (`mcrplugin://` unneeded).
2. **Hot swap + terminal reattach**: editing `index.js` triggered `UiPluginWatcher` (300 ms debounce) -> `ui-plugin-changed` -> `unregister` + Blob re-import + `register`; `<TerminalPane>` kept its live shell and scrollback.
3. **Gap**: Windows / WebView2 is untested.

## Plugin Layout & Manifest

Each plugin folder `<plugins>/<id>/` (`id`: 1–64 chars `[a-z0-9][a-z0-9_-]*`) contains:

- `manifest.json`: `{ id, name, version, hostApi, dev, description?, defaultDisabled? }`. `manifest.id` must match the folder name and `hostApi` must match `"0"`.
- `index.js`: one ES module exporting `plugin` or default made with `createPlugin(...)`.
- `style.css` (optional): injected into `<head>` as `<style data-mcr-plugin="<id>">` on activation and removed on deactivation/unload.

## Shared Modules & `@agent-mcr/host` v0

- The host populates `globalThis.__MCR_HOST__` (`initPluginHost()` in `src/plugins/host.ts`) before rendering or loading external plugins.
- `index.html` declares a static `<script type="importmap">` mapping the 9 allowed bare specifiers (`react`, `react/jsx-runtime`, `react-dom`, `react-dom/client`, `@lambda-house/workbench`, `@lambda-house/ui`, `@lambda-house/journal`, `lucide-react`, `@agent-mcr/host`) to shim modules under `public/plugin-shims/`.
- `@agent-mcr/host` (`HOST_API_VERSION = "0"`) is **unstable** and intentionally scoped to what `rex-mode` imports. No other host internals are exposed.

## Loader, Watcher & Failure Rules

- **Path containment (`src-tauri/src/ui_plugins.rs`)**: `ui_plugins_list` and `ui_plugin_read` reject invalid IDs, `manifest.id` mismatches, files >10 MiB, and symlinks resolving outside the plugin's dir or `<config_dir>/plugins`.
- **Hot reload (`UiPluginWatcher`)**: Recursively watches `<config_dir>/plugins` with `notify`, ignores metadata-only and hidden/`.tmp` writes, debounces 300 ms per id, and emits `ui-plugin-changed`. `RuntimePluginManager` auto-swaps **only** when `manifest.dev === true`.
- **Cleanup & errors**: `setup(api)` may return a cleanup function for disable/swap/`unregister`. Load/setup errors remove `<style>`, roll back partial registrations, surface in Settings → Plugins, and leave other plugins running. Collisions with built-in (`src/plugins/*/`) or `required` IDs are refused.
- **No React Fast Refresh**: Swaps remount the plugin tree. Keep view state in `usePluginState(pluginId, key, initial)` (cleared on disable/removal; guard first-mount actions there). `useHostedSessions()` is the shared live-session poll (`null` before first read, kept across swaps; prune only when non-null).

## Authoring & Dev Workflow

1. Create `plugins/<name>/` with `manifest.json`, `index.ts(x)`, and optional CSS, importing only the 9 bare specifiers.
2. `npm run plugin:build <name>` emits `index.js`, `style.css`, and `manifest.json` (`dev: true`; `--prod` sets `dev: false`) atomically into `<config_dir>/plugins/<id>/`.
3. `npm run plugin:dev <name>` runs Vite watch mode. Or link the source folder in Settings → Plugins so the harness service owns rebuilds across window/runner restarts.

## Linked Plugin Sources (`MCR-610`)

- **Config (`src-tauri/src/plugin_links.rs`)**: `plugin-links.json` in `<config_dir>` holds `[{ id, sourceDir, buildCommand, buildCwd }]`, written atomically via temp+`sync_all`+rename; app-only (`plugin_links` / `plugin_links_rebuild`), never exposed to MCP/agent tools.
- **Service watcher & builder**: `PluginLinkManager` runs in `--harness` (opened before `harness.sock` binds) and keeps it alive while links exist only with background consent (`Quit` prompts when active). Watches `sourceDir` + parent/ancestor (300 ms debounce), ignores `node_modules`, `dist`, `.git`, `.tmp`/`~`, `<config_dir>/plugins`, and reattaches if missing/moved folders return. Builds run in a process group/job killed on exit, 120 s timeout, unlink, edit, or `Drop`, keeping the last 256 KiB (40 lines) with <=1 active + 1 queued per id.
- **Status UI**: Settings → Plugins (`PluginLinksSection`) polls every 1.5 s (pausing when background processes stop), shows status, last build, 40-line tail, `Rebuild now`, inline edit, and `Unlink`.

## Security Note

Runtime plugins execute in the host WebView origin with **full app and Tauri IPC access** (equivalent to first-party code). Only install trusted plugins; content-hash verification and user approval gating belong to Stage 3 (not yet implemented).
