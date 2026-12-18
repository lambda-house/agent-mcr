// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { PluginRegistry } from '@lambda-house/workbench';
import { SLACK_PANELS } from './sessionsLayout';

// What each window is made of (documents.tsx): the main window is Sessions
// alone, with Board's and Slack's panels in Live and Slack's in Integrations;
// a memory reader window is the Documents surface alone.

/** documents.tsx's plugin, loaded as in a window whose memory document is `memory`. */
async function windowOf(memory: string | null) {
  vi.resetModules();
  vi.doMock('./utils/documentWindow', async (original) => ({ ...await original<object>(), documentWindowPath: memory }));
  const { documentsPlugin } = await import('./documents');
  const registry = new PluginRegistry();
  registry.register(documentsPlugin);
  const typesOf = (view: string) => registry.items('workbench:pane-type').filter(t => t.view === view).map(t => t.type.type).sort();
  return {
    surfaces: registry.items('workbench:surface').map(s => s.id),
    views: registry.items('workbench:view').map(v => `${v.surface}:${v.id}`),
    typesOf,
  };
}

afterEach(() => { vi.doUnmock('./utils/documentWindow'); vi.resetModules(); });

describe('the main window', () => {
  it('is the Sessions surface alone, so the top bar has no surface switch and no Documents surface', async () => {
    const main = await windowOf(null);
    expect(main.surfaces).toEqual(['sessions']);
    expect(main.views).toEqual(['sessions:live', 'sessions:history', 'sessions:units', 'sessions:slack']);
  });

  it('opens Board’s panels and Slack’s in Live’s panes, and only Slack’s in Integrations', async () => {
    const main = await windowOf(null);
    expect(main.typesOf('live')).toEqual(['board-notes', 'board-reports', 'board-work', 'empty', ...SLACK_PANELS].sort());
    // The same list sessionsLayout.ts checks a saved Integrations layout against
    expect(main.typesOf('slack')).toEqual(['empty', ...SLACK_PANELS].sort());
  });
});

describe('a memory reader window', () => {
  it('is the Documents surface alone, with no Sessions and none of its views', async () => {
    const memory = await windowOf('/home/me/.claude/projects/-work-repo/memory/MEMORY.md');
    expect(memory.surfaces).toEqual(['documents']);
    expect(memory.views).toEqual([]);
    expect(memory.typesOf('live')).toEqual([]);
    expect(memory.typesOf('slack')).toEqual([]);
  });
});
