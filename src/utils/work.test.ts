import { describe, expect, it } from 'vitest';
import { jiraKey, waitsFor, workGroups, type WorkProject, type WorkRow } from './work';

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

describe('jira key', () => {
  it('takes only a strict key from a jira: label', () => {
    expect(jiraKey(['harness', 'jira:MCR-426'])).toBe('MCR-426');
    expect(jiraKey(['jira:mcr-1', 'jira:MCR-0', 'jira:MCR-1/x', 'jira:MCR-1?a=b', 'jira:A-1', 'jira:ABCDEFGHIJK-1', 'jira: MCR-1', 'MCR-1'])).toBeUndefined();
    expect(jiraKey(['jira:MCR-1 ', 'jira:MEM-519'])).toBe('MEM-519');
  });
});
