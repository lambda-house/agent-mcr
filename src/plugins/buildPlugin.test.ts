import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const SCRIPT = join(process.cwd(), 'scripts', 'build-plugin.mjs');
const ALLOWED_SPECIFIERS = new Set([
  'react',
  'react/jsx-runtime',
  'react-dom',
  'react-dom/client',
  '@lambda-house/workbench',
  '@lambda-house/ui',
  '@lambda-house/journal',
  'lucide-react',
  '@agent-mcr/host',
]);

describe('scripts/build-plugin.mjs', () => {
  it('builds spatial-grid with only allowed bare external imports for dev and --prod', () => {
    const devOut = mkdtempSync(join(tmpdir(), 'mcr-plugin-test-dev-'));
    const prodOut = mkdtempSync(join(tmpdir(), 'mcr-plugin-test-prod-'));
    try {
      const devRun = spawnSync('node', [SCRIPT, 'build', 'spatial-grid', '--out', devOut], { encoding: 'utf8' });
      expect(devRun.status, devRun.stderr).toBe(0);

      const devManifest = JSON.parse(readFileSync(join(devOut, 'spatial-grid', 'manifest.json'), 'utf8'));
      expect(devManifest.dev).toBe(true);
      expect(readFileSync(join(devOut, 'spatial-grid', 'style.css'), 'utf8').length).toBeGreaterThan(0);

      const js = readFileSync(join(devOut, 'spatial-grid', 'index.js'), 'utf8');
      const specifiers = [...js.matchAll(/^import\s+[^'"]*?from\s+['"]([^'"]+)['"];?/gm)].map((m) => m[1]);
      expect(specifiers.length).toBeGreaterThan(0);
      for (const spec of specifiers) {
        expect(ALLOWED_SPECIFIERS.has(spec), `unexpected specifier ${spec}`).toBe(true);
      }

      const prodRun = spawnSync('node', [SCRIPT, 'build', 'spatial-grid', '--out', prodOut, '--prod'], { encoding: 'utf8' });
      expect(prodRun.status, prodRun.stderr).toBe(0);
      const prodManifest = JSON.parse(readFileSync(join(prodOut, 'spatial-grid', 'manifest.json'), 'utf8'));
      expect(prodManifest.dev).toBe(false);
    } finally {
      rmSync(devOut, { recursive: true, force: true });
      rmSync(prodOut, { recursive: true, force: true });
    }
  });

  it('rejects @/ host alias imports instead of bundling duplicate host internals', () => {
    const name = `_tmp-forbidden-${process.pid}`;
    const srcDir = join(process.cwd(), 'plugins', name);
    const outDir = mkdtempSync(join(tmpdir(), 'mcr-plugin-test-bad-'));
    try {
      mkdirSync(srcDir, { recursive: true });
      writeFileSync(
        join(srcDir, 'manifest.json'),
        JSON.stringify({ id: 'tmp-forbidden', name: 'Bad', version: '1.0.0', hostApi: '0', dev: true }),
      );
      writeFileSync(
        join(srcDir, 'index.ts'),
        `import { useStore } from '@/store';\nexport default { id: 'tmp-forbidden', name: 'Bad', setup() { void useStore; } };\n`,
      );

      const res = spawnSync('node', [SCRIPT, 'build', name, '--out', outDir], { encoding: 'utf8' });
      expect(res.status).not.toBe(0);
    } finally {
      rmSync(srcDir, { recursive: true, force: true });
      rmSync(outDir, { recursive: true, force: true });
    }
  });

  it('re-emits manifest.json in dev mode after atomic temp+rename save', async () => {
    const name = `_tmp-watch-${process.pid}`;
    const id = `tmp-watch-${process.pid}`;
    const srcDir = join(process.cwd(), 'plugins', name);
    const outDir = mkdtempSync(join(tmpdir(), 'mcr-plugin-test-watch-'));
    let child: ReturnType<typeof spawn> | null = null;

    const waitFor = async (predicate: () => boolean, timeoutMs = 8000): Promise<void> => {
      const start = Date.now();
      while (Date.now() - start < timeoutMs) {
        if (predicate()) return;
        await new Promise((r) => setTimeout(r, 100));
      }
      throw new Error('Timed out waiting for plugin dev rebuild');
    };

    try {
      mkdirSync(srcDir, { recursive: true });
      const manifestPath = join(srcDir, 'manifest.json');
      writeFileSync(
        manifestPath,
        JSON.stringify({ id, name: 'Watch v1', version: '1.0.0', hostApi: '0', dev: true }),
      );
      writeFileSync(
        join(srcDir, 'index.ts'),
        `import { createPlugin } from '@agent-mcr/host';\nexport const plugin = createPlugin({ id: '${id}', name: 'Watch', setup() {} });\n`,
      );

      child = spawn('node', [SCRIPT, 'dev', name, '--out', outDir], { stdio: 'pipe' });
      const outManifestPath = join(outDir, id, 'manifest.json');
      await waitFor(() => {
        try {
          return JSON.parse(readFileSync(outManifestPath, 'utf8')).version === '1.0.0';
        } catch {
          return false;
        }
      });

      // Atomic replace (temp + renameSync) simulates atomic-save editors
      const tmpManifest = join(srcDir, '.manifest.json.tmp');
      writeFileSync(
        tmpManifest,
        JSON.stringify({ id, name: 'Watch v2', version: '1.0.1', hostApi: '0', dev: true }),
      );
      renameSync(tmpManifest, manifestPath);

      await waitFor(() => {
        try {
          return JSON.parse(readFileSync(outManifestPath, 'utf8')).version === '1.0.1';
        } catch {
          return false;
        }
      });
    } finally {
      if (child && child.exitCode === null) {
        child.kill('SIGTERM');
        await new Promise<void>((resolve) => {
          child!.once('exit', () => resolve());
          setTimeout(() => resolve(), 1000);
        });
      }
      rmSync(srcDir, { recursive: true, force: true });
      rmSync(outDir, { recursive: true, force: true });
    }
  }, 15_000);
});
