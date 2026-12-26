// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import InferenceSettingsPage, { fromDrafts, newEndpointId, parseModelIds } from './InferenceSettings';
import { harnessApi, type InferenceEndpoint, type InferenceRead, type InferenceSettings } from '../utils/harness';

vi.mock('../utils/harness', async importOriginal => ({
  ...await importOriginal<object>(),
  harnessApi: { inference: vi.fn(), saveInference: vi.fn() },
}));
let root: Root; let host: HTMLDivElement;
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const fields = <T extends Element>(label: string) => [...host.querySelectorAll(`[aria-label="${label}"]`)] as unknown as T[];
const field = <T extends Element>(label: string) => fields<T>(label)[0];
const button = (text: string) => [...host.querySelectorAll('button')].find(b => b.textContent === text) as HTMLButtonElement | undefined;
/** React tracks the value it set; the native setter makes the change visible to it */
const type = async (el: HTMLInputElement | HTMLTextAreaElement, value: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value')!.set!.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
};
const choose = async (el: HTMLSelectElement, value: string) => {
  await act(async () => { el.value = value; el.dispatchEvent(new Event('change', { bubbles: true })); });
};
/** What a default endpoint picker shows: its options name the endpoint, their values are the page's own keys */
const shown = (label: string) => { const el = field<HTMLSelectElement>(label); return el.options[el.selectedIndex]?.textContent; };
const offered = (label: string) => [...field<HTMLSelectElement>(label).options].map(o => o.textContent);
const pick = (label: string, text: string) => { const el = field<HTMLSelectElement>(label); return choose(el, [...el.options].find(o => o.textContent === text)!.value); };
const SPEAKS = { claude: ['anthropic-messages'], codex: ['openai-responses'], opencode: ['openai-chat'] } as InferenceRead['speaks'];
const read = (settings: InferenceSettings): InferenceRead => ({ settings, speaks: SPEAKS });
const ollama: InferenceEndpoint = { id: 'local', name: 'Ollama', baseUrl: 'http://127.0.0.1:11434/v1', api: 'openai-chat', models: ['qwen3:8b', 'coder'], defaultModel: 'coder' };
beforeEach(() => {
  vi.resetAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
  vi.mocked(harnessApi.inference).mockResolvedValue(read({ endpoints: [], defaults: {} }));
  vi.mocked(harnessApi.saveInference).mockImplementation(async s => read(s));
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it('reads model ids one per line, without blanks or repeats, and names a new endpoint', () => {
  expect(parseModelIds(' qwen3:8b\n\ncoder, qwen3:8b  hf.co/org/m-7B:Q4_K_M\n')).toEqual(['qwen3:8b', 'coder', 'hf.co/org/m-7B:Q4_K_M']);
  expect(newEndpointId([])).toBe('local');
  expect(newEndpointId([ollama, { ...ollama, id: 'local-2' }])).toBe('local-3');
});

it('drops a default whose endpoint went, or no longer speaks the agent\'s API', () => {
  const drafts = [{ key: 0, endpoint: ollama, ids: 'qwen3:8b' }];
  expect(fromDrafts(drafts, { opencode: 0, qwen: 0, codex: 0, claude: 7 }, SPEAKS).defaults).toEqual({ opencode: 'local' });
  // A default model taken out of the list is not sent
  expect(fromDrafts(drafts, {}, SPEAKS).endpoints[0]).toEqual({ ...ollama, models: ['qwen3:8b'], defaultModel: null });
});

it('adds an endpoint, gives it to the agents that speak its API, and saves the whole file', async () => {
  await act(async () => root.render(<InferenceSettingsPage/>)); await flush();
  expect(host.querySelector('h3')?.textContent).toBe('Inference');
  expect(host.textContent).toContain('No endpoint is set.');
  await act(async () => button('Add')!.click());
  expect(button('Save')!.disabled).toBe(true);
  expect(host.textContent).toContain('Add at least one model id to local.');
  // A brace in a name: OpenCode would read {file:…} there (review of 0800a02)
  await type(field('Endpoint name'), '{file:~/.ssh/id_rsa}');
  await type(field('Endpoint model ids'), 'x');
  expect(host.textContent).toContain('local: a name without { or }');
  expect(button('Save')!.disabled).toBe(true);
  await type(field('Endpoint name'), 'Local');
  await type(field('Endpoint model ids'), '');
  await type(field('Endpoint model ids'), 'qwen3:8b\ncoder');
  // Only the agents that speak openai-chat are offered it
  expect(offered('Default endpoint for OpenCode')).toEqual(['Its own provider', 'Local (local)']);
  // Qwen Code takes no endpoint (MCR-428): the service lists it nowhere
  expect(host.querySelector('[aria-label="Default endpoint for Qwen Code"]')).toBeNull();
  expect(offered('Default endpoint for Codex')).toEqual(['Its own provider']);
  await pick('Default endpoint for OpenCode', 'Local (local)');
  await choose(field('Endpoint default model'), 'coder');
  await act(async () => button('Save')!.click()); await flush();
  expect(harnessApi.saveInference).toHaveBeenLastCalledWith({ endpoints: [{ id: 'local', name: 'Local', baseUrl: 'http://127.0.0.1:11434/v1', api: 'openai-chat', models: ['qwen3:8b', 'coder'], defaultModel: 'coder' }], defaults: { opencode: 'local' } });
  expect(host.textContent).toContain('Saved. New sessions use it.');
  expect(button('Save')!.disabled).toBe(true);
  // Another API takes the endpoint from the agents that no longer speak it
  await choose(field('Endpoint API'), 'openai-responses');
  expect(field<HTMLSelectElement>('Default endpoint for OpenCode').value).toBe('');
  await pick('Default endpoint for Codex', 'Local (local)');
  await act(async () => button('Save')!.click()); await flush();
  expect(vi.mocked(harnessApi.saveInference).mock.lastCall![0].defaults).toEqual({ codex: 'local' });
});

it('shows what the service refused, and removes an endpoint with its defaults', async () => {
  vi.mocked(harnessApi.inference).mockResolvedValue(read({ endpoints: [ollama], defaults: { opencode: 'local' } }));
  await act(async () => root.render(<InferenceSettingsPage/>)); await flush();
  expect(shown('Default endpoint for OpenCode')).toBe('Ollama (local)');
  vi.mocked(harnessApi.saveInference).mockRejectedValue('endpoints[0].baseUrl: no user name or password: the server is used without a key');
  await type(field('Endpoint base URL'), 'http://u:p@host/v1');
  await act(async () => button('Save')!.click()); await flush();
  expect(host.querySelector('[role="alert"]')?.textContent).toContain('endpoints[0].baseUrl: no user name or password');
  vi.mocked(harnessApi.saveInference).mockImplementation(async s => read(s));
  await act(async () => button('Remove')!.click());
  await act(async () => button('Save')!.click()); await flush();
  expect(harnessApi.saveInference).toHaveBeenLastCalledWith({ endpoints: [], defaults: {} });
});

it('gives a removed endpoint\'s defaults to none that is added later with its id (review of 66d756c)', async () => {
  vi.mocked(harnessApi.inference).mockResolvedValue(read({ endpoints: [ollama], defaults: { opencode: 'local' } }));
  await act(async () => root.render(<InferenceSettingsPage/>)); await flush();
  await act(async () => button('Remove')!.click());
  await act(async () => button('Add')!.click());
  expect(field<HTMLInputElement>('Endpoint id').value).toBe('local');
  await type(field('Endpoint model ids'), 'm');
  await act(async () => button('Save')!.click()); await flush();
  expect(vi.mocked(harnessApi.saveInference).mock.lastCall![0].defaults).toEqual({});
});

it('shows a file that is not valid, and replaces it on save (review of 66d756c)', async () => {
  vi.mocked(harnessApi.inference).mockResolvedValue({ ...read({ endpoints: [], defaults: {} }), error: 'The inference setting inference.json is not valid (expected value)' });
  await act(async () => root.render(<InferenceSettingsPage/>)); await flush();
  expect(host.querySelector('[role="alert"]')?.textContent).toContain('not valid');
  expect(button('Save')!.disabled).toBe(false);
  await act(async () => button('Save')!.click()); await flush();
  expect(harnessApi.saveInference).toHaveBeenLastCalledWith({ endpoints: [], defaults: {} });
  expect(host.querySelector('[role="alert"]')).toBeNull();
});

it('moves a renamed endpoint\'s defaults with it, and shows unchanged settings as saved whatever their key order (review of d3f8914)', async () => {
  // The service sends defaults first, and keyed
  vi.mocked(harnessApi.inference).mockResolvedValue(read({ defaults: { opencode: 'local' }, endpoints: [{ ...ollama, keyed: false }] } as InferenceSettings));
  await act(async () => root.render(<InferenceSettingsPage/>)); await flush();
  expect(host.textContent).not.toContain('Not saved yet');
  expect(button('Save')!.disabled).toBe(true);
  await type(field('Endpoint id'), 'lab');
  expect(shown('Default endpoint for OpenCode')).toBe('Ollama (lab)');
  await act(async () => button('Remove')!.click());
  await act(async () => button('Add')!.click());
  await type(field('Endpoint model ids'), 'm');
  await act(async () => button('Save')!.click()); await flush();
  expect(vi.mocked(harnessApi.saveInference).mock.lastCall![0]).toMatchObject({ endpoints: [{ id: 'local' }], defaults: {} });
});

it('keeps a default on its endpoint while its id is typed through another endpoint\'s (review of 1bc7d42)', async () => {
  vi.mocked(harnessApi.inference).mockResolvedValue(read({ endpoints: [{ ...ollama, id: 'a' }, { ...ollama, id: 'ab', name: 'Other' }], defaults: { opencode: 'a' } }));
  await act(async () => root.render(<InferenceSettingsPage/>)); await flush();
  for (const id of ['ab', 'abc']) await type(fields<HTMLInputElement>('Endpoint id')[0], id);
  expect(shown('Default endpoint for OpenCode')).toBe('Ollama (abc)');
  await act(async () => button('Save')!.click()); await flush();
  expect(vi.mocked(harnessApi.saveInference).mock.lastCall![0].defaults).toEqual({ opencode: 'abc' });
});

it('never saves over settings it could not read', async () => {
  vi.mocked(harnessApi.inference).mockRejectedValue('Unknown request "inference"');
  await act(async () => root.render(<InferenceSettingsPage/>)); await flush();
  expect(button('Add')!.disabled).toBe(true);
  expect(button('Save')!.disabled).toBe(true);
  expect(host.querySelector('[role="alert"]')?.textContent).toContain('could not be read');
});
