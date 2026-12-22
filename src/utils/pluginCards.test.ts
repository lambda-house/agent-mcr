import { expect, it } from 'vitest';
import type { RuntimePluginState } from '../plugins/runtime';
import { cardState, folderErrors, pluginCards } from './pluginCards';
import type { LinkBuildStatus, LinkSnapshot } from './pluginLinks';

const link = (id: string, status: Partial<LinkBuildStatus> = {}, trusted = false): LinkSnapshot =>
  ({ id, sourceDir: `/src/${id}`, buildCommand: 'make', buildCwd: '/src', trusted, status: { state: 'ok', output: '', ...status } });

/** `files` and `approved` are digests; `runs` is the version this window has loaded */
interface Plugin { files?: string; approved?: string; runs?: string; error?: string }
const state = (plugins: Record<string, Plugin>): RuntimePluginState => {
  const manifest = (id: string, version = '2') => ({ id, name: id, version, hostApi: '0', dev: true });
  const all = Object.entries(plugins);
  return {
    dir: '/p',
    known: new Map(all.filter(([, p]) => p.files).map(([id, p]) => [id, { manifest: manifest(id), digest: p.files!, approvedDigest: p.approved }])),
    loaded: new Map(all.filter(([, p]) => p.runs).map(([id, p]) => [id, { manifest: manifest(id, p.runs), digest: p.approved! }])),
    errors: new Map(all.filter(([, p]) => p.error).map(([id, p]) => [id, p.error!])),
    shippedErrors: new Map(),
  };
};
const only = (plugin: Plugin, linked?: LinkSnapshot, { on = true, enabled = true } = {}) => {
  const [card] = pluginCards(state({ demo: plugin }), linked ? [linked] : [], () => enabled, on);
  return cardState(card, on);
};

it('makes one card of a plugin however many places know of it, with what needs the person first', () => {
  const cards = pluginCards(
    state({ alpha: { files: 'a', approved: 'a', runs: '2' }, zeta: { files: 'b2', approved: 'b1', runs: '1' }, broken: { error: 'missing index.js' } }),
    [link('alpha'), link('zeta', { state: 'idle' }), link('new', { state: 'idle' })], () => true, true,
  );
  expect(cards.map((c) => c.id)).toEqual(['broken', 'zeta', 'alpha', 'new']);
  expect(cards.map((c) => !!c.link)).toEqual([false, true, true, true]);
});

it.each<[string, ReturnType<typeof only>, string, string | undefined, string]>([
  ['never approved', only({ files: 'a' }), 'Waiting for your approval', 'approve', 'does not run until you approve it'],
  ['changed while it runs', only({ files: 'b', approved: 'a', runs: '1' }), 'Waiting for your approval', 'approve', 'Version 1 runs until you approve them'],
  ['changed and not running', only({ files: 'b', approved: 'a' }), 'Waiting for your approval', 'approve', 'does not run until you approve them'],
  // Copied there, or built while runtime plugins were off: the card cannot know which
  ['files of a trusted source that were not approved', only({ files: 'b', approved: 'a', runs: '1' }, link('demo', {}, true)), 'Waiting for your approval', 'approve',
    'These files were not approved as a build of the trusted source. Rebuild it or approve them here. Version 1 runs until then.'],
  ['the same, never approved', only({ files: 'b' }, link('demo', {}, true)), 'Waiting for your approval', 'approve', 'approve them here. It does not run until then.'],
  ['running', only({ files: 'a', approved: 'a', runs: '2' }), 'Running', undefined, ''],
  ['switched off', only({ files: 'a', approved: 'a', runs: '2' }, undefined, { enabled: false }), 'Switched off', undefined, ''],
  ['no build yet', only({}, link('demo', { state: 'idle' })), 'No build yet', undefined, 'source is linked'],
  ['building', only({ files: 'b', approved: 'a', runs: '1' }, link('demo', { state: 'building' })), 'Building…', undefined, 'Version 1 runs meanwhile'],
  ['a failed build', only({ files: 'a', approved: 'a', runs: '2' }, link('demo', { state: 'error', error: 'Build failed (exit code 1)' })), 'Build failed', 'build', 'Build failed (exit code 1). Version 2 still runs.'],
  ['a source that went', only({}, link('demo', { state: 'error', error: 'Source folder not found: /src/demo' })), 'Source folder problem', 'build', '/src/demo'],
  ['a failed load', only({ files: 'a', approved: 'a', error: 'plugin setup failed: boom' }), 'Did not load', 'retry', 'Plugin setup failed: boom.'],
  ['a crash', only({ files: 'a', approved: 'a', error: 'crashed while drawing: boom' }), 'Crashed', 'retry', 'goes on without it'],
  ['the feature off', only({}, link('demo'), { on: false }), 'Not running', undefined, 'Runtime plugins are off'],
])('says of %s what it is and what to do', (_, found, label, action, text) => {
  expect([found.label, found.action]).toEqual([label, action]);
  // Nothing to say where the label says it all: the plugin's own description stands there
  if (text) expect(found.text).toContain(text);
  else expect(found.text).toBeUndefined();
});

