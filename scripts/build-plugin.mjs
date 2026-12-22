import { build } from 'vite';
import react from '@vitejs/plugin-react';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const SHARED_EXTERNALS = [
  'react',
  'react/jsx-runtime',
  'react-dom',
  'react-dom/client',
  '@lambda-house/workbench',
  '@lambda-house/ui',
  '@lambda-house/journal',
  'lucide-react',
  '@agent-mcr/host',
];

function defaultPluginsDir() {
  if (process.platform === 'darwin') {
    return path.join(os.homedir(), 'Library', 'Application Support', 'agent-mcr', 'plugins');
  }
  if (process.platform === 'win32') {
    const local = process.env.LOCALAPPDATA || path.join(os.homedir(), 'AppData', 'Local');
    return path.join(local, 'agent-mcr', 'plugins');
  }
  const config = process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config');
  return path.join(config, 'agent-mcr', 'plugins');
}

function parseArgs(argv) {
  const [mode, name, ...rest] = argv;
  if (!mode || !['build', 'dev'].includes(mode) || !name) {
    console.error('Usage: node scripts/build-plugin.mjs <build|dev> <name> [--out <dir>] [--prod]');
    process.exit(1);
  }

  let outRoot = process.env.MCR_PLUGINS_DIR || defaultPluginsDir();
  let prod = false;

  for (let i = 0; i < rest.length; i++) {
    const arg = rest[i];
    if (arg === '--prod') {
      prod = true;
    } else if (arg === '--out') {
      const next = rest[++i];
      if (!next) {
        console.error('Missing path after --out');
        process.exit(1);
      }
      outRoot = next;
    } else {
      console.error(`Unknown option: ${arg}`);
      process.exit(1);
    }
  }

  return { mode, name, outRoot: path.resolve(outRoot), prod };
}

function writeAtomic(targetPath, content) {
  const dir = path.dirname(targetPath);
  const base = path.basename(targetPath);
  const tmp = path.join(dir, `.${base}.${process.pid}.tmp`);
  fs.writeFileSync(tmp, content, 'utf8');
  fs.renameSync(tmp, targetPath);
}

function readManifest(manifestPath) {
  const raw = fs.readFileSync(manifestPath, 'utf8');
  const manifest = JSON.parse(raw);
  if (!manifest.id || !/^[a-z0-9][a-z0-9_-]{0,63}$/.test(manifest.id)) {
    throw new Error(`Invalid manifest.id in ${manifestPath}: ${manifest.id}`);
  }
  return manifest;
}

function findEntry(srcDir) {
  for (const candidate of ['index.tsx', 'index.ts', 'index.jsx', 'index.js']) {
    const full = path.join(srcDir, candidate);
    if (fs.existsSync(full)) return full;
  }
  throw new Error(`No index.{tsx,ts,jsx,js} found in ${srcDir}`);
}

function emitOutputs(stagingDir, manifestPath, outRoot, prod) {
  const manifest = readManifest(manifestPath);
  const pluginDest = path.join(outRoot, manifest.id);
  fs.mkdirSync(pluginDest, { recursive: true });

  const emitted = fs.readdirSync(stagingDir);
  const jsName = emitted.find((f) => f === 'index.js') ?? emitted.find((f) => f.endsWith('.js'));
  const cssName = emitted.find((f) => f.endsWith('.css'));

  if (!jsName) {
    throw new Error(`Vite build produced no .js file in ${stagingDir}`);
  }

  writeAtomic(
    path.join(pluginDest, 'index.js'),
    fs.readFileSync(path.join(stagingDir, jsName), 'utf8'),
  );

  const cssDest = path.join(pluginDest, 'style.css');
  if (cssName) {
    writeAtomic(cssDest, fs.readFileSync(path.join(stagingDir, cssName), 'utf8'));
  } else if (fs.existsSync(cssDest)) {
    fs.unlinkSync(cssDest);
  }

  const outManifest = { ...manifest, dev: !prod };
  writeAtomic(
    path.join(pluginDest, 'manifest.json'),
    `${JSON.stringify(outManifest, null, 2)}\n`,
  );

  console.log(
    `[plugin:${manifest.id}] wrote ${pluginDest} (dev=${outManifest.dev}${cssName ? ', style.css' : ''})`,
  );
  return JSON.stringify(manifest);
}

