// @vitest-environment happy-dom
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { HOST_API_VERSION, initPluginHost, type McrHostGlobals } from './host';

function parseNamedExports(source: string): string[] {
  const match = /export const\s*\{([\s\S]*?)\}\s*=\s*[dm];/.exec(source);
  if (!match) return [];
  return match[1]
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
}

describe('@agent-mcr/host and plugin shims', () => {
  it('populates globalThis.__MCR_HOST__ and matches every export in public/plugin-shims/*.js', () => {
    const globals = initPluginHost();
    expect(globalThis.__MCR_HOST__).toBe(globals);
    expect(globals.host.HOST_API_VERSION).toBe(HOST_API_VERSION);

    const shimMap: Array<[file: string, key: keyof McrHostGlobals, devOnly?: Set<string>]> = [
      ['react.js', 'react', new Set(['act', 'captureOwnerStack'])],
      ['react-jsx-runtime.js', 'reactJsxRuntime'],
      ['react-dom.js', 'reactDom'],
      ['react-dom-client.js', 'reactDomClient'],
      ['workbench.js', 'workbench'],
      ['ui.js', 'ui'],
      ['journal.js', 'journal'],
      ['lucide-react.js', 'lucide'],
      ['host.js', 'host'],
    ];

    const shimDir = join(process.cwd(), 'public', 'plugin-shims');
    for (const [file, key, devOnly] of shimMap) {
      const source = readFileSync(join(shimDir, file), 'utf8');
      const names = parseNamedExports(source);
      expect(names.length, `${file} should export symbols`).toBeGreaterThan(0);

      const target = globals[key] as Record<string, unknown> & { default?: Record<string, unknown> };
      const obj = target.default && typeof target.default === 'object' ? target.default : target;
      for (const name of names) {
        if (devOnly?.has(name)) continue;
        expect(obj[name], `${file} missing ${name} on __MCR_HOST__.${key}`).toBeDefined();
      }
    }

    // host.js must re-export every key of __MCR_HOST__.host
    const hostShimNames = new Set(parseNamedExports(readFileSync(join(shimDir, 'host.js'), 'utf8')));
    for (const key of Object.keys(globals.host)) {
      expect(hostShimNames.has(key), `host.js missing host export ${key}`).toBe(true);
    }
  });

  it('maps every shim file in the import map, lucide-react included', () => {
    const html = readFileSync(join(process.cwd(), 'index.html'), 'utf8');
    const map = JSON.parse(/<script type="importmap">([\s\S]*?)<\/script>/.exec(html)![1]).imports as Record<string, string>;
    expect(map['lucide-react']).toBe('/plugin-shims/lucide-react.js');
    expect(Object.keys(map)).toHaveLength(9);
  });

  it('scopes @agent-mcr/host v0 exports strictly to what plugins/spatial-grid imports', () => {
    const globals = initPluginHost();
    const gridDir = join(process.cwd(), 'plugins', 'spatial-grid');
    const gridSources = readdirSync(gridDir)
      .filter((f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f))
      .map((f) => readFileSync(join(gridDir, f), 'utf8'))
      .join('\n');

    const imported = new Set<string>();
    for (const match of gridSources.matchAll(/import\s*\{([^}]*)\}\s*from\s*['"]@agent-mcr\/host['"]/g)) {
      for (const part of match[1].split(',')) {
        const cleaned = part.trim().replace(/^type\s+/, '').split(/\s+as\s+/)[0].trim();
        if (cleaned) imported.add(cleaned);
      }
    }

    for (const key of Object.keys(globals.host)) {
      if (key === 'HOST_API_VERSION') continue;
      expect(imported.has(key), `@agent-mcr/host exports unused symbol ${key}`).toBe(true);
    }
  });
});
