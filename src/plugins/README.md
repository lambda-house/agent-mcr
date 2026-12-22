# Agent MCR Plugin System & Upgrade Guide

## 1. Self-contained modules (copy as-is on platform upgrade)

These files and directories are isolated from upstream core files:

- `src/plugins/` — Plugin SDK (`sdk.ts`, `usePlugins.ts`, `index.ts`), `@agent-mcr/host` v0 (`host.ts`), runtime loader/hot-swap manager (`runtime.ts`), and built-in plugins. `sdk.ts` is Agent MCR's typed API over the workbench's `PluginRegistry` (`@lambda-house/workbench`): each `register*` contributes to one of its points (`live:pane-type`, `sessions:overlay`, …), `overrideComponent` puts a render function in a slot, and the points, slots and events are declared on the workbench's `WorkbenchPoints`/`WorkbenchSlots`/`WorkbenchEvents` by declaration merging. Which plugins are off stays in localStorage under `agent-mcr:disabled-plugins` / `agent-mcr:enabled-plugins`. `registerTopTab`, `registerPaletteProvider`, `registerAppWrapper` and `registerSettingsTab` contribute to the workbench's own points (`workbench:view` on the `sessions` surface, `workbench:palette-provider`, `workbench:wrapper`, `workbench:settings-tab`), which the `Workbench` in `App.tsx` (and `SessionWorkspace`, for the views) draws with the reader's, the journal's and the app's; the reader, the journal and Agent MCR's own part (`src/documents.tsx`) are required plugins in the same registry (always on, not in the Plugins tab). A slot falls back to the previous plugin's override when the last one is turned off; a plugin whose setup throws is taken back and the others still load:
  - `src/plugins/layouts/` — Live's presets (the list beside one pane, two columns, a 2×2 grid) among Live's tools in the top bar; each pane splits, joins, swaps and closes through the workbench's pane menu (⋯)
  - `src/plugins/command-panel/` — the sessions, views and actions in the palette (`sessionPaletteProvider`; Ctrl+Shift+P, ⇧⌘P on macOS; the key is the command `app.commandPalette`) and the Live list's Search button
- `plugins/` — Plugins written against `@agent-mcr/host` only, so each can be built outside the host bundle and loaded from `<config_dir>/plugins/<id>/` at runtime. `plugins/spatial-grid/` also ships with the app: `src/plugins/shipped.ts` imports it when it is switched on.
- `src/utils/paneLayout.ts` + `src/utils/paneLayout.test.ts`

## 2. Core integration points (small hooks in upstream files)

When pulling or moving to a newer version of `agent-mcr`, only these core files carry integration hooks:

1. **`src/components/SessionWorkspace.tsx`**
   - Subscribes via `usePluginVersion()` and draws the views of `sessions` (`useViews`: its own, contributed by `src/documents.tsx`, and the plugins' top tabs) with `ShellViews`, which puts the switch into the window's top bar. A top tab's `order` places it: Live is 10, Past 200, Integrations 220, a plugin's 100 by default.
2. **`src/components/LiveWorkspace.tsx`** (+ **`src/styles/harness.css`**)
   - Hosts Live's workbench layout (`src/sessionsLayout.ts`; the operations in `utils/paneLayout.ts`), drawn by the workbench `LayoutView` (`@lambda-house/workbench`): the list, the panes sessions open in (session panes are kept alive there), plugin panes (`custom`), empty panes and the panels (Reports, Bulletin board, Work and Slack's). `controller.layout` is that layout (`LayoutNode`).
   - Calls `pluginRegistry.getSidebarSections()`, `getPaneType()`, `getEmptyActions()`, `getSessionEnrichers()`, `getOverride('live:*')`, and `emitEvent(...)`.
3. **`src-tauri/src/agents.rs` & `src-tauri/src/harness.rs`** (optional Rust backend enrichment)
   - `transcript_summary` (`title`, `role`, `tags` on `Resumable`) and `antigravity` harness support.
4. **`index.html` & `public/plugin-shims/` & `src/main.tsx` & `src-tauri/src/ui_plugins.rs`**
   - Static import map + shims over `globalThis.__MCR_HOST__` (`initPluginHost()`), CSP `blob:`, Rust `ui_plugins_list` / `ui_plugin_read` / `ui_plugin_approve` / `ui_plugin_revoke` / debounced watcher (`ui-plugin-changed`), and `startRuntimePlugins()`.

## 3. Built-in vs. external runtime plugins

### Built-in plugin (`src/plugins/<name>/index.tsx`)

```tsx
import { createPlugin } from '../sdk';

export const plugin = createPlugin({
  id: 'my-plugin',
  name: 'My Plugin',
  setup(api) {
    // api.registerTopTab(...)
    // api.onEvent('session:started', ...)
    // Optional cleanup called when disabled, hot-swapped, or unregistered:
    return () => {};
  },
});
```

`src/plugins/index.ts` auto-discovers `./*/index.{ts,tsx}` via `import.meta.glob`.

### External runtime plugin (`plugins/<name>/`)

Create `plugins/<name>/manifest.json` (`id`, `name`, `version`, `hostApi: "0"`, `dev`, optional `description`, `defaultDisabled`) and `plugins/<name>/index.tsx`. Import shared modules only via the 9 bare specifiers (`react`, `react/jsx-runtime`, `react-dom`, `react-dom/client`, `@lambda-house/workbench`, `@lambda-house/ui`, `@lambda-house/journal`, `lucide-react`, and `@agent-mcr/host` v0 — marked **unstable**):

```bash
npm run plugin:build <name>   # writes index.js, optional style.css, manifest.json (dev: true)
npm run plugin:dev <name>     # watch mode; rebuilds atomically; the running app swaps it in once you approve it
```

A runtime plugin runs with the app's full access, so it runs only when you allow it: turn on **Runtime plugins** (Experimental, off by default), then use **Review and approve…** in **Settings → Plugins**. The approval is for exactly those files: after each rebuild, approve again (the version you approved runs on meanwhile). **Revoke approval** unloads the plugin.

For persistent dev rebuilds that survive terminal, runner, and window restarts, open **Settings → Plugins** and click **Link plugin source…** to let the background `--harness` service watch the source folder, rebuild on edits (`MCR_PLUGINS_DIR`), and report build status/output. Linking allows the build only; the built plugin still needs your approval, unless you turn on **Trust this source** on its card: then any code written into that folder runs with full access without a question.

Output lands in `~/Library/Application Support/agent-mcr/plugins/<id>/` on macOS (override with `--out <dir>` or `MCR_PLUGINS_DIR`; pass `--prod` for `dev: false`). See `docs/architecture/runtime-plugins.md` for architecture, containment rules, and security notes.
