import { createElement, useLayoutEffect, type ReactNode } from 'react';
import { createStore, useStore } from 'zustand';
import type { PaletteProvider, PaletteResults } from '@lambda-house/workbench';
import { Contained } from './contain';

const NONE: PaletteResults = { items: [] };

/**
 * A palette provider whose errors stay with its plugin (MCR-685). The palette
 * calls every provider's `useResults` in one component, and a hook that
 * throws there takes the palette's own hooks, and the window, with it. So the
 * plugin's hook runs in a component beside the window, `source`, inside a
 * boundary; the palette gets a hook of ours that only reads what it found.
 */
export function isolatedPalette(provider: PaletteProvider, onCrash: (error: unknown) => void): { provider: PaletteProvider; source: () => ReactNode } {
  /** `query` is null while the palette is closed */
  const shared = createStore<{ query: string | null; results: PaletteResults }>()(() => ({ query: null, results: NONE }));
  const safe = (node: ReactNode) => node && createElement(Contained, { owner: provider, draw: () => node, onCrash });

  function Results({ query }: { query: string }) {
    const { items, toolbar } = provider.useResults(query);
    const results: PaletteResults = {
      items: items.map((item) => ({ ...item, icon: safe(item.icon), row: safe(item.row), heading: safe(item.heading), preview: safe(item.preview) })),
      toolbar: safe(toolbar),
    };
    useLayoutEffect(() => { shared.setState({ results }); });
    useLayoutEffect(() => () => shared.setState({ results: NONE }), []);
    return null;
  }
  function Source() {
    const query = useStore(shared, (s) => s.query);
    return query === null ? null : createElement(Results, { query });
  }
  return {
    provider: {
      ...provider,
      preview: provider.preview && { empty: safe(provider.preview.empty) },
      useResults: (query) => {
        useLayoutEffect(() => { shared.setState({ query }); }, [query]);
        useLayoutEffect(() => () => shared.setState({ query: null }), []);
        return useStore(shared, (s) => s.results);
      },
    },
    source: () => createElement(Source),
  };
}
