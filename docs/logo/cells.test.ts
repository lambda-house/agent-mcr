import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, it } from 'vitest';
import { LOGO_AGENTS, createCells, type CellAgent } from './cells';

it('draws the logo of the app icon', () => {
  const numbers = (d: string) => d.match(/[\d.]+/g)!.map(Number);
  const [on, ...rest] = createCells(LOGO_AGENTS).paths().map((p) => p.d);
  const icon = readFileSync(join(process.cwd(), 'src-tauri/icons/icon.svg'), 'utf8');
  const cells = icon.slice(icon.indexOf('<g '));
  const drawn = numbers([...cells.matchAll(/ d="([^"]+)"/g)].map((m) => m[1]).join(' '));
  const made = numbers([...rest, on].join(' '));
  expect(made).toHaveLength(drawn.length);
  made.forEach((n, i) => expect(Math.abs(n - drawn[i])).toBeLessThan(0.03));
});

it('comes to rest with one visible cell per agent, whatever happens', () => {
  let seed = 7;
  const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
  for (let run = 0; run < 300; run++) {
    let next = 0;
    let agents: CellAgent[] = [];
    const cells = createCells();
    for (let turn = 0; turn < 12; turn++) {
      const add = random(4);
      for (let i = 0; i < add && agents.length < 20; i++) agents.push({ id: String(next++) });
      agents = agents.filter(() => random(6) > 0).map((a) => ({ ...a, calling: random(4) === 0 }));
      cells.update(agents);
      // Half of the time the next change comes in the middle of the motion
      const limit = turn === 11 || random(2) ? 2000 : random(20);
      let ticks = 0;
      while (ticks < limit && cells.step()) ticks++;
      const paths = cells.paths();
      expect(paths.some((p) => p.d.includes('NaN'))).toBe(false);
      if (limit < 2000) continue;
      expect(ticks).toBeLessThan(2000);
      expect(paths.map((p) => p.id).sort()).toEqual(agents.map((a) => a.id).sort());
      expect(paths.every((p) => p.d)).toBe(true);
    }
  }
});