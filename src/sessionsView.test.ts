// @vitest-environment happy-dom
import { beforeEach, describe, expect, it } from 'vitest';
import { savedView, SESSIONS_VIEWS } from './sessionsView';

const KEY = 'agent-mcr.sessions.view';
beforeEach(() => localStorage.clear());

describe('The shown view of Sessions', () => {
  it('is includes Live, Past, Units and Integrations', () => {
    expect(Object.keys(SESSIONS_VIEWS)).toEqual(['live', 'history', 'units', 'slack']);
  });

  it('is the one chosen last, Live the first time and where Board was', () => {
    expect(savedView()).toBe('live');
    localStorage.setItem(KEY, 'history');
    expect(savedView()).toBe('history');
    localStorage.setItem(KEY, 'units');
    expect(savedView()).toBe('units');
    localStorage.setItem(KEY, 'slack');
    expect(savedView()).toBe('slack');
    localStorage.setItem(KEY, 'board');
    expect(savedView()).toBe('live');
  });
});
