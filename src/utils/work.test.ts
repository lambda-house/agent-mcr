// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import type { ReferenceRules } from './terminalLinks';
import { workUrl, boundText, filterWords, forgetDropped, inProgressInJira, jiraKey, jiraUrl, keepChoice, keepDropped, keptChoice, matchesFilter, offeredProject, waitsFor, workGroups, type WorkProject, type WorkRow } from './work';

const row = (id: string, extra: Partial<WorkRow> = {}): WorkRow => ({ id, title: `Title ${id}`, kind: 'task', status: 'open', priority: 2, labels: [], created: 1, ...extra });
const why = (id: string, extra = {}) => ({ id, parked: false, waitingFor: [], claim: null, gates: [], failed: [], ...extra });

describe('work groups', () => {
  it('puts each item in one group: ready, in work, held, parked, closed', () => {
    const project: WorkProject = {
      state: 'ok', memory: 'mcr-agents', project: 'main', readAt: 10, matched: 7, omitted: 0, closedEarlier: 0,
      items: [row('w-1'), row('w-2'), row('w-3'), row('w-4', { disposition: 'parked' }), row('w-5', { status: 'closed', closed: 5 }), row('w-6', { status: 'closed', closed: 8 }), row('w-7', { disposition: 'parked' })],
      // A claimed item is in work even while it also waits; a parked one that is claimed too
      blocked: [why('w-2', { claim: { holder: 'Codex', until: 20 }, waitingFor: ['w-1'] }), why('w-3', { waitingFor: ['w-1'] }), why('w-4', { parked: true }), why('w-7', { parked: true, claim: { holder: 'Claude' } })],
    };
    const groups = workGroups(project);
    const ids = (key: keyof typeof groups) => groups[key].map(l => l.row.id);
    expect(ids('ready')).toEqual(['w-1']);
    expect(ids('inWork')).toEqual(['w-2', 'w-7']);
    expect(ids('held')).toEqual(['w-3']);
    expect(ids('parked')).toEqual(['w-4']);
    // Newest closed first
    expect(ids('closed')).toEqual(['w-6', 'w-5']);
  });

  it('says what a held item waits for', () => {
    expect(waitsFor(why('w-3', { waitingFor: ['w-1', 'w-2'], gates: [{ id: 'w-3:1', type: 'Approval' }], failed: ['w-3:2 timed out'] })))
      .toBe('waits for w-1, w-2 · gate w-3:1 (approval) · failed gate w-3:2 timed out');
    expect(waitsFor(why('w-3'))).toBe('not ready');
  });
});

// MCR-777
describe('work filter', () => {
  const item = row('w-12', { title: 'Rotate the backup Key', labels: ['jira:DEMO-7', 'jira-status:in-progress', 'storage'] });
  const matches = (text: string, of = item) => matchesFilter(of, filterWords(text));

  it('finds a row by its id, Jira key, title or label, in any case', () => {
    for (const text of ['w-12', 'W-12', 'demo-7', 'DEMO-7', 'backup key', 'stor', 'in-progress', '  key  ']) expect(matches(text), text).toBe(true);
    for (const text of ['w-13', 'DEMO-8', 'network']) expect(matches(text), text).toBe(false);
  });

  it('takes every word, each found anywhere in the row, and nothing else of it', () => {
    expect(matches('storage rotate demo-7')).toBe(true);
    expect(matches('storage network')).toBe(false);
    // The kind, the source and the outcome are not searched: the field names what is
    expect(matches('task')).toBe(false);
    expect(matches('elsewhere', row('w-1', { source: 'elsewhere', outcome: 'elsewhere' }))).toBe(false);
    // A word is text, never a pattern, and never found across two fields
    expect(matches('.*')).toBe(false);
    expect(matches('w-12rotate')).toBe(false);
    expect(matches('x', { id: 'w-1', labels: [] })).toBe(false);
  });

  it('is none while it holds no word', () => {
    expect(filterWords('  ')).toEqual([]);
    expect(matches('')).toBe(true);
  });
});

describe('Jira\'s own state', () => {
  it('is in progress only by the exact label', () => {
    expect(inProgressInJira(['harness', 'jira-status:in-progress'])).toBe(true);
    for (const label of ['jira-status:done', 'jira-status:in-progress-2', 'in-progress', 'jira:in-progress']) expect(inProgressInJira([label]), label).toBe(false);
  });
});

describe('the name of a dropped project', () => {
  it('is offered on another run of the service only, until it is forgotten', () => {
    localStorage.clear();
    expect(offeredProject('run-b:0')).toBeUndefined();
    keepDropped('demo', 'run-a:1');
    expect(offeredProject('run-b:0')).toBe('demo');
    expect(offeredProject('run-b:0')).toBe('demo');
    forgetDropped();
    expect(offeredProject('run-b:0')).toBeUndefined();
  });

  it('is forgotten at another sign-in on the same run, also for a later run', () => {
    keepDropped('demo', 'run-a:1');
    expect(offeredProject('run-a:2')).toBeUndefined();
    expect(offeredProject('run-b:0')).toBeUndefined();
  });

  it('is not offered when what was kept cannot be read, is no name, or names no run', () => {
    for (const kept of ['{', 'null', '[]', '{"project":"../x","signIn":"run-a:1"}', '{"project":"demo"}', '{"project":"demo","signIn":"run-a"}']) {
      localStorage.setItem('hs-work-dropped', kept);
      expect(offeredProject('run-b:0'), kept).toBeUndefined();
    }
    keepDropped('demo', 'run-a:1');
    expect(offeredProject('no-run')).toBeUndefined();
    localStorage.clear();
  });
});

