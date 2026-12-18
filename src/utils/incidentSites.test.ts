import { expect, it } from 'vitest';
import sites from './incidentSites.json';

const modules = import.meta.glob(['../**/*.tsx', '../**/*.ts', '!../**/*.test.*'], {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>;

it('uses only reviewed incident sites and routes visible component errors through the recorder', () => {
  const used = new Set<string>();
  for (const [file, source] of Object.entries(modules)) {
    for (const match of source.matchAll(/\b(?:incident|useIncidentState|useVisibleIncident)\('([^']+)'/g)) used.add(match[1]);
    if (!file.endsWith('.tsx')) continue;
    expect(source, file).not.toMatch(/\[\s*(?:\w*error|failed|failure|broken)\s*,\s*set\w+\]\s*=\s*(?:React\.)?useState\b/i);
    if (/role=["']alert["']|tone=["']danger["']|className=["'][^"']*\berror\b/.test(source)) {
      // Both Memory views read the same error, recorded once in the store.
      if (file.endsWith('/MemoryCard.tsx')) {
        expect(modules['../memoryConnection.ts']).toContain("incident('memory.");
      } else expect(source, file).toContain('/incidents');
    }
  }
  expect([...used].sort()).toEqual(sites);
  for (const site of sites) expect(site).toMatch(/^[a-z]+\.[a-z]+\.[a-z]+$/);
});
