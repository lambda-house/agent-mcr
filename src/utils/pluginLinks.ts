import { invoke } from '@tauri-apps/api/core';

export type PluginLinkBuildState = 'idle' | 'building' | 'ok' | 'error';

export interface PluginLink {
  id: string;
  sourceDir: string;
  buildCommand: string;
  buildCwd: string;
}

export interface LinkBuildStatus {
  state: PluginLinkBuildState;
  lastBuildAt?: number;
  durationMs?: number;
  error?: string;
  output: string;
  /** The folder is not watched yet; absent once it is, and from an older service */
  watchPending?: boolean;
}

export interface LinkSnapshot extends PluginLink {
  status: LinkBuildStatus;
}

export interface PluginLinksSnapshot {
  links: LinkSnapshot[];
  error?: string;
}

export interface LinkDefaults {
  sourceDir: string;
  id: string;
  buildCommand: string;
  buildCwd: string;
}

export interface PluginLinksApi {
  read: () => Promise<PluginLinksSnapshot>;
  save: (links: PluginLink[], rebuildId?: string) => Promise<PluginLinksSnapshot>;
  rebuild: (id: string) => Promise<PluginLinksSnapshot>;
  pickSource: () => Promise<LinkDefaults | null>;
}

export const pluginLinksApi: PluginLinksApi = {
  read: () => invoke<PluginLinksSnapshot>('harness_plugin_links', {}),
  save: (links, rebuildId) =>
    invoke<PluginLinksSnapshot>('harness_plugin_links', {
      links,
      rebuildId: rebuildId ?? null,
    }),
  rebuild: (id) => invoke<PluginLinksSnapshot>('harness_plugin_links_rebuild', { id }),
  pickSource: () => invoke<LinkDefaults | null>('plugin_links_pick_source'),
};
