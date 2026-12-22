import { expect, it } from 'vitest';
import { PluginRegistry } from '@lambda-house/workbench';
import { carryOver } from './carryOver';

const ON = 'agent-mcr:enabled-plugins';
const OFF = 'agent-mcr:disabled-plugins';
function storage(data: Record<string, string>) {
  return {
    data,
    getItem: (key: string) => data[key] ?? null,
    setItem: (key: string, value: string) => { data[key] = value; },
    removeItem: (key: string) => { delete data[key]; },
  };
}
const isOn = (kept: ReturnType<typeof storage>) => {
  const registry = new PluginRegistry(kept, 'agent-mcr');
  registry.register({ id: 'spatial-grid', name: '', defaultDisabled: true, setup: () => {} });
  return registry.isEnabled('spatial-grid');
};

it('brings over on or off, places and sizes, the pan and the pinned folders, and only once', () => {
  const kept = storage({
    [ON]: '["x","rex-mode"]', [OFF]: '["layouts"]',
    'rex-mode.grid-layout': '{"cards":{}}', 'rex-mode.grid-pan': '{"x":1}', 'agent-mcr-simple-folders': '["/a"]', other: '1',
  });
  carryOver(kept);
  const after = {
    [ON]: '["x","spatial-grid"]', [OFF]: '["layouts"]',
    'spatial-grid.grid-layout': '{"cards":{}}', 'spatial-grid.grid-pan': '{"x":1}', 'spatial-grid.pinned-folders': '["/a"]', other: '1',
  };
  expect(kept.data).toEqual(after);
  expect(isOn(kept)).toBe(true);
  carryOver(kept);
  expect(kept.data).toEqual(after);
});

it('leaves it off for who had it off, and for who never had it', () => {
  const off = storage({ [ON]: '[]', [OFF]: '["rex-mode"]' });
  carryOver(off);
  expect(off.data[OFF]).toBe('["spatial-grid"]');
  expect(isOn(off)).toBe(false);
  const fresh = storage({});
  carryOver(fresh);
  expect(fresh.data).toEqual({});
  expect(isOn(fresh)).toBe(false);
});

it('never puts an old value over what was chosen since', () => {
  const kept = storage({ [ON]: '["rex-mode"]', [OFF]: '["spatial-grid"]', 'rex-mode.grid-layout': 'old', 'spatial-grid.grid-layout': 'new' });
  carryOver(kept);
  expect(kept.data).toEqual({ [ON]: '[]', [OFF]: '["spatial-grid"]', 'spatial-grid.grid-layout': 'new' });
});

it('takes damaged values without an error, and loses no other', () => {
  const kept = storage({ [ON]: '{broken', [OFF]: '["rex-mode",7,null]', 'rex-mode.grid-layout': '{not json', 'agent-mcr-simple-folders': '{}' });
  carryOver(kept);
  expect(kept.data).toEqual({ [ON]: '{broken', [OFF]: '[7,null,"spatial-grid"]', 'spatial-grid.grid-layout': '{not json', 'spatial-grid.pinned-folders': '{}' });
  expect(isOn(kept)).toBe(false);
});

it('keeps the old value while the storage takes no new one', () => {
  const kept = { ...storage({ 'rex-mode.grid-layout': 'places' }), setItem: () => { throw new Error('quota'); } };
  carryOver(kept);
  expect(kept.data).toEqual({ 'rex-mode.grid-layout': 'places' });
});
