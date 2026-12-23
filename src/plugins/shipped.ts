import type { McrPlugin } from './sdk';
import spatialGrid from '../../plugins/spatial-grid/manifest.json';

/**
 * A plugin that comes with the app (MCR-686). It is the app's own code, from
 * its bundle, so nobody approves it. The person's own copy of the same id
 * takes its place while it may run (runtime.ts).
 */
export interface ShippedPlugin extends Pick<McrPlugin, 'id' | 'name' | 'version' | 'description'> {
  /** Imported when it is switched on, never before. The styles come as text, so that they go when it does. */
  load: () => Promise<{ plugin: McrPlugin; css: string }>;
}

export const SHIPPED_PLUGINS: readonly ShippedPlugin[] = [
  {
    id: spatialGrid.id,
    name: spatialGrid.name,
    version: spatialGrid.version,
    description: spatialGrid.description,
    load: async () => {
      const [{ plugin }, own, controls] = await Promise.all([
        import('../../plugins/spatial-grid/plugin'),
        import('../../plugins/spatial-grid/spatial-grid.css?inline'),
        import('@ui-sdk/core/web.css?inline'),
      ]);
      return { plugin, css: own.default + controls.default };
    },
  },
];

/** Ids that shipped plugins had before, each with its id now. A copy left under one never runs beside the new one. */
export const FORMER_IDS: ReadonlyMap<string, string> = new Map([['rex-mode', 'spatial-grid']]);
