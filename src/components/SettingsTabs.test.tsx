// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from 'vitest';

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
