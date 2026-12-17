import { pluginRegistry, type McrPlugin } from './sdk';

let loaded = false;
const builtinPluginIds = new Set<string>();

export function ensurePluginsLoaded(): void {
  if (loaded) return;
  loaded = true;
  const modules = import.meta.glob<{ plugin?: McrPlugin; default?: McrPlugin }>(
    ['./*/index.ts', './*/index.tsx'],
    { eager: true },
  );
  for (const mod of Object.values(modules)) {
    const plugin = mod.plugin ?? mod.default;
    if (plugin && typeof plugin.id === 'string' && typeof plugin.setup === 'function') {
      builtinPluginIds.add(plugin.id);
      pluginRegistry.register(plugin);
    }
  }
}

export function isBuiltInOrRequiredPlugin(id: string): boolean {
  if (builtinPluginIds.has(id)) return true;
  return pluginRegistry.workbench.listPlugins().some((p) => p.id === id && p.required);
}

ensurePluginsLoaded();

export { pluginRegistry, createPlugin } from './sdk';
export { usePluginVersion } from './usePlugins';
export type {
  McrPlugin,
  PluginApi,
  TopTabPlugin,
  PaneTypePlugin,
  SidebarSectionPlugin,
  EmptyActionPlugin,
  SessionEnricher,
  LiveControllerContext,
  PaneRenderContext,
  AppWrapperPlugin,
  GlobalOverlayContext,
  GlobalOverlayPlugin,
  SettingsTabPlugin,
  PluginEventName,
  PluginEventMap,
} from './sdk';
