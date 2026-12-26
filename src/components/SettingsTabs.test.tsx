// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from 'vitest';
import { renderToStaticMarkup } from 'react-dom/server';

afterEach(() => { vi.doUnmock('../utils/documentWindow'); vi.resetModules(); });

const tabIds = async (documentWindowPath: string | null) => {
  vi.resetModules();
  vi.doMock('../utils/documentWindow', async importOriginal => ({ ...await importOriginal<object>(), documentWindowPath }));
  const { appSettingsTabs } = await import('./SettingsTabs');
  return appSettingsTabs().map(tab => tab.id);
};

it('offers the terminal font in the main window only: a memory window has no terminals', async () => {
  expect(await tabIds(null)).toContain('terminal');
  expect(await tabIds('/work/repo/MEMORY.md')).not.toContain('terminal');
});

it('offers the auto-mode roots in the main window only: the app refuses their commands from any other', async () => {
  expect(await tabIds(null)).toContain('auto-mode');
  expect(await tabIds('/work/repo/MEMORY.md')).not.toContain('auto-mode');
});

it('distinguishes the developer from the publisher in About', async () => {
  const { appSettingsTabs } = await import('./SettingsTabs');
  const about = appSettingsTabs().find(tab => tab.id === 'about')!;
  expect(renderToStaticMarkup(about.render())).toContain('Developed by Lambda House. Published by Paystream B.V.');
});