async function main() {
  const { mode, name, outRoot, prod } = parseArgs(process.argv.slice(2));
  const repoRoot = process.cwd();
  const srcDir = path.resolve(repoRoot, 'plugins', name);
  const manifestPath = path.join(srcDir, 'manifest.json');

  if (!fs.existsSync(manifestPath)) {
    throw new Error(`Missing ${manifestPath}`);
  }

  const initialManifest = readManifest(manifestPath);
  const entry = findEntry(srcDir);
  const stagingDir = fs.mkdtempSync(path.join(os.tmpdir(), `mcr-plugin-${initialManifest.id}-`));

  const hostSrcRoot = `${path.resolve(repoRoot, 'src')}${path.sep}`;
  const externalSet = new Set(SHARED_EXTERNALS);

  const boundaryPlugin = {
    name: 'mcr-plugin-boundary',
    async resolveId(source, importer, resolveOptions) {
      if (externalSet.has(source)) {
        return { id: source, external: true };
      }
      if (source.startsWith('@/')) {
        this.error(`Plugin cannot import host alias "${source}"; use "@agent-mcr/host" instead`);
      }
      const resolved = await this.resolve(source, importer, { ...resolveOptions, skipSelf: true });
      if (!resolved) {
        if (!source.startsWith('.') && !path.isAbsolute(source) && !source.startsWith('\0')) {
          this.error(`Unresolved bare specifier "${source}"; only shared host specifiers may be externalized`);
        }
        return null;
      }
      const cleanId = resolved.id.split('?')[0];
      if (!cleanId.startsWith('\0') && cleanId.startsWith(hostSrcRoot)) {
        this.error(`Plugin cannot import host source "${source}" (${cleanId}); use "@agent-mcr/host"`);
      }
      return resolved;
    },
  };

  let publishedManifest;
  const atomicEmitPlugin = {
    name: 'mcr-atomic-plugin-emit',
    buildStart() {
      this.addWatchFile(manifestPath);
    },
    writeBundle() {
      publishedManifest = emitOutputs(stagingDir, manifestPath, outRoot, prod);
    },
  };

  const viteConfig = {
    configFile: false,
    root: srcDir,
    logLevel: 'warn',
    plugins: [boundaryPlugin, react(), atomicEmitPlugin],
    build: {
      outDir: stagingDir,
      emptyOutDir: true,
      target: 'esnext',
      minify: prod ? 'oxc' : false,
      cssCodeSplit: false,
      lib: {
        entry,
        formats: ['es'],
        fileName: () => 'index.js',
      },
      rolldownOptions: {
        external: SHARED_EXTERNALS,
        output: {
          // Plugins are installed as a single index.js; inline dynamic imports so no sibling chunk is referenced.
          codeSplitting: false,
        },
      },
      ...(mode === 'dev' ? { watch: { include: [`${srcDir}/**`] } } : {}),
    },
  };

  if (mode === 'build') {
    try {
      await build(viteConfig);
    } finally {
      fs.rmSync(stagingDir, { recursive: true, force: true });
    }
    return;
  }

  // An atomic save can replace the manifest before Vite has registered
  // its first watch, or detach a file watcher from the old inode. Follow
  // this one path from before the first build, including on macOS.
  fs.watchFile(manifestPath, { interval: 500, persistent: false }, () => {
    if (publishedManifest === undefined) return;
    try {
      if (JSON.stringify(readManifest(manifestPath)) !== publishedManifest) {
        publishedManifest = emitOutputs(stagingDir, manifestPath, outRoot, prod);
      }
    } catch (error) {
      // An incomplete save or rebuild leaves the previous output in place.
      console.warn('[plugin] waiting for a complete manifest and build:', error.message);
    }
  });
  const watcher = await build(viteConfig);
  const destDir = path.join(outRoot, initialManifest.id);
  console.log(`[plugin:${initialManifest.id}] watching ${srcDir} -> ${destDir}`);

  const shutdown = async () => {
    fs.unwatchFile(manifestPath);
    if (watcher && typeof watcher.close === 'function') {
      await watcher.close();
    }
    fs.rmSync(stagingDir, { recursive: true, force: true });
    process.exit(0);
  };
  process.on('SIGINT', () => void shutdown());
  process.on('SIGTERM', () => void shutdown());
}

main().catch((error) => {
  console.error(error instanceof Error ? error.message : error);
  process.exit(1);
});
