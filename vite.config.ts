/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import { configDefaults } from 'vitest/config';
import react from '@vitejs/plugin-react';
import { resolve } from 'path';

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      '@': resolve(import.meta.dirname, 'src'),
      '@agent-mcr/host': resolve(import.meta.dirname, 'src/plugins/host.ts'),
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
  // Every test starts with the backend's list of agents, as the app does at start (MCR-406)
  test: {
    setupFiles: ['src/testSetup.ts'],
    // Worktrees of this repository, below its main checkout: other branches'
    // tests (MCR-120). From the root only, so a run inside a worktree has its own
    exclude: [...configDefaults.exclude, 'wt/**', '.claude/**'],
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'esnext',
  },
});
