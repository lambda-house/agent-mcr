// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { installedMonospaceFonts } from './tauri';

vi.mock('@tauri-apps/api/core', async importOriginal => ({ ...await importOriginal<object>(), invoke: vi.fn() }));

beforeEach(() => { Object.assign(window, { __TAURI_INTERNALS__: {} }); vi.mocked(invoke).mockReset(); });
afterEach(() => { Reflect.deleteProperty(window, '__TAURI_INTERNALS__'); });

it('shares a scan that is running, and scans anew once it has finished', async () => {
  let answer: (names: unknown) => void = () => {};
  vi.mocked(invoke).mockImplementation(() => new Promise(resolve => { answer = resolve; }));
  const first = installedMonospaceFonts();
  const second = installedMonospaceFonts();
  expect(vi.mocked(invoke).mock.calls).toEqual([['terminal_fonts']]);
  answer(['Menlo']);
  expect(await first).toEqual(['Menlo']);
  expect(await second).toEqual(['Menlo']);
  vi.mocked(invoke).mockResolvedValue(['Monaco']);
  expect(await installedMonospaceFonts()).toEqual(['Monaco']);
  expect(invoke).toHaveBeenCalledTimes(2);
});

it('scans again after a scan failed', async () => {
  vi.mocked(invoke).mockRejectedValueOnce(new Error('scan failed')).mockResolvedValueOnce(['Menlo']);
  await expect(installedMonospaceFonts()).rejects.toThrow('scan failed');
  expect(await installedMonospaceFonts()).toEqual(['Menlo']);
});

it('asks nothing outside the app', async () => {
  Reflect.deleteProperty(window, '__TAURI_INTERNALS__');
  expect(await installedMonospaceFonts()).toEqual([]);
  expect(invoke).not.toHaveBeenCalled();
});