const grid = (plugin: Plugin, linked?: LinkSnapshot, on = true) => {
  const [card] = pluginCards(state({ 'spatial-grid': plugin }), linked ? [linked] : [], () => true, on);
  return cardState(card, on);
};
const SHIPPED = 'The version that comes with Agent MCR is used instead.';
const THEIRS = 'This copy is used instead of the version that comes with Agent MCR.';
it.each<[string, ReturnType<typeof grid>, string, string | undefined, string]>([
  ['runs', grid({ files: 'a', approved: 'a', runs: '2' }), 'Running', undefined, THEIRS],
  ['only lies there', grid({ files: 'a' }), 'Not used', undefined, `You have not approved this copy. ${SHIPPED}`],
  ['was built from a linked source', grid({ files: 'a' }, link('spatial-grid')), 'Waiting for your approval', 'approve', SHIPPED],
  ['changed while it runs', grid({ files: 'b', approved: 'a', runs: '1' }), 'Waiting for your approval', 'approve', THEIRS],
  ['failed to load', grid({ files: 'a', approved: 'a', error: 'plugin setup failed: boom' }), 'Did not load', 'retry', SHIPPED],
  ['is linked while the feature is off', grid({}, link('spatial-grid'), false), 'Not running', undefined, SHIPPED],
])('says which one is used when a copy of a shipped plugin %s', (_, found, label, action, text) => {
  expect([found.label, found.action]).toEqual([label, action]);
  expect(found.text).toContain(text);
});

it('says what to do with a copy and a link under the former id of a shipped plugin', () => {
  const old = { ...link('rex-mode', { state: 'error', error: 'Source folder not found' }, true), sourceDir: '/rex-mode/plugins/rex-mode', buildCommand: 'npm run plugin:build rex-mode', buildCwd: '/rex-mode' };
  const cards = (links: LinkSnapshot[], plugins: Record<string, Plugin> = {}) => pluginCards(state(plugins), links, () => true, true);
  const [both] = cards([old], { 'rex-mode': { error: 'never runs' } });
  // Only the folder and the command that carry the plugin's name: the checkout may be called anything
  expect(both.former?.moved).toEqual({ id: 'spatial-grid', sourceDir: '/rex-mode/plugins/spatial-grid', buildCommand: 'npm run plugin:build spatial-grid', buildCwd: '/rex-mode' });
  expect(cardState(both, true)).toMatchObject({ label: 'Replaced', action: 'move' });
  expect(cardState(both, true).text).toMatch(/never runs.*move the link.*trust does not move.*delete the folder rex-mode in \/p\.$/);

  const [files] = cards([], { 'rex-mode': { error: 'never runs' } });
  expect(cardState(files, true)).toMatchObject({ label: 'Replaced', action: undefined });
  const [linkedTwice] = cards([old, link('spatial-grid')]).filter((c) => c.former);
  expect(cardState(linkedTwice, true)).toMatchObject({ action: undefined, text: expect.stringContaining('unlink this one') });
});

it('keeps errors of the folder and the approvals file apart from the plugins', () => {
  const found = state({ 'ui-plugin-approvals.json': { error: 'cannot be read' }, demo: { error: 'no' } });
  expect(folderErrors(found)).toEqual(['cannot be read']);
  expect(pluginCards(found, [], () => true, true).map((c) => c.id)).toEqual(['demo']);
});
