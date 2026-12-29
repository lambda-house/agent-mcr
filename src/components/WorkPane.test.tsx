// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { WorkPanel, initialWork, refreshWork, useWork } from './WorkPane';
import { harnessApi } from '../utils/harness';
import { useReferenceLinks } from '../utils/referenceLinks';
import { openExternal, pickDirectory } from '../utils/tauri';
import { invoke } from '@tauri-apps/api/core';
import { useFeatures, type FeaturesStatus } from '../utils/features';
import type { WorkItem, WorkProject } from '../utils/work';
import { TYPING, forgetUnitStarts } from './units/UnitStart';
import { definition, shipped } from './units/fixture';

vi.mock('../utils/harness', async importOriginal => ({ ...await importOriginal<object>(), harnessApi: { work: vi.fn(), workItem: vi.fn(), workMemory: vi.fn(), workSignIn: vi.fn(), list: vi.fn() } }));
vi.mock('../utils/tauri', () => ({ isTauri: () => true, openExternal: vi.fn(), pickDirectory: vi.fn() }));
// The setting as the service would answer it, read when the pane first shows
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => { throw new Error('not read here'); }) }));
vi.mock('../utils/agent', () => ({ formatAge: () => 'just now' }));

const project: WorkProject = {
  state: 'ok', memory: 'mcr-agents', project: 'main', readAt: 1, matched: 6, omitted: 2, closedEarlier: 14, signIn: 'run-a:1',
  items: [
    { id: 'w-1', title: 'Ready one', kind: 'task', status: 'open', priority: 1, labels: ['jira:MCR-426'], created: 1 },
    { id: 'w-2', title: 'Taken one', kind: 'bug', status: 'open', priority: 2, labels: ['jira:mcr-2'], created: 1 },
    { id: 'w-3', title: 'Waiting one', kind: 'task', status: 'open', priority: 2, labels: ['jira:MCR-3/../x'], created: 1 },
    { id: 'w-4', title: 'Parked one', kind: 'task', status: 'open', priority: 3, disposition: 'parked', labels: [], created: 1 },
    { id: 'w-5', title: '<b>Closed</b> one', kind: 'task', status: 'closed', priority: 2, outcome: 'completed', labels: [], created: 1, closed: 2 },
  ],
  blocked: [
    { id: 'w-2', parked: false, waitingFor: [], claim: { holder: 'Claude Code (mcr-426)', since: 1, until: Date.now() + 20 * 60_000 }, gates: [], failed: [] },
    { id: 'w-3', parked: false, waitingFor: ['w-1'], claim: null, gates: [{ id: 'w-3:1', type: 'Approval', deadline: null }], failed: [] },
    { id: 'w-4', parked: true, waitingFor: [], claim: null, gates: [], failed: [] },
  ],
};

/** Settings → Links, as the page holds it */
const links = (site?: string, projects = ['MCR']) => useReferenceLinks.getState().loaded({ settings: { jira: site ? [{ site, projects }] : [], repos: [] } });

let root: Root; let host: HTMLDivElement;
/** The sign-in the service names (`work_sign_in`) */
const signedIn = (signIn: string) => vi.mocked(harnessApi.workSignIn).mockResolvedValue({ state: 'ok', memory: 'mcr-agents', signIn });
const flush = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); }); };
const type = async (el: HTMLInputElement, value: string) => {
  await act(async () => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(el, value); el.dispatchEvent(new Event('input', { bubbles: true })); });
};
const groups = () => [...host.querySelectorAll('[role="group"]')].map(g => [g.getAttribute('aria-label'), [...g.querySelectorAll('li')].map(li => li.querySelector('.hs-work-id')?.textContent)]);
const jiraLinks = () => [...host.querySelectorAll<HTMLButtonElement>('.hs-work-jira button')];
const rowOf = (id: string) => [...host.querySelectorAll('li')].find(li => li.querySelector('.hs-work-id')?.textContent === id)!;

beforeEach(() => {
  // Memory and the pane's own flag on, as with the Experimental preset (features.rs)
  useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [] } });
  vi.resetAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.appendChild(host); root = createRoot(host);
  localStorage.removeItem('hs-work-choice');
  localStorage.removeItem('hs-work-dropped');
  forgetUnitStarts();
  vi.mocked(harnessApi.work).mockResolvedValue(project);
  signedIn('run-a:1');
  useWork.setState(initialWork());
  vi.mocked(openExternal).mockResolvedValue(undefined);
  links('https://acme.atlassian.net');
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); links(); });

// What the pane can tell: not that the account changed (MCR-466). A restart of the service drops the project too
const DROPPED = 'The harness service was started again, or memory was connected again, since the project was chosen. The account may be another one, so the project is no longer read. Type it again to read it.';
// After a restart of the service only: the name waits in the box (MCR-777)
const OFFERED = 'The harness service was started again, or memory was connected again, since the project was chosen. The account may be another one, so the project is no longer read. Its name is still in the box: press Show to read it.';