describe('jira key', () => {
  it('takes only a strict key from a jira: label', () => {
    expect(jiraKey(['harness', 'jira:MCR-426'])).toBe('MCR-426');
    expect(jiraKey(['jira:mcr-1', 'jira:MCR-12345678', 'jira:MCR-1/x', 'jira:MCR-1?a=b', 'jira:A-1', 'jira:ABCDEFGHIJK-1', 'jira: MCR-1', 'MCR-1'])).toBeUndefined();
    expect(jiraKey(['jira:MCR-1 ', 'jira:MEM-519'])).toBe('MEM-519');
  });
});

describe('jira link', () => {
  const rules: ReferenceRules = {
    jira: [{ site: 'https://acme.atlassian.net', projects: ['MCR', 'MEM'] }, { site: 'https://jira.example.com/tracker/', projects: ['AB'] }],
    repo: { kind: 'github', url: 'https://github.com/acme/app' },
  };

  it('is the site the setting names for the project, and the strict key', () => {
    expect(jiraUrl(['jira:MCR-426'], rules)).toBe('https://acme.atlassian.net/browse/MCR-426');
    expect(jiraUrl(['jira:AB-7'], rules)).toBe('https://jira.example.com/tracker/browse/AB-7');
  });

  it('is none without a site for the key: no setting, no sites, another project, or a number the resolver refuses', () => {
    expect(jiraUrl(['jira:MCR-426'], null)).toBeUndefined();
    expect(jiraUrl(['jira:MCR-426'], { jira: [], repo: rules.repo })).toBeUndefined();
    expect(jiraUrl(['jira:CORE-1'], rules)).toBeUndefined();
    expect(jiraUrl(['jira:AB-01'], rules)).toBeUndefined();
    // The first key is the row's issue: a later one with a site doesn't take its place
    expect(jiraUrl(['jira:CORE-1', 'jira:MCR-1'], rules)).toBeUndefined();
  });

  it('is nothing for a hostile label, nor for another form the resolver knows', () => {
    const hostile = [
      'jira:javascript:alert(1)', 'jira:https://evil.example/MCR-1', 'jira://evil.example', 'jira:MCR-1@evil.example',
      'jira:MCR-1#x', 'jira:MCR-1?x=1', 'jira:MCR-1/../../x', 'jira:MCR-1\n', 'jira:MCR-1\u0000', 'jira:MCR-1%2F',
      'jira:ＭCR-1', 'jira:MCR\u20111', 'jira:MCR-12345678', 'jira:M-1', 'jira:mcr-1', 'jira:', 'jira:-1',
      'JIRA:MCR-1', 'jira :MCR-1', 'link:https://evil.example', 'https://acme.atlassian.net/browse/MCR-1',
      'jira:#1', 'jira:evil/repo#1', 'jira:be6884b',
    ];
    for (const label of hostile) expect(jiraUrl([label], rules), label).toBeUndefined();
    // The first label that is a key wins; the others are not looked at
    expect(jiraUrl(['jira:javascript:x', 'jira:MEM-519', 'jira:MCR-1'], rules)).toBe('https://acme.atlassian.net/browse/MEM-519');
  });
});

describe('kept choice', () => {
  it('is the project with the sign-in it was chosen under; dropped is none; anything else is main', () => {
    keepChoice({ project: 'teob-lean', signIn: 'run-a:1' });
    expect(keptChoice()).toEqual({ project: 'teob-lean', signIn: 'run-a:1' });
    // Dropped at a change of sign-in: no project, not main
    keepChoice({ project: null });
    expect(keptChoice()).toEqual({ project: null });
    // A project without the sign-in it was chosen under is none of it: the default, bound at its first look
    for (const kept of ['teob-lean', '{"project":"teob-lean"}', '{"project":"teob-lean","signIn":""}', '{"project":"../x","signIn":"r:1"}', '{"project":3}', 'null', '[]']) {
      localStorage.setItem('hs-work-choice', kept);
      expect(keptChoice(), kept).toEqual({ project: 'main' });
    }
    localStorage.removeItem('hs-work-choice');
    expect(keptChoice()).toEqual({ project: 'main' });
  });
});

describe('the sessions behind an item (MCR-427)', () => {
  const ago = () => 'just now';
  const s1 = { session: 's1', name: 'worker' };
  it('says the last call here with its time, and the sessions its refs name; never a holder', () => {
    expect(boundText(undefined, ago)).toBe('');
    expect(boundText({ last: { ...s1, verb: 'claim', at: 1 }, named: [s1] }, ago)).toBe('last call here: worker, claim, just now · assigned to worker');
    expect(boundText({ last: { session: 's2', name: '', verb: 'close', at: 1 }, named: [s1, { session: 's3', name: 'lead' }] }, ago)).toBe('last call here: s2, close, just now · assigned to worker, lead');
    expect(boundText({ named: [s1] }, ago)).toBe('assigned to worker');
  });
});

it('resolves explicit work by provider in a shared folder without a default', () => {
  const rules: ReferenceRules = { jira: [], repo: null, repos: [
    { kind: 'github', url: 'https://github.com/org/app' },
    { kind: 'gitlab', url: 'https://gitlab.example.com/org/app' },
  ] };
  expect(workUrl('github:org/app#5', rules)).toBe('https://github.com/org/app/issues/5');
  expect(workUrl('gitlab:org/app!5', rules)).toBe('https://gitlab.example.com/org/app/-/merge_requests/5');
  expect(workUrl('github:org/app!5', rules)).toBeNull();
});
