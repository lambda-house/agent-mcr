import { configDefaults } from 'vitest/config';
import { loadConfigFromFile } from 'vite';
import { expect, it } from 'vitest';

// The main checkout holds worktrees of other branches. With their tests in it,
// `npm test` there was red, or counted thousands of tests, for a change whose
// own suite passed (MCR-120; an earlier exclusion, MCR-93, was not on main).
it('npm test leaves out the worktrees below the checkout, and what Vitest leaves out itself', async () => {
  const loaded = await loadConfigFromFile({ command: 'serve', mode: 'test' }, 'vite.config.ts', process.cwd());
  expect(loaded?.config.test?.exclude).toEqual(expect.arrayContaining([...configDefaults.exclude, 'wt/**', '.claude/**']));
});