describe('Work pane', () => {
  const click = async (label: string) => {
    await act(async () => [...host.querySelectorAll('button')].find(button => button.textContent === label)!.click());
    await flush();
  };

  const account = { state: 'ok' as const, signIn: 'run-a:1', project: 'main' };
  const env = 'environment:name=test';
  const release = 'release:commit=abc|environment=test';
  const commit = 'commit:sha=abc';
  const pr = 'pull_request:repository=example|number=1';
  const record = { last: Date.now(), ended: null, endedPartly: false, more: false, items: ['w-2'], related: [release], fields: { name: 'Test', running: 'abc' } };

  it('shows typed delivery records, follows refs and never derives pipeline state from a run', async () => {
    vi.mocked(harnessApi.workMemory)
      .mockResolvedValueOnce({ ...account, scope: 'environment', ids: [env] })
      .mockResolvedValueOnce({ ...account, scope: env, record })
      .mockResolvedValueOnce({ ...account, scope: release, record: { ...record, fields: { image: 'preview:1', status: 'live', run: '123' }, related: [commit] } })
      .mockResolvedValueOnce({ ...account, scope: commit, record: { ...record, fields: { sha: 'abc' }, related: [pr] } })
      .mockResolvedValueOnce({ ...account, scope: pr, record: { ...record, fields: { title: '<b>merged</b>', status: 'open' } } })
      .mockResolvedValueOnce({ ...account, scope: 'pipeline', ids: [] });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(host.querySelectorAll('.hs-work-board > [role="group"]')).toHaveLength(5);
    expect(harnessApi.workMemory).not.toHaveBeenCalled();
    await click('Environments');
    expect(harnessApi.workMemory).toHaveBeenLastCalledWith('main', 'run-a:1', env);
    expect(host.textContent).toContain('Running commit');
    expect(host.textContent).toContain('Latest entry');
    const filter = host.querySelector<HTMLInputElement>('[aria-label="Filter records"]')!;
    await type(filter, 'unrelated');
    expect(host.textContent).toContain('No matching records');
    await type(filter, 'test');
    expect(harnessApi.workMemory).toHaveBeenCalledTimes(2);
    await click('Release · commit=abc|environment=test');
    expect(host.querySelector('.hs-work-status')?.textContent).toBe('live');
    expect(host.textContent).toContain('preview:1');
    await click('Commit · sha=abc');
    await click('Pull request · repository=example|number=1');
    expect(host.textContent).toContain('<b>merged</b>');
    expect(host.querySelector('.hs-work-records b')).toBeNull();
    expect(host.querySelector('.hs-work-status')?.textContent).toBe('open');
    await click('Board · w-2');
    expect(host.querySelector('.hs-work-count')?.textContent).toBe('1 of 5 items');
    await click('Pipelines');
    expect(host.textContent).toContain('Memory has no pipeline records');
    expect(host.querySelector('.hs-work-status')).toBeNull();
  });

  it('reads related delivery records only when requested from a board item', async () => {
    vi.mocked(harnessApi.workItem).mockResolvedValue({ ...account, item: { id: 'w-2' }, claim: null, waitingFor: [], links: [], comments: [], commentsEarlier: 0 });
    const scope = 'work_item:project=main|id=w-2';
    vi.mocked(harnessApi.workMemory).mockResolvedValue({ ...account, scope, record: { ...record, fields: {}, items: [] } });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await act(async () => rowOf('w-2').querySelector('button')!.click()); await flush();
    expect(harnessApi.workMemory).not.toHaveBeenCalled();
    await click('Related records');
    expect(harnessApi.workMemory).toHaveBeenCalledWith('main', 'run-a:1', scope);
    expect(host.textContent).toContain('Release · commit=abc|environment=test');
  });

  // The review of MCR-798
  describe('delivery records', () => {
    const buttons = () => [...host.querySelectorAll<HTMLButtonElement>('button')];
    const button = (label: string) => buttons().find(b => b.textContent === label)!;
    const shas = (n: number) => Array.from({ length: n }, (_, i) => `commit:sha=c${i}`);
    const cards = () => [...host.querySelectorAll('.hs-work-records > li h3')].map(h => h.textContent);
    const count = () => host.querySelector('.hs-work-filter [role="status"]')?.textContent;
    const indexReads = () => vi.mocked(harnessApi.workMemory).mock.calls.filter(([, , scope]) => scope === 'commit').length;
    /** Memory with these commits; `fail` names the ones that can't be read */
    const memory = (ids: string[], fail: string[] = []) => vi.mocked(harnessApi.workMemory).mockImplementation(async (_project, _signIn, scope) => {
      if (fail.includes(scope)) throw new Error('refused ' + scope);
      return scope === 'commit' ? { ...account, scope, ids } : { ...account, scope, record: { ...record, fields: {}, related: [], items: [] } };
    });
    const commits = async () => { await act(async () => root.render(<WorkPanel/>)); await flush(); await click('Changes'); await click('Commits'); };
    beforeEach(() => { vi.mocked(harnessApi.workMemory).mockReset(); });

    it('says that memory has no record of an item or of a followed link, and shows another refusal as an error', async () => {
      vi.mocked(harnessApi.workItem).mockResolvedValue({ ...account, item: { id: 'w-2' }, claim: null, waitingFor: [], links: [], comments: [], commentsEarlier: 0 });
      vi.mocked(harnessApi.workMemory).mockImplementation(async (_project, _signIn, scope) => ({ ...account, scope, record: scope.startsWith('release') ? { ...record, related: [commit] } : null }));
      await act(async () => root.render(<WorkPanel/>)); await flush();
      await act(async () => rowOf('w-2').querySelector('button')!.click()); await flush();
      await click('Related records');
      expect(host.textContent).toContain('No related delivery records found.');
      expect(host.querySelector('[role="alert"]')).toBeNull();
      vi.mocked(harnessApi.workMemory).mockResolvedValueOnce({ ...account, scope: 'release', ids: [release] });
      await click('Releases');
      await click('Commit · sha=abc');
      expect(host.textContent).toContain('Not recorded in memory.');
      expect(host.querySelector('[role="alert"]')).toBeNull();
      vi.mocked(harnessApi.workMemory).mockRejectedValue(new Error('Memory refused memory_entity: not allowed'));
      await click('Refresh');
      expect(host.querySelector('[role="alert"]')?.textContent).toBe('Memory refused memory_entity: not allowed');
      expect(host.textContent).not.toContain('Not recorded in memory.');
    });

    it('shows the end that memory recorded beside the state', async () => {
      const at = Date.UTC(2026, 0, 3);
      // The day as memory wrote it, wherever the reader is
      const on = new Date(at).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' });
      const shown = async (part: object) => {
        vi.mocked(harnessApi.workMemory).mockImplementation(async (_project, _signIn, scope) => scope === 'release' ? { ...account, scope, ids: [release] } : { ...account, scope, record: { ...record, fields: { status: 'live' }, ...part } });
        await click('Board'); await click('Releases');
        return host.querySelector('.hs-work-status')?.textContent;
      };
      await act(async () => root.render(<WorkPanel/>)); await flush();
      expect(await shown({})).toBe('live');
      expect(await shown({ ended: at })).toBe(`live, ended ${on}`);
      expect(await shown({ ended: at, endedPartly: true })).toBe(`live, one entry ended ${on}`);
      expect(await shown({ ended: at, fields: {} })).toBe(`State ended ${on}`);
    });

    it('says when memory has more than a record shows', async () => {
      const says = 'Memory has more entries or links for this record than are shown here.';
      memory(shas(1));
      await commits();
      expect(host.textContent).not.toContain(says);
      vi.mocked(harnessApi.workMemory).mockImplementation(async (_project, _signIn, scope) => scope === 'commit' ? { ...account, scope, ids: shas(1) } : { ...account, scope, record: { ...record, more: true } });
      await click('Refresh');
      expect(host.textContent).toContain(says);
    });

    it('keeps the records it read beside one that failed, and stops after two failures in a row', async () => {
      memory(shas(4), ['commit:sha=c1']);
      await commits();
      expect(cards()).toEqual(['sha=c0', 'sha=c1', 'sha=c2', 'sha=c3']);
      expect([...host.querySelectorAll('[role="alert"]')].map(a => a.textContent)).toEqual(['refused commit:sha=c1']);
      expect(host.textContent).not.toContain('Reading commit records');
      memory(shas(5), ['commit:sha=c1', 'commit:sha=c2']);
      await click('Refresh');
      expect(cards()).toEqual(['sha=c0', 'sha=c1', 'sha=c2']);
      expect(host.textContent).toContain('The rest of this page was not read.');
      expect(harnessApi.workMemory).toHaveBeenLastCalledWith('main', 'run-a:1', 'commit:sha=c2');
    });

    it('takes every record away when memory is no longer connected', async () => {
      memory(shas(2));
      await commits();
      vi.mocked(harnessApi.workMemory).mockImplementation(async (_project, _signIn, scope) => scope === 'commit' ? { ...account, scope, ids: shas(2) } : { state: 'not_connected', memory: 'mcr-agents', project: 'main' });
      await click('Refresh');
      expect(cards()).toEqual([]);
      expect(host.querySelector('[role="alert"]')?.textContent).toContain('Memory is not connected.');
    });

    it('turns pages without reading the list again, keeps the filter and the focus, and stays inside a list that got shorter', async () => {
      memory(shas(17));
      await commits();
      const filter = host.querySelector<HTMLInputElement>('[aria-label="Filter records"]')!;
      await type(filter, 'sha');
      const press = async (label: string) => { button(label).focus(); await click(label); };
      await press('Next');
      expect([count(), cards()[0], indexReads()]).toEqual(['9–16 of 17', 'sha=c8', 1]);
      expect(document.activeElement).toBe(button('Next'));
      // The last page turns Next off: Previous takes the focus
      await press('Next');
      expect([count(), cards(), indexReads()]).toEqual(['17–17 of 17', ['sha=c16'], 1]);
      expect(document.activeElement).toBe(button('Previous'));
      expect(host.querySelector('[aria-label="Filter records"]')).toBe(filter);
      expect(filter.value).toBe('sha');
      memory(shas(10));
      await press('Refresh');
      expect([count(), cards(), indexReads()]).toEqual(['9–10 of 10', ['sha=c8', 'sha=c9'], 2]);
      expect(document.activeElement).toBe(button('Refresh'));
      memory(shas(5));
      await press('Refresh');
      expect([count(), cards().length]).toEqual(['1–5 of 5', 5]);
    });

    it('moves the focus into the view that a link opens, and leaves it on the view buttons', async () => {
      vi.mocked(harnessApi.workMemory).mockImplementation(async (_project, _signIn, scope) => scope === 'release' ? { ...account, scope, ids: [release] } : { ...account, scope, record: { ...record, related: [commit] } });
      await act(async () => root.render(<WorkPanel/>)); await flush();
      const press = async (label: string) => { button(label).focus(); await click(label); };
      await press('Releases');
      expect(document.activeElement).toBe(button('Releases'));
      await press('Commit · sha=abc');
      expect(document.activeElement?.getAttribute('aria-label')).toBe('Changes view');
      expect(document.activeElement!.textContent).toContain('sha=abc');
      await press('Board · w-2');
      expect(document.activeElement?.getAttribute('aria-label')).toBe('Board view');
    });
  });

  it('asks to check the name of a project without any item', async () => {
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, items: [], blocked: [], omitted: 0, closedEarlier: 0 });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(host.querySelector('.hs-empty')?.textContent).toBe('Project main of mcr-agents has no work items. Check the name, or select another view to see delivery records.');
  });

  it('drops the project when memory answers under a different account', async () => {
    vi.mocked(harnessApi.workMemory).mockResolvedValue({ ...account, signIn: 'other', scope: 'release', ids: [release] });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await click('Releases');
    expect(useWork.getState().project).toBeNull();
    expect(harnessApi.workMemory).toHaveBeenCalledTimes(1);
  });

  it('stops a page of reads on navigation and ignores late replies', async () => {
    let finish!: () => void;
    vi.mocked(harnessApi.workMemory)
      .mockResolvedValueOnce({ ...account, scope: 'environment', ids: [env, 'environment:name=prod'] })
      .mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve({ ...account, scope: env, record }); }));
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await click('Environments');
    await click('Board');
    await act(async () => finish());
    expect(harnessApi.workMemory).toHaveBeenCalledTimes(2);
    expect(groups()).toHaveLength(5);
  });

  it('shows the project by group, with who holds an item and what one waits for', async () => {
    await act(async () => root.render(<WorkPanel/>)); await flush();
    // The default project is bound to the sign-in there is before it is read
    expect(harnessApi.workSignIn).toHaveBeenCalledTimes(1);
    expect(harnessApi.work).toHaveBeenCalledWith('main', 'run-a:1');
    expect(groups()).toEqual([
      ['Ready', ['w-1']], ['In work', ['w-2']], ['Held', ['w-3']], ['Parked', ['w-4']], ['Closed in the last 7 days', ['w-5']],
    ]);
    expect(rowOf('w-2').textContent).toContain('held by Claude Code (mcr-426), claim ends in 20 min');
    expect(rowOf('w-2').textContent).not.toContain('not ready');
    expect(rowOf('w-3').textContent).toContain('waits for w-1 · gate w-3:1 (approval)');
    expect(rowOf('w-1').textContent).toContain('task · P1 · created just now');
    expect(rowOf('w-5').textContent).toContain('closed just now');
    // Memory's text is text: no element is made of it
    expect(rowOf('w-5').querySelector('b')).toBeNull();
    expect(rowOf('w-5').textContent).toContain('<b>Closed</b> one');
    expect(host.textContent).toContain('2 more items matched than were read. 14 items closed earlier are not shown.');
  });

  // MCR-433
  it('says which gate failed on an item in work, also when it waits for nothing', async () => {
    const [taken, ...rest] = project.blocked;
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, blocked: [{ ...taken, failed: ['w-2:1 timed out'] }, ...rest] });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(groups()[1]).toEqual(['In work', ['w-2']]);
    expect(rowOf('w-2').textContent).toContain('held by Claude Code (mcr-426), claim ends in 20 min · failed gate w-2:1 timed out');
  });

  it('links a strict jira key only, to the site Settings → Links names, and opens it in the browser', async () => {
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(jiraLinks().map(b => [b.textContent, b.title])).toEqual([['MCR-426', 'https://acme.atlassian.net/browse/MCR-426']]);
    expect(host.querySelector('a')).toBeNull();
    // Beside the row's button, not in it: a click opens the browser and not the row
    expect(jiraLinks()[0].closest('.hs-work-toggle')).toBeNull();
    await act(async () => jiraLinks()[0].click());
    expect(vi.mocked(openExternal).mock.calls).toEqual([['https://acme.atlassian.net/browse/MCR-426']]);
    expect(rowOf('w-1').querySelector('.hs-work-opened')).toBeNull();
    // A jira: label that is no key is no link: it shows as text
    expect(rowOf('w-2').querySelector('.hs-work-jira')).toBeNull();
    expect(rowOf('w-2').querySelector('.hs-work-jira-text')?.textContent).toBe('jira:mcr-2');
    expect(rowOf('w-3').querySelector('.hs-work-jira')).toBeNull();
    expect(rowOf('w-3').querySelector('.hs-work-jira-text')?.textContent).toBe('jira:MCR-3/../x');
  });

  it('shows a key as plain text while the setting names no site for it, and follows the setting', async () => {
    links();
    await act(async () => root.render(<WorkPanel/>)); await flush();
    const asText = () => { expect(jiraLinks()).toEqual([]); expect(rowOf('w-1').querySelector('span.hs-work-jira-text')?.textContent).toBe('MCR-426'); };
    asText();
    await act(async () => (rowOf('w-1').querySelector('.hs-work-jira-text') as HTMLElement).click());
    expect(openExternal).not.toHaveBeenCalled();
    // A site for another project is none for this key
    await act(async () => links('https://acme.atlassian.net', ['CORE']));
    asText();
    await act(async () => links('https://jira.example.com'));
    expect(jiraLinks().map(b => b.title)).toEqual(['https://jira.example.com/browse/MCR-426']);
    await act(async () => links());
    asText();
  });

  it('asks first about a site whose host is written outside ASCII, and says when the browser could not open', async () => {
    links('https://xn--tob-dma.example');
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await act(async () => jiraLinks()[0].click());
    expect(openExternal).not.toHaveBeenCalled();
    const dialog = document.querySelector('[role="alertdialog"]')!;
    expect(dialog.textContent).toContain('xn--tob-dma.example');
    vi.mocked(openExternal).mockRejectedValueOnce('no browser');
    await act(async () => [...dialog.querySelectorAll('button')].find(b => b.textContent === 'Open link')!.click());
    expect(vi.mocked(openExternal).mock.calls).toEqual([['https://xn--tob-dma.example/browse/MCR-426']]);
    expect(rowOf('w-1').querySelector('[role="alert"]')?.textContent).toBe('no browser');
  });

  it('opens a row with what work_show answers, as text', async () => {
    const shown: WorkItem = {
      state: 'ok', signIn: 'run-a:1', claim: { holder: 'Codex', until: Date.now() + 5 * 60_000 }, waitingFor: ['w-32'],
      item: { id: 'w-3', body: 'Run <script>alert(1)</script> now' },
      links: [{ from: 'w-32', kind: 'blocks', to: 'w-3' }],
      comments: [{ at: 1, by: 'Claude Code', text: 'Tried it' }], commentsEarlier: 3,
    };
    vi.mocked(harnessApi.workItem).mockResolvedValue(shown);
    await act(async () => root.render(<WorkPanel/>)); await flush();
    const toggle = rowOf('w-3').querySelector('button')!;
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    await act(async () => toggle.click()); await flush();
    expect(harnessApi.workItem).toHaveBeenCalledWith('main', 'w-3', 'run-a:1');
    const opened = rowOf('w-3').querySelector('.hs-work-opened')!;
    expect(opened.querySelector('script')).toBeNull();
    expect(opened.textContent).toContain('Run <script>alert(1)</script> now');
    expect(opened.textContent).toContain('Held by Codex, claim ends in 5 min');
    expect(opened.textContent).toContain('Waits for w-32');
    expect(opened.textContent).toContain('w-32 blocks w-3');
    expect(opened.textContent).toContain('3 earlier comments not shown');
    expect(opened.textContent).toContain('Tried it');
    expect(opened.querySelector('a')).toBeNull();
    await act(async () => toggle.click());
    expect(rowOf('w-3').querySelector('.hs-work-opened')).toBeNull();
  });

  // MCR-677
  it('offers a unit on an opened item only, with that item as memory gives it now, and only while the feature is on', async () => {
    const read = (status: string) => vi.mocked(harnessApi.workItem).mockResolvedValue({ state: 'ok', signIn: 'run-a:1', claim: null, waitingFor: [], item: { id: 'w-1', status }, links: [], comments: [], commentsEarlier: 0 });
    read('open');
    const starts = () => [...host.querySelectorAll('button')].filter(b => b.textContent === 'Start unit…');
    const units = async (on: boolean) => { await act(async () => useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [{ id: 'work-units', on }] } as unknown as FeaturesStatus })); await flush(); };
    await units(true);
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(starts()).toHaveLength(0);
    await act(async () => rowOf('w-1').querySelector<HTMLButtonElement>('.hs-work-toggle')!.click()); await flush();
    expect(starts()).toHaveLength(1);
    expect(rowOf('w-1').contains(starts()[0])).toBe(true);
    await units(false);
    expect(rowOf('w-1').querySelector('.hs-work-opened')).not.toBeNull();
    expect(starts()).toHaveLength(0);
    // The row still says open; the opened item was read later and is closed
    const toggle = async () => { await act(async () => rowOf('w-1').querySelector<HTMLButtonElement>('.hs-work-toggle')!.click()); await flush(); };
    await toggle();
    read('closed');
    await units(true);
    await toggle();
    expect(rowOf('w-1').textContent).toContain('main/w-1 is closed. Reopen it to start a unit on it.');
    expect(starts()).toHaveLength(0);
  });

  // MCR-795: a start from a Jira issue asks memory nothing
  it.each([
    ['memory switched off', [{ id: 'memory', on: false }], undefined],
    ['the pane switched off', [{ id: 'work', on: false }], undefined],
    ['memory not connected', [], { state: 'notConnected' }],
  ])('offers a unit from a Jira issue with %s', async (_, off, answer) => {
    if (answer) vi.mocked(harnessApi.work).mockResolvedValue(answer as never);
    const features = (on: boolean) => ({ status: { preset: 'alpha', chosen: true, features: [...off, { id: 'work-units', on }] } as unknown as FeaturesStatus });
    useFeatures.setState(features(true));
    await act(async () => root.render(<WorkPanel/>)); await flush();
    const start = () => [...host.querySelectorAll('button')].find(b => b.textContent === 'Start a unit from a Jira issue…');
    await act(async () => start()!.click()); await flush();
    expect(document.querySelector('[role=dialog]')!.textContent).toContain('The app does not check it: the lead reads it first');
    await act(async () => useFeatures.setState(features(false)));
    expect(document.querySelector('[role=dialog]')).toBeNull();
    expect(start()).toBeUndefined();
  });

  // MCR-677 with MCR-777: the rows are filtered and read again around a form that is open
  describe('with a start form open for an item', () => {
    const RUN = 'c'.repeat(32);
    const base = { commit: 'a'.repeat(40), date: '2026-12-27T10:00:00+01:00', subject: 'One', behind: 0 };
    const checked = { revision: 'saved1', base, digest: 'abc', charter: 'abc', optedIn: true, approved: true, blockers: [], limitations: [], runs: [], remote: 'https://github.com/acme/app', start: {}, manifest: { digest: 'e'.repeat(64), approved: {
      repository: { name: 'app', remote: 'https://github.com/acme/app' }, base: { branch: 'main', commit: 'a'.repeat(40), date: '2026-12-27T10:00:00+01:00' },
      checks: { localBuild: 'npm test', environment: 'test', pullRequestCi: { found: 'none' } }, members: { supervisor: { role: 'lead', agent: 'claude' } },
      limits: { engineersAtOnce: 3, engineers: 12, reviewRounds: 4, validatorsWithoutVerdict: 4 }, may: ['lead: push unit branches'], operatorOnly: ['release'], autoMode: { applies: false },
    } } };
    const claimed: WorkProject = { ...project, blocked: [...project.blocked, { id: 'w-1', parked: false, waitingFor: [], claim: { holder: 'Claude Code (lead)', since: 1, until: Date.now() + 20 * 60_000 }, gates: [], failed: [] }] };
    const form = () => document.querySelector<HTMLElement>('[role=dialog]')!;
    const press = async (label: string, within: HTMLElement = form()) => { await act(async () => [...within.querySelectorAll('button')].find(b => b.textContent === label)!.click()); await flush(); };
    const field = (label: string) => document.getElementById([...form().querySelectorAll('label')].find(l => l.textContent === label)!.htmlFor) as HTMLInputElement;
    const filter = async (text: string) => { await type(host.querySelector('input[aria-label="Filter items"]') as HTMLInputElement, text); await flush(); };
    const poll = async (answer: WorkProject) => { vi.mocked(harnessApi.work).mockResolvedValue(answer); await act(async () => { await refreshWork(); }); await flush(); };
    const rest = async () => { await act(async () => { await new Promise(resolve => setTimeout(resolve, TYPING + 50)); }); await flush(); };
    const group = () => rowOf('w-1').closest('[role="group"]')!.getAttribute('aria-label');
    const asked = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === 'unit_runtime').map(([, args]) => (args as { request: { action: string } }).request.action);
    let answers: Record<string, () => unknown>;

    beforeEach(async () => {
      useFeatures.setState({ status: { preset: 'alpha', chosen: true, features: [{ id: 'work-units', on: true }] } as unknown as FeaturesStatus });
      answers = { status: () => checked };
      vi.mocked(harnessApi.list).mockResolvedValue([]);
      vi.mocked(pickDirectory).mockResolvedValue('/repo');
      vi.mocked(harnessApi.workItem).mockResolvedValue({ state: 'ok', signIn: 'run-a:1', claim: null, waitingFor: [], item: { id: 'w-1', status: 'open' }, links: [], comments: [], commentsEarlier: 0 });
      vi.mocked(invoke).mockImplementation(async (command, args) => {
        if (command === 'units_load') return { yaml: shipped, revision: 'saved1' };
        if (command === 'units_preview') return { definition, gaps: [] };
        if (command === 'unit_default_base') return 'main';
        if (command === 'unit_runtime') return answers[(args as { request: { action: string } }).request.action]();
        throw new Error(command);
      });
      await act(async () => root.render(<WorkPanel/>)); await flush();
      await act(async () => rowOf('w-1').querySelector<HTMLButtonElement>('.hs-work-toggle')!.click()); await flush();
      await press('Start unit…', rowOf('w-1'));
      await press('Choose…');
      await type(field('Tests to pass'), 'npm test');
      await type(field('CI deploys to'), 'test');
      await rest();
      await press('Continue');
    });

    it('stays at its step with what was typed while the rows are filtered, moved, renamed and lost', async () => {
      const shown = form();
      await filter('Taken');
      await poll({ ...claimed, items: project.items.map(i => i.id === 'w-1' ? { ...i, title: 'Renamed one', labels: i.labels } : { ...i }) });
      vi.mocked(harnessApi.work).mockRejectedValueOnce(new Error('timed out'));
      await act(async () => { await refreshWork(); }); await flush();
      expect(form()).toBe(shown);
      expect(shown.textContent).toContain('lead: push unit branches');
      await press('Continue');
      expect(shown.textContent).toContain('The unit works on main/w-1 in app');
      expect(asked()).toEqual(['status', 'status']);
      // The label is a part of what was checked: another one is shown, and checked again
      await poll({ ...claimed, items: project.items.map(i => i.id === 'w-1' ? { ...i, labels: ['jira:MCR-9'] } : { ...i }) });
      expect(form()).toBe(shown);
      expect(field('Jira issue').value).toBe('MCR-9');
      expect(shown.textContent).not.toContain('The unit works on');
    });

    it('says what a start came to on a row that a poll moved meanwhile, and starts once', async () => {
      let give!: (value: unknown) => void;
      answers.start = () => new Promise(done => { give = done; });
      await press('Continue');
      await press('Start…');
      await poll(claimed);
      expect(group()).toBe('In work');
      const entry = () => [...rowOf('w-1').querySelectorAll('button')].find(b => b.textContent === 'Start unit…')!;
      expect(entry().disabled).toBe(true);
      expect(rowOf('w-1').textContent).toContain('A start for main/w-1 is on its way');
      const reads = vi.mocked(harnessApi.work).mock.calls.length;
      await act(async () => give({ ...checked, start: undefined, started: { runId: RUN, member: 'supervisor', session: '0123456789ab', willAsk: ['trust'] } })); await flush();
      expect(rowOf('w-1').textContent).toContain('Run cccccccc works on main/w-1. Its lead is session 0123456789ab. Folder trust was not recorded.');
      // The start took the item, so the rows are read again
      expect(vi.mocked(harnessApi.work).mock.calls.length).toBeGreaterThan(reads);
      expect(asked()).toEqual(['status', 'status', 'start']);
    });
  });

  it('reads a typed project and keeps it; a name that is not one is refused before asking', async () => {
    await act(async () => root.render(<WorkPanel/>)); await flush();
    const input = host.querySelector('input[aria-label="Project name"]') as HTMLInputElement;
    const form = host.querySelector('form[aria-label="Project"]') as HTMLFormElement;
    for (const name of ['../etc', 'Main', 'x'.repeat(41)]) {
      await type(input, name);
      await act(async () => form.requestSubmit()); await flush();
      expect(host.querySelector('[role="alert"]')?.textContent).toContain('lower-case letters');
    }
    await type(input, '../etc');
    await act(async () => form.requestSubmit()); await flush();
    expect(host.querySelector('[role="alert"]')?.textContent).toContain('lower-case letters');
    expect(harnessApi.work).toHaveBeenCalledTimes(1);
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, project: 'teob-lean', items: [], blocked: [], omitted: 0, closedEarlier: 3 });
    await type(input, ' teob-lean ');
    await act(async () => form.requestSubmit()); await flush();
    expect(harnessApi.work).toHaveBeenLastCalledWith('teob-lean', 'run-a:1');
    expect(JSON.parse(localStorage.getItem('hs-work-choice')!).project).toBe('teob-lean');
    expect(host.textContent).toContain('Project teob-lean has no open items and none closed in the last 7 days.');
    expect(host.textContent).toContain('3 items closed earlier are not shown.');
  });

  it('says when memory is not connected, and shows an error as one', async () => {
    vi.mocked(harnessApi.work).mockResolvedValue({ state: 'not_connected', memory: 'mcr-agents', project: 'main' });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(host.textContent).toContain('Memory is not connected. Connect it in Settings, Memory');
    expect(host.querySelector('[role="group"]')).toBeNull();
    vi.mocked(harnessApi.work).mockRejectedValue(new Error('The project’s items could not be read: The memory service could not be reached: timed out'));
    const input = host.querySelector('input[aria-label="Project name"]') as HTMLInputElement;
    await type(input, 'main');
    await act(async () => (host.querySelector('form[aria-label="Project"]') as HTMLFormElement).requestSubmit()); await flush();
    expect(host.querySelector('[role="alert"]')?.textContent).toContain('could not be reached: timed out');
  });

  it('says this app\'s last call on an item and the sessions naming it, as text, beside memory\'s holder; dropped with the rows at a change of sign-in (MCR-427)', async () => {
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, bound: {
      'w-2': { last: { session: 's1', name: '<i>worker</i>', verb: 'claim', at: 1 }, named: [{ session: 's2', name: 'lead' }] },
      'w-1': { last: { session: 's3', name: '', verb: 'comment', at: 1 } },
    } });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    const line = (id: string) => rowOf(id).querySelector('.hs-work-bound');
    expect(line('w-2')?.textContent).toBe('last call here: <i>worker</i>, claim, just now · assigned to lead');
    // Who holds it is memory's, as memory gave it
    expect(rowOf('w-2').textContent).toContain('held by Claude Code (mcr-426)');
    expect(line('w-1')?.textContent).toBe('last call here: s3, comment, just now');
    expect(line('w-3')).toBeNull();
    // Text, and no link or control of its own
    expect(rowOf('w-2').querySelector('i')).toBeNull();
    expect(line('w-2')!.querySelector('a, button')).toBeNull();
    // Another sign-in: rows and sessions go together
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, signIn: 'run-b:0', bound: { 'w-2': { last: { session: 's9', name: 'other', verb: 'claim', at: 1 } } } });
    await act(async () => { await refreshWork(); }); await flush();
    expect(host.querySelector('.hs-work-bound')).toBeNull();
    expect(host.textContent).not.toContain('worker');
  });

  it('drops the project and its opened row when a read answers under another sign-in', async () => {
    signedIn('run-a:0');
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, signIn: 'run-a:0' });
    vi.mocked(harnessApi.workItem).mockResolvedValue({ state: 'ok', signIn: 'run-a:0', item: { id: 'w-1', body: 'first account' }, claim: null, waitingFor: [], links: [], comments: [], commentsEarlier: 0 });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await act(async () => rowOf('w-1').querySelector('button')!.click()); await flush();
    expect(rowOf('w-1').textContent).toContain('first account');
    // The same project, ids and groups, read under another sign-in: the service started again, its number 0 again
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, signIn: 'run-b:0', readAt: 2 });
    await act(async () => { await refreshWork(); }); await flush();
    expect(host.querySelector('[role="group"]')).toBeNull();
    expect(host.textContent).not.toContain('first account');
    expect(host.textContent).toContain(DROPPED);
  });

  it('shows nothing of an opened row read under another sign-in, and reads nothing more', async () => {
    signedIn('run-a:0');
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, signIn: 'run-a:0' });
    // Another account was connected before the next poll, on another run of the service with the same number: the row is opened under it
    vi.mocked(harnessApi.workItem).mockResolvedValue({ state: 'ok', signIn: 'run-b:0', item: { id: 'w-1', body: 'other account' }, claim: null, waitingFor: [], links: [], comments: [{ text: 'theirs' }], commentsEarlier: 0 });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    const reads = vi.mocked(harnessApi.work).mock.calls.length;
    await act(async () => rowOf('w-1').querySelector('button')!.click()); await flush();
    // The row asks under its rows' sign-in
    expect(harnessApi.workItem).toHaveBeenLastCalledWith('main', 'w-1', 'run-a:0');
    expect(host.textContent).not.toContain('other account');
    expect(host.textContent).not.toContain('theirs');
    expect(vi.mocked(harnessApi.work).mock.calls.length).toBe(reads);
  });

  // Review 19220 P2: a project is read only under the sign-in it was chosen under
  const choose = async (name: string) => {
    await type(host.querySelector('input[aria-label="Project name"]') as HTMLInputElement, name);
    await act(async () => (host.querySelector('form[aria-label="Project"]') as HTMLFormElement).requestSubmit()); await flush();
  };
  const sent = () => vi.mocked(harnessApi.work).mock.calls.map(c => c[0]);

  it('drops the project chosen under one sign-in when a row says the sign-in changed, and lists nothing until one is chosen', async () => {
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, signIn: 'run-a:1' });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    // Account A chooses its own project
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, project: 'a-secret-plan', signIn: 'run-a:1' });
    await choose('a-secret-plan');
    expect(host.textContent).toContain('Ready one');
    // Account B connects; A's row is opened under B
    signedIn('run-a:2');
    vi.mocked(harnessApi.workItem).mockResolvedValue({ state: 'changed', memory: 'mcr-agents', project: 'a-secret-plan' });
    const before = sent().length;
    await act(async () => rowOf('w-1').querySelector('button')!.click()); await flush();
    expect(host.textContent).not.toContain('Ready one');
    expect(host.textContent).toContain(DROPPED);
    // A's project is not listed under B, now or at the next look, and is not kept
    await act(async () => { await refreshWork(); }); await flush();
    expect(sent().length).toBe(before);
    expect(localStorage.getItem('hs-work-choice') ?? '').not.toContain('a-secret-plan');
    expect((host.querySelector('input[aria-label="Project name"]') as HTMLInputElement).value).toBe('');
    // B chooses a project: bound to B's sign-in, which the pane looked up after the drop, read as B's from now on
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, signIn: 'run-a:2' });
    await choose('main');
    expect(sent().slice(before)).toEqual(['main']);
    expect(harnessApi.work).toHaveBeenLastCalledWith('main', 'run-a:2');
    expect(host.textContent).toContain('Ready one');
  });

  it('drops the project when the service says it was chosen under another sign-in, and polls nothing more', async () => {
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, project: 'a-secret-plan', signIn: 'run-a:1' });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await choose('a-secret-plan');
    // The next look names the sign-in the project was chosen under; the service says it changed
    vi.mocked(harnessApi.work).mockResolvedValue({ state: 'changed', memory: 'mcr-agents', project: 'a-secret-plan' });
    await act(async () => { await refreshWork(); }); await flush();
    expect(harnessApi.work).toHaveBeenLastCalledWith('a-secret-plan', 'run-a:1');
    expect(host.textContent).not.toContain('Ready one');
    expect(host.textContent).toContain(DROPPED);
    const before = sent().length;
    await act(async () => { await refreshWork(); }); await flush();
    expect(sent().length).toBe(before);
    expect(localStorage.getItem('hs-work-choice') ?? '').not.toContain('a-secret-plan');
  });

  // MCR-777: a project of about 300 items
  describe('with 309 items read', () => {
    const large: WorkProject = {
      ...project, matched: 330, omitted: 0, closedEarlier: 21, blocked: [],
      items: Array.from({ length: 309 }, (_, n) => ({
        id: `w-${n + 1}`, title: `Item ${n + 1}${n % 100 === 4 ? ' about the backup' : ''}`, kind: 'task', priority: 2, created: 1,
        ...n < 210 ? { status: 'open' } : { status: 'closed', closed: 1000 - n },
        labels: [`jira:DEMO-${1000 + n}`, `jira-status:${n === 4 ? 'in-progress' : 'to-do'}`],
      })),
    };
    const filter = () => host.querySelector('input[aria-label="Filter items"]') as HTMLInputElement;
    const visible = () => [...host.querySelectorAll('.hs-work li')].filter(li => !li.closest('[hidden]')).map(li => li.querySelector('.hs-work-id')?.textContent);
    const heads = () => [...host.querySelectorAll('[role="group"]')].filter(g => !g.closest('[hidden]')).map(g => g.querySelector('h3')?.textContent);
    const count = () => host.querySelector('.hs-work-count')?.textContent;
    const show = async () => { vi.mocked(harnessApi.work).mockResolvedValue(large); await act(async () => root.render(<WorkPanel/>)); await flush(); };

    it('filters the rows it has read, says how many of how many are shown, and reads nothing for it', async () => {
      await show();
      expect(visible().length).toBe(309);
      expect(heads()).toEqual(['Ready210', 'In work0', 'Held0', 'Parked0', 'Closed in the last 7 days99']);
      expect(count()).toBe('309 items');
      const reads = vi.mocked(harnessApi.work).mock.calls.length;
      await type(filter(), 'backup');
      expect(visible()).toEqual(['w-5', 'w-105', 'w-205', 'w-305']);
      expect(count()).toBe('4 of 309 items');
      expect(heads()).toEqual(['Ready3 of 210', 'Closed in the last 7 days1 of 99']);
      // What was not read was not searched either
      expect(host.textContent).toContain('21 items closed earlier are not shown. The filter looks only at the items read.');
      await type(filter(), 'demo-1104');
      expect(visible()).toEqual(['w-105']);
      expect(heads()).toEqual(['Ready1 of 210']);
      await type(filter(), 'no such thing');
      expect(visible()).toEqual([]);
      expect(count()).toBe('0 of 309 items');
      await type(filter(), '');
      expect(visible().length).toBe(309);
      expect(count()).toBe('309 items');
      expect(vi.mocked(harnessApi.work).mock.calls.length).toBe(reads);
      expect(harnessApi.workItem).not.toHaveBeenCalled();
    });

    it('keeps an opened row read while the filter hides it', async () => {
      vi.mocked(harnessApi.workItem).mockResolvedValue({ state: 'ok', signIn: 'run-a:1', item: { id: 'w-1', body: 'its text' }, claim: null, waitingFor: [], links: [], comments: [], commentsEarlier: 0 });
      await show();
      await act(async () => rowOf('w-1').querySelector('button')!.click()); await flush();
      expect(harnessApi.workItem).toHaveBeenCalledTimes(1);
      await type(filter(), 'backup');
      expect(visible()).not.toContain('w-1');
      await type(filter(), 'no such thing');
      expect(heads()).toEqual([]);
      await type(filter(), ''); await flush();
      expect(rowOf('w-1').textContent).toContain('its text');
      expect(harnessApi.workItem).toHaveBeenCalledTimes(1);
    });

    it('keeps the filter over a poll and a failed read, and clears it with another project', async () => {
      await show();
      await type(filter(), 'backup');
      await act(async () => { await refreshWork(); }); await flush();
      expect(count()).toBe('4 of 309 items');
      vi.mocked(harnessApi.work).mockRejectedValueOnce(new Error('timed out'));
      await act(async () => { await refreshWork(); }); await flush();
      expect(filter()).toBeNull();
      await act(async () => { await refreshWork(); }); await flush();
      expect([filter().value, count()]).toEqual(['backup', '4 of 309 items']);
      vi.mocked(harnessApi.work).mockResolvedValue({ ...large, project: 'teob-lean' });
      await type(host.querySelector('input[aria-label="Project name"]') as HTMLInputElement, 'teob-lean');
      await act(async () => (host.querySelector('form[aria-label="Project"]') as HTMLFormElement).requestSubmit()); await flush();
      expect([filter().value, count()]).toEqual(['', '309 items']);
    });

    it('says that Jira has an item in progress, apart from who holds it in memory', async () => {
      await show();
      const said = rowOf('w-5').querySelector('.hs-work-jira-state')!;
      expect(said.textContent).toBe('In progress in Jira');
      // Where it is from, and that it is no claim
      expect(said.getAttribute('title')).toBe('From the label jira-status:in-progress, as it was when the item was imported or last updated. It does not say that anyone holds the item in memory.');
      // It stays ready in memory: a label moves no row
      expect(rowOf('w-5').closest('[role="group"]')?.getAttribute('aria-label')).toBe('Ready');
      expect(rowOf('w-5').textContent).not.toContain('held by');
      expect(host.querySelectorAll('.hs-work-jira-state').length).toBe(1);
    });
  });

  it('has no filter over a project without items', async () => {
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, items: [], blocked: [] });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(host.querySelector('input[aria-label="Filter items"]')).toBeNull();
  });

  // MCR-777: the name only, in the box; the sign-in rule of review 19220 stays
  describe('after a restart of the service', () => {
    const box = () => host.querySelector('input[aria-label="Project name"]') as HTMLInputElement;
    const restart = async () => {
      vi.mocked(harnessApi.work).mockResolvedValue({ ...project, project: 'teob-lean' });
      await act(async () => root.render(<WorkPanel/>)); await flush();
      await choose('teob-lean');
      vi.mocked(harnessApi.work).mockResolvedValue({ state: 'changed', memory: 'mcr-agents', project: 'teob-lean' });
    };

    it('offers the last project in the box and reads it only at Show, under the sign-in there is now', async () => {
      await restart();
      signedIn('run-b:0');
      // The app started again too: the pane begins with what it kept
      await act(async () => root.render(null));
      useWork.setState(initialWork());
      await act(async () => root.render(<WorkPanel/>)); await flush();
      expect(host.querySelector('[role="group"]')).toBeNull();
      expect(box().value).toBe('teob-lean');
      expect(host.textContent).toContain(OFFERED);
      const before = sent().length;
      await act(async () => { await refreshWork(); }); await flush();
      // And at one more start without a choice: still offered, still not read
      await act(async () => root.render(null));
      useWork.setState(initialWork());
      await act(async () => root.render(<WorkPanel/>)); await flush();
      expect(box().value).toBe('teob-lean');
      expect(sent().length).toBe(before);
      expect(JSON.parse(localStorage.getItem('hs-work-choice')!)).toEqual({ project: null });
      vi.mocked(harnessApi.work).mockResolvedValue({ ...project, project: 'teob-lean', signIn: 'run-b:0' });
      await act(async () => (host.querySelector('form[aria-label="Project"]') as HTMLFormElement).requestSubmit()); await flush();
      expect(vi.mocked(harnessApi.work).mock.calls.slice(before)).toEqual([['teob-lean', 'run-b:0']]);
      expect(host.textContent).toContain('Ready one');
      // Chosen again: nothing is left to offer
      expect(localStorage.getItem('hs-work-dropped')).toBeNull();
    });

    it('offers nothing after another sign-in on the same run', async () => {
      await restart();
      signedIn('run-a:2');
      await act(async () => { await refreshWork(); }); await flush();
      expect(box().value).toBe('');
      expect(host.textContent).toContain(DROPPED);
      expect(JSON.stringify({ ...localStorage })).not.toContain('teob-lean');
    });

    it('leaves a name typed before the sign-in is known, and offers the last one again to an empty box only', async () => {
      await restart();
      vi.mocked(harnessApi.workSignIn).mockResolvedValue({ state: 'not_connected', memory: 'mcr-agents', project: '' });
      await act(async () => { await refreshWork(); }); await flush();
      expect(box().value).toBe('');
      await type(box(), 'demo');
      signedIn('run-b:0');
      await act(async () => { await refreshWork(); }); await flush();
      expect(box().value).toBe('demo');
      expect(host.textContent).toContain(DROPPED);
    });
  });

  it('keeps the chosen project with the sign-in it was chosen under', async () => {
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, project: 'teob-lean', signIn: 'run-a:1' });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await choose('teob-lean');
    expect(JSON.parse(localStorage.getItem('hs-work-choice')!)).toEqual({ project: 'teob-lean', signIn: 'run-a:1' });
    // A pane opened later asks for it under that sign-in only
    useWork.setState(initialWork());
    expect(useWork.getState()).toMatchObject({ project: 'teob-lean', chosenUnder: 'run-a:1' });
  });

  it('shows no rows of an earlier read once a read fails', async () => {
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(host.querySelectorAll('[role="group"]').length).toBe(5);
    vi.mocked(harnessApi.work).mockRejectedValue(new Error('The project’s items could not be read: timed out'));
    await act(async () => (host.querySelector('form[aria-label="Project"]') as HTMLFormElement).requestSubmit()); await flush();
    expect(host.querySelector('[role="group"]')).toBeNull();
    expect(host.querySelector('[role="alert"]')?.textContent).toContain('timed out');
  });

  // MCR-431: the pane has a flag of its own beside memory's, and needs both
  const flags = (memory: boolean, work: boolean): FeaturesStatus => ({ preset: 'stable', chosen: true, features: [
    { id: 'memory', channel: 'alpha', label: 'Memory for agents', summary: '', on: memory, inUse: false, own: null },
    { id: 'work', channel: 'alpha', label: 'Work pane', summary: '', on: work, inUse: false, own: null },
  ] });
  const setFlags = (memory: boolean, work: boolean) => act(async () => useFeatures.setState({ status: flags(memory, work) }));
  const offNotes = () => [...host.querySelectorAll('.hs-feature-off strong')].map(e => e.textContent);

  it.each([
    ['memory is off', false, true, ['Memory for agents']],
    ['its own flag is off', true, false, ['Work pane']],
    ['both are off', false, false, ['Memory for agents', 'Work pane']],
  ])('shows an off note for what is missing in place of its body while %s, and asks nothing', async (_, memory, work, notes) => {
    await setFlags(memory, work);
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(host.querySelector('section[aria-label="Work"]')).not.toBeNull();
    expect(offNotes()).toEqual(notes);
    expect(host.querySelector('form[aria-label="Project"]')).toBeNull();
    expect(harnessApi.work).not.toHaveBeenCalled();
    expect(harnessApi.workSignIn).not.toHaveBeenCalled();
  });

  it('is switched on from its two off notes, one after the other, and reads only then', async () => {
    let [memory, work] = [false, false];
    await setFlags(memory, work);
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd !== 'features_set') throw new Error('not read here');
      const { change } = args as { change: { id: string; on: boolean } };
      if (change.id === 'memory') memory = change.on; else if (change.id === 'work') work = change.on;
      return flags(memory, work);
    });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    const turnOn = async () => { await act(async () => host.querySelector<HTMLButtonElement>('.hs-feature-off button')!.click()); await flush(); };
    await turnOn();
    expect(offNotes()).toEqual(['Work pane']);
    expect(harnessApi.workSignIn).not.toHaveBeenCalled();
    await turnOn();
    expect(offNotes()).toEqual([]);
    expect(harnessApi.work).toHaveBeenCalledWith('main', 'run-a:1');
  });

  it('stops reading when its flag goes off, and shows the chosen project again when it is back on', async () => {
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, project: 'teob-lean' });
    // The poll's clock alone, from its start: `flush` keeps the real one
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      await setFlags(true, true);
      await act(async () => root.render(<WorkPanel/>)); await flush();
      await choose('teob-lean');
      vi.mocked(harnessApi.work).mockClear();
      await act(async () => { vi.advanceTimersByTime(30_000); }); await flush();
      expect(harnessApi.work).toHaveBeenCalledTimes(1);
      vi.mocked(harnessApi.work).mockClear();
      await setFlags(true, false);
      expect(offNotes()).toEqual(['Work pane']);
      await act(async () => { vi.advanceTimersByTime(120_000); }); await flush();
      expect(harnessApi.work).not.toHaveBeenCalled();
      await setFlags(true, true); await flush();
      expect(vi.mocked(harnessApi.work).mock.calls).toEqual([['teob-lean', 'run-a:1']]);
      expect(host.querySelector<HTMLInputElement>('input[aria-label="Project name"]')!.value).toBe('teob-lean');
      expect(groups().length).toBe(5);
    } finally { vi.useRealTimers(); }
  });

  it('does not go on to read memory when its flag goes off while the sign-in is looked up', async () => {
    let lookedUp!: () => void;
    vi.mocked(harnessApi.workSignIn).mockImplementationOnce(() => new Promise(resolve => { lookedUp = () => resolve({ state: 'ok', memory: 'mcr-agents', signIn: 'run-a:1' }); }));
    await setFlags(true, true);
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await setFlags(true, false);
    await act(async () => lookedUp()); await flush();
    expect(harnessApi.work).not.toHaveBeenCalled();
    await setFlags(true, true); await flush();
    expect(harnessApi.work).toHaveBeenCalledWith('main', 'run-a:1');
  });

  it.each([['memory', false, true], ['its own flag', true, false]])('does not read memory after it was closed during the look-up and %s went off', async (_, memory, work) => {
    let lookedUp!: () => void;
    vi.mocked(harnessApi.workSignIn).mockImplementationOnce(() => new Promise(resolve => { lookedUp = () => resolve({ state: 'ok', memory: 'mcr-agents', signIn: 'run-a:1' }); }));
    await setFlags(true, true);
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await act(async () => root.render(null));
    await setFlags(memory, work);
    await act(async () => lookedUp()); await flush();
    expect(harnessApi.work).not.toHaveBeenCalled();
  });

  it('takes no answer of a read that was on its way when its flag went off', async () => {
    let answered!: () => void;
    vi.mocked(harnessApi.work).mockImplementationOnce(() => new Promise(resolve => { answered = () => resolve({ state: 'changed', memory: 'mcr-agents', project: 'main' }); }));
    await setFlags(true, true);
    await act(async () => root.render(<WorkPanel/>)); await flush();
    await setFlags(true, false);
    await act(async () => answered()); await flush();
    expect(useWork.getState()).toMatchObject({ project: 'main', dropped: false });
  });

  // Review round 8 P2, the exact sequence
  it('binds a project chosen while no rows show to the sign-in it knows, so a poll after another sign-in never reads it unbound', async () => {
    // The service as it decides: A's sign-in until B connects; a read under another, or none, is `changed`
    let current = 'run-a:1';
    let failing = false;
    vi.mocked(harnessApi.workSignIn).mockImplementation(async () => ({ state: 'ok', memory: 'mcr-agents', signIn: current }));
    vi.mocked(harnessApi.work).mockImplementation(async (name: string, signIn?: string) => {
      if (signIn !== current) return { state: 'changed', memory: 'mcr-agents', project: name };
      if (failing) throw new Error('The project’s items could not be read: timed out');
      return { ...project, project: name, signIn: current };
    });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    expect(host.textContent).toContain('Ready one');
    // (1) A poll fails: the rows go, the sign-in the pane knows stays
    failing = true;
    await act(async () => { await refreshWork(); }); await flush();
    expect(host.querySelector('[role="group"]')).toBeNull();
    // (2) A chooses another project; its first read fails too. It is bound to A's sign-in before it is kept or read
    await choose('a-secret-plan');
    expect(harnessApi.work).toHaveBeenLastCalledWith('a-secret-plan', 'run-a:1');
    expect(JSON.parse(localStorage.getItem('hs-work-choice')!)).toEqual({ project: 'a-secret-plan', signIn: 'run-a:1' });
    // (3) B connects
    current = 'run-b:2'; failing = false;
    // (4) The next poll names A's sign-in: the service says changed, and the pane drops the project
    await act(async () => { await refreshWork(); }); await flush();
    expect(harnessApi.work).toHaveBeenLastCalledWith('a-secret-plan', 'run-a:1');
    expect(vi.mocked(harnessApi.work).mock.calls.every(([, signIn]) => typeof signIn === 'string' && signIn !== '')).toBe(true);
    expect(host.textContent).not.toContain('Ready one');
    // B is on another run of the service: the name is offered (MCR-777), and nothing is read
    expect(host.textContent).toContain(OFFERED);
    const before = sent().length;
    await act(async () => { await refreshWork(); }); await flush();
    expect(sent().length).toBe(before);
    expect(localStorage.getItem('hs-work-choice') ?? '').not.toContain('a-secret-plan');
  });

  it('takes no choice it cannot bind to a sign-in', async () => {
    await act(async () => root.render(<WorkPanel/>)); await flush();
    vi.mocked(harnessApi.workItem).mockResolvedValue({ state: 'changed', memory: 'mcr-agents', project: 'main' });
    // Dropped: the pane asks the service for the sign-in a next choice is bound to; memory is not connected
    vi.mocked(harnessApi.workSignIn).mockResolvedValue({ state: 'not_connected', memory: 'mcr-agents', project: '' });
    await act(async () => rowOf('w-1').querySelector('button')!.click()); await flush();
    expect((host.querySelector('form[aria-label="Project"] button[type="submit"]') as HTMLButtonElement).disabled).toBe(true);
    const before = vi.mocked(harnessApi.work).mock.calls.length;
    await choose('teob-lean');
    expect(vi.mocked(harnessApi.work).mock.calls.length).toBe(before);
    expect(localStorage.getItem('hs-work-choice') ?? '').not.toContain('teob-lean');
    expect(host.textContent).toContain('Memory is not connected');
  });

  // Review round 9 P2: the sign-in is known before a typed name can be submitted, and taken at the submit
  it('takes no typed name until it knows the sign-in, and binds it to the one it holds at the submit', async () => {
    // A pane whose project was dropped: it looks up the sign-in a next choice is bound to; the lookup is still out
    localStorage.setItem('hs-work-choice', JSON.stringify({ project: null }));
    useWork.setState(initialWork());
    let lookedUp!: (signIn: string) => void;
    vi.mocked(harnessApi.workSignIn).mockImplementationOnce(() => new Promise(resolve => { lookedUp = signIn => resolve({ state: 'ok', memory: 'mcr-agents', signIn }); }));
    vi.mocked(harnessApi.work).mockResolvedValue({ ...project, project: 'a-secret-plan', signIn: 'run-a:1' });
    await act(async () => root.render(<WorkPanel/>)); await flush();
    const form = host.querySelector('form[aria-label="Project"]') as HTMLFormElement;
    const button = form.querySelector('button[type="submit"]') as HTMLButtonElement;
    await type(host.querySelector('input[aria-label="Project name"]') as HTMLInputElement, 'a-secret-plan');
    expect(button.disabled).toBe(true);
    // Submitted anyway (Enter): nothing is kept or read
    await act(async () => form.requestSubmit()); await flush();
    expect(harnessApi.work).not.toHaveBeenCalled();
    expect(localStorage.getItem('hs-work-choice') ?? '').not.toContain('a-secret-plan');
    // A's sign-in comes: Show can submit
    await act(async () => lookedUp('run-a:1')); await flush();
    expect(button.disabled).toBe(false);
    // B connects from now on: a lookup made after the click would name B
    signedIn('run-b:2');
    await act(async () => form.requestSubmit()); await flush();
    // The name is bound to the sign-in held at the submit; the service refuses it if that changed since
    expect(harnessApi.work).toHaveBeenCalledTimes(1);
    expect(harnessApi.work).toHaveBeenCalledWith('a-secret-plan', 'run-a:1');
    expect(JSON.parse(localStorage.getItem('hs-work-choice')!)).toEqual({ project: 'a-secret-plan', signIn: 'run-a:1' });
  });
});
