import { useCallback, useEffect, useRef, useState } from 'react';
import { harnessApi, hostedState, type Hosted } from '@agent-mcr/host';

/** Where a session's close stands; its card shows it. */
export interface Closing {
  h: Hosted;
  /** `ask`: waits for the person's yes; `stuck`: the hangup was ignored; `refused`: the service said no */
  step: 'ask' | 'closing' | 'leaving' | 'stuck' | 'refused';
  why?: string;
  /** Refused for a report nobody has seen: it can be marked seen from the card */
  unseen?: boolean;
}

/** How long a hung-up program has to end, and the service to answer, before the card says so */
export const HUP_WAIT_MS = 8000;
export const FORGET_WAIT_MS = 30_000;
/** The card's way out (spatial-grid.css) */
export const LEAVE_MS = 180;

const count = (n: number, one: string, many: string) => (n === 1 ? `1 ${one}` : `${n} ${many}`);

/**
 * What ending a session would lose, the most pressing first, in plain words; empty when nothing.
 * The harness's `idle_to_end`, plus subagents, shells and waits. `executors`: its agents still running.
 */
export function stakes(h: Hosted, executors: number): string[] {
  if (h.exit) return [];
  const t = h.harness;
  const state = hostedState(h);
  const mark = t?.attention;
  const subagents = h.subagents?.filter((a) => !a.finished).length ?? 0;
  return [
    executors > 0 && `${count(executors, 'of its agents is', 'of its agents are')} still running.`,
    mark?.kind === 'permission' && 'It is asking for your permission.',
    (mark?.report === 'needs_human' || mark?.kind === 'assessment') && 'It is waiting for your answer.',
    t?.unsent ? 'Text typed into it was not sent.' : t?.draft && 'You have an unsent line in it.',
    state === 'working' && 'It is working.',
    state !== 'working' && state !== 'idle' && 'It is not finished.',
    !!h.openTasks && `It has ${count(h.openTasks, 'open task', 'open tasks')}.`,
    subagents > 0 && `${count(subagents, 'subagent is', 'subagents are')} still running.`,
    !!h.shells?.length && `${count(h.shells.length, 'command is', 'commands are')} still running.`,
    !!h.waits?.length && `It waits for ${h.waits[0].on}.`,
  ].filter((x): x is string => !!x);
}

/**
 * Whether closing may end real work. Only an idle or ended session with nothing in flight closes at
 * once. A terminal asks: what runs in it is not known.
 */
export const asksFirst = (h: Hosted, executors = 0): boolean => stakes(h, executors).length > 0;

const unseenReport = (why: string) => why.includes('report as seen');
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Close session: hang the program up and, once it has ended, have the service forget it. */
export function useCloseSessions(
  hostedById: ReadonlyMap<string, Hosted>,
  {
    onClosed,
    refresh,
    executorsOf,
  }: { onClosed: (id: string, note: string) => void; refresh: () => void; executorsOf: (id: string) => number },
) {
  const [closing, setClosing] = useState<Record<string, Closing>>({});
  const current = useRef(closing);
  current.current = closing;
  const byId = useRef(hostedById);
  byId.current = hostedById;
  const forgetting = useRef(new Set<string>());
  const timers = useRef(new Set<ReturnType<typeof setTimeout>>());
  useEffect(() => () => timers.current.forEach(clearTimeout), []);
  const later = useCallback((ms: number, run: () => void) => {
    const timer = setTimeout(() => {
      timers.current.delete(timer);
      run();
    }, ms);
    timers.current.add(timer);
  }, []);

  const put = useCallback((id: string, next: Closing | null) => {
    const all = { ...current.current };
    if (next) all[id] = next;
    else delete all[id];
    current.current = all;
    setClosing(all);
  }, []);
  const latest = (id: string) => byId.current.get(id) ?? current.current[id]?.h;
  const refuse = (id: string, why: string) => {
    const h = latest(id);
    if (h && current.current[id]) put(id, { h, step: 'refused', why, unseen: unseenReport(why) });
    refresh();
  };

  const leave = (id: string, note: string) => {
    const entry = current.current[id];
    if (!entry || entry.step === 'leaving') return;
    put(id, { h: entry.h, step: 'leaving' });
    const still = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    later(still ? 0 : LEAVE_MS, () => {
      put(id, null);
      onClosed(id, note);
      refresh();
    });
  };

  const forget = async (id: string) => {
    if (forgetting.current.has(id)) return;
    forgetting.current.add(id);
    let answered = false;
    later(FORGET_WAIT_MS, () => {
      if (!answered && current.current[id]?.step === 'closing') refuse(id, 'The background service did not answer.');
    });
    try {
      // `close`: a managed worktree is checked first, as by Live's Close session
      const done = await harnessApi.forget(id, true);
      const tree = done ? done.worktree : undefined;
      leave(id, tree?.status === 'kept' ? `The session is closed. Its worktree ${tree.path} is kept: ${tree.reason || 'it could not be checked'}.` : '');
    } catch (e) {
      refuse(id, errText(e));
    } finally {
      answered = true;
      forgetting.current.delete(id);
    }
  };

  const hangUp = (h: Hosted, signal: 'HUP' | 'KILL') => {
    const entry: Closing = { h, step: 'closing' };
    put(h.id, entry);
    if (h.exit) {
      void forget(h.id);
      return;
    }
    later(HUP_WAIT_MS, () => {
      // This attempt only, and only while the program still runs
      if (current.current[h.id] === entry && !latest(h.id)?.exit) put(h.id, { h: latest(h.id)!, step: 'stuck' });
    });
    void harnessApi
      .signal(h.id, signal)
      .then(refresh)
      .catch(async (e) => {
        // It may have ended between the list and the signal: then the close goes on
        const row = await harnessApi.list().then(
          (rows) => rows.find((r) => r.id === h.id),
          () => undefined,
        );
        if (row?.exit) void forget(h.id);
        else refuse(h.id, errText(e));
      });
  };

  // A session being closed that has ended is forgotten; one gone from the list goes from the grid
  useEffect(() => {
    for (const [id, entry] of Object.entries(current.current)) {
      const h = hostedById.get(id);
      if (entry.step === 'closing' || entry.step === 'stuck') {
        if (!h) leave(id, '');
        else if (h.exit) void forget(id);
      } else if (!h && entry.step !== 'leaving') put(id, null);
    }
  });

  return {
    closing,
    /** Asks first where work may be lost, or when told to, else closes at once */
    close: (h: Hosted, ask = false) => {
      const step = current.current[h.id]?.step;
      if (step === 'closing' || step === 'leaving') return;
      if (ask || asksFirst(h, executorsOf(h.id))) put(h.id, { h, step: 'ask' });
      else hangUp(h, 'HUP');
    },
    /** The card's yes: end it (`force`: it ignored the hangup) */
    confirm: (id: string, force = false) => {
      const h = latest(id);
      if (h) hangUp(h, force ? 'KILL' : 'HUP');
    },
    /** Refused for an unread report: mark it seen, then close */
    seenAndClose: (id: string) => {
      const h = latest(id);
      if (!h) return;
      put(id, { h, step: 'closing' });
      harnessApi.ack(id, h.harness?.attention?.since).then(
        () => void forget(id),
        (e) => refuse(id, errText(e)),
      );
    },
    cancel: (id: string) => put(id, null),
  };
}
