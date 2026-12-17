# Runtime UI Plugins & Hot Reload (`MCR-596`)

External UI plugins load from `<config_dir>/plugins/<id>/` (`~/Library/Application Support/agent-mcr/plugins/<id>/` on macOS, `~/.config/agent-mcr/plugins/<id>/` on Linux, `%LOCALAPPDATA%\agent-mcr\plugins\<id>\` on Windows) without rebuilding the app or reloading the window.

## Spike

Tested live on macOS 26.2 (`BuildVersion 25C56`, WKWebView) in an isolated home directory with a separate app identifier (`cc.lambdahouse.agent-mcr.spike596`) and isolated `--runner` / `--harness` processes:

1. **Bare imports via static import map + Blob URL**: Both `tauri dev` (`http://localhost:1420`) and a `custom-protocol` build (`tauri://localhost` enforcing strict production CSP `script-src 'self' 'wasm-unsafe-eval' blob:`) imported a Blob URL ES module (`type="text/javascript"`) using bare specifiers (`react`, `react/jsx-runtime`, `@lambda-house/ui`, `@agent-mcr/host`) resolved via the static `<script type="importmap">` in `index.html`. React 19.3.1 hooks (`useState`, `useEffect`) ran inside the plugin's `AppWrapper` component with zero "invalid hook call" errors and zero CSP violations. The custom URI scheme fallback (`mcrplugin://`) was not needed.
2. **App-wrapper hot swap + terminal reattach**: Editing `index.js` on disk triggered `UiPluginWatcher` (300 ms settle debounce) -> `ui-plugin-changed` -> `v1`/`v2` cleanup -> `unregister` + Blob re-import + `register` synchronously. The `AppWrapper` remounted the updated UI (`v2` on `tauri dev`, `v3` on `tauri://localhost`) and `<TerminalPane>` reattached to the live shell session (`b6cb366e99c5` / `02553e7eb3a2`) via `TerminalKeep` / runner replay with existing scrollback output (`SPIKE_TERM_MARKER_596`) preserved.
3. **Platform gap**: Windows / WebView2 could not be tested on this macOS host and remains unverified.

## Plugin Layout & Manifest

Each plugin folder `<plugins>/<id>/` (`id`: 1–64 chars `[a-z0-9][a-z0-9_-]*`) contains:

- `manifest.json`: `{ id, name, version, hostApi, dev, description?, defaultDisabled? }`. `manifest.id` must match the folder name and `hostApi` must match `"0"`.
- `index.js`: one ES module exporting `plugin` or default made with `createPlugin(...)`.
- `style.css` (optional): injected into `<head>` as `<style data-mcr-plugin="<id>">` on activation and removed on deactivation/unload.

## Shared Modules & `@agent-mcr/host` v0

- The host populates `globalThis.__MCR_HOST__` (`initPluginHost()` in `src/plugins/host.ts`) before rendering or loading external plugins.
- `index.html` declares a static `<script type="importmap">` mapping the 8 allowed bare specifiers (`react`, `react/jsx-runtime`, `react-dom`, `react-dom/client`, `@lambda-house/workbench`, `@lambda-house/ui`, `@lambda-house/journal`, `@agent-mcr/host`) to shim modules under `public/plugin-shims/`.
- `@agent-mcr/host` (`HOST_API_VERSION = "0"`) is **unstable** and intentionally scoped to what `rex-mode` imports. No other host internals are exposed.

## Loader, Watcher & Failure Rules

- **Path containment (`src-tauri/src/ui_plugins.rs`)**: `ui_plugins_list` and `ui_plugin_read` reject invalid IDs, `manifest.id` mismatches, files over 10 MiB, and any directory or file symlink resolving outside the plugin's own directory or `<config_dir>/plugins`.
- **Hot reload (`UiPluginWatcher`)**: Recursively watches `<config_dir>/plugins` with `notify`, ignores metadata-only and hidden/`.tmp` writes, debounces 300 ms per plugin id after activity settles, and emits `ui-plugin-changed`. The frontend (`RuntimePluginManager`) auto-swaps **only** when `manifest.dev === true`.
- **Cleanup & errors**: `setup(api)` may return a cleanup function called on disable, hot swap, or `unregister`. Any import, manifest, or `setup` failure removes `<style>`, rolls back partial registrations (`unregister`), logs to console, surfaces the error in Settings → Plugins, and leaves other plugins running. External IDs colliding with built-in (`src/plugins/*/`) or `required` IDs are refused.
- **No React Fast Refresh**: Swaps unmount and remount the plugin tree; plugins keep durable UI state in the host store (`useStore`) or `localStorage`.

## Authoring & Dev Workflow

1. Create `plugins/<name>/` with `manifest.json`, `index.ts(x)`, and optional CSS. Import shared UI and host APIs only from the 8 bare specifiers (`@agent-mcr/host`, `react`, `@lambda-house/ui`, etc.).
2. `npm run plugin:build <name>` bundles one ESM `index.js` + `style.css` + `manifest.json` (`dev: true` by default; pass `--prod` for `dev: false`) atomically into `<config_dir>/plugins/<id>/`.
3. `npm run plugin:dev <name>` runs Vite library watch mode (`build.lib` + `build.watch`) and rebuilds atomically on edits, triggering live hot reload in the running app. (Verified live on macOS with external `rex-mode` and a running shell terminal.)

## Security Note

Runtime plugins execute in the host WebView origin with **full app and Tauri IPC access** (equivalent to first-party code). Only install trusted plugins; content-hash verification and user approval gating belong to Stage 3 (not yet implemented).
