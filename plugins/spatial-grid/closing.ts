import { useCallback, useEffect, useRef, useState } from 'react';
import { toast } from 'sonner';
import { harnessApi, hostedState, type Hosted } from '@agent-mcr/host';

/** Where a session's close stands */
export interface Closing {
  h: Hosted;
  /**
   * `leaving`: its card goes; `pending`: it can still be undone, nothing was sent; `closing`: it is
   * being ended; `gone`: forgotten, still listed; `stuck`: the hangup was ignored; `refused`: the
   * service said no. The card is back for the last two.
   */
  step: 'leaving' | 'pending' | 'closing' | 'gone' | 'stuck' | 'refused';
  label: string;
  /** The attempt: what an older toast says is not heard */
  n: number;
  toast?: string;
  /** Brings back what covered it: its windows and panel */
  restore: () => void;
}

/** Off the grid: not drawn, not counted */
export const isHidden = (c: Closing) => c.step === 'pending' || c.step === 'closing' || c.step === 'gone';
const undoable = (c?: Closing) => c?.step === 'leaving' || c?.step === 'pending';

/** How long Undo stays; longer when something is at stake */
export const UNDO_MS = 6000;
export const UNDO_AT_STAKE_MS = 10_000;
/** How long a hung-up program has to end, and the service to answer, before a toast says so */
export const HUP_WAIT_MS = 8000;
export const FORGET_WAIT_MS = 30_000;
/** The card's way out (spatial-grid.css) */
export const LEAVE_MS = 180;

let attempts = 0;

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

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * Close session: the card goes and a toast offers Undo. Only when that toast closes, by its time or
 * by the person, is the program hung up and, once it has ended, forgotten by the service. Nothing is
 * ever ended because the grid went away.
 */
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
  const byId = useRef(hostedById);
  byId.current = hostedById;
  const forgetting = useRef(new Set<string>());
  const timers = useRef(new Set<ReturnType<typeof setTimeout>>());
  useEffect(
    () => () => {
      timers.current.forEach(clearTimeout);
      const left = Object.values(current.current);
      // Emptied first: a toast that closes now ends nothing
      current.current = {};
      for (const c of left) {
        if (c.toast) toast.dismiss(c.toast);
        if (undoable(c)) c.restore();
      }
    },
    [],
  );
  const later = useCallback((ms: number, run: () => void) => {
    const timer = setTimeout(() => {
      timers.current.delete(timer);
      run();
    }, ms);
    timers.current.add(timer);
  }, []);

  const put = useCallback((id: string, next: Closing | null) => {
    const old = current.current[id]?.toast;
    const all = { ...current.current };
    if (next) all[id] = next;
    else delete all[id];
    current.current = all;
    setClosing(all);
    if (old && old !== next?.toast) toast.dismiss(old);
  }, []);
  const to = (id: string, step: Closing['step']) => {
    const c = current.current[id];
    if (c) put(id, { ...c, step, toast: undefined });
  };
  const latest = (id: string) => byId.current.get(id) ?? current.current[id]?.h;

  /** The card comes back, and a toast that stays says why, with the one thing to do about it */
  const comeBack = (id: string, step: 'stuck' | 'refused', title: string, why: string, label: string, run: () => void) => {
    const c = current.current[id];
    if (!c) return;
    const n = ++attempts;
    const toastId = `sg-close-${n}`;
    put(id, { ...c, step, n, toast: toastId });
    toast(title, {
      id: toastId,
      description: why,
      duration: Infinity,
      closeButton: true,
      action: { label, onClick: run },
      // Put away: keep it. Its action dismisses it too, and then the close goes on without it
      onDismiss: () => {
        if (current.current[id]?.toast === toastId) put(id, null);
      },
    });
  };

  const refuse = (id: string, why: string) => {
    const c = current.current[id];
    if (!c) return;
    const unseen = why.includes('report as seen');
    comeBack(
      id,
      'refused',
      `${c.label} was not closed`,
      unseen ? 'It left a report you have not seen.' : why,
      unseen ? 'Mark as seen and close' : 'Try again',
      () => (unseen ? seenAndClose(id) : end(id, 'HUP')),
    );
    refresh();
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
      if (current.current[id]) {
        to(id, 'gone');
        onClosed(id, tree?.status === 'kept' ? `The session is closed. Its worktree ${tree.path} is kept: ${tree.reason || 'it could not be checked'}.` : '');
      }
      refresh();
    } catch (e) {
      refuse(id, errText(e));
    } finally {
      answered = true;
      forgetting.current.delete(id);
    }
  };

  const end = (id: string, signal: 'HUP' | 'KILL') => {
    const h = latest(id);
    if (!h || !current.current[id]) return;
    to(id, 'closing');
    const entry = current.current[id];
    if (h.exit) {
      void forget(id);
      return;
    }
    later(HUP_WAIT_MS, () => {
      // This attempt only, and only while the program still runs
      if (current.current[id] === entry && !latest(id)?.exit) {
        comeBack(id, 'stuck', `${entry.label} is still running`, 'It did not end when asked.', 'Force close', () => end(id, 'KILL'));
      }
    });
    void harnessApi
      .signal(id, signal)
      .then(refresh)
      .catch(async (e) => {
        // It may have ended between the list and the signal: then the close goes on
        const row = await harnessApi.list().then(
          (rows) => rows.find((r) => r.id === id),
          () => undefined,
        );
        if (row?.exit) void forget(id);
        else refuse(id, errText(e));
      });
  };

  /** Refused for an unread report: mark it seen, then close */
  const seenAndClose = (id: string) => {
    const h = latest(id);
    if (!h) return;
    to(id, 'closing');
    harnessApi.ack(id, h.harness?.attention?.since).then(
      () => void forget(id),
      (e) => refuse(id, errText(e)),
    );
  };

  // A session being closed that has ended is forgotten; one gone from the list goes from the grid
  useEffect(() => {
    for (const [id, c] of Object.entries(current.current)) {
      const h = hostedById.get(id);
      if (!h) put(id, null);
      else if (h.exit && (c.step === 'closing' || c.step === 'stuck')) {
        if (c.step === 'stuck') to(id, 'closing');
        void forget(id);
      }
    }
  });

  return {
    closing,
    /** The person opened it again: a close that can be undone is */
    keep: (id: string) => {
      if (undoable(current.current[id])) put(id, null);
    },
    close: (h: Hosted, label: string, restore: () => void) => {
      const step = current.current[h.id]?.step;
      if (step && step !== 'stuck' && step !== 'refused') return;
      const n = ++attempts;
      const toastId = `sg-close-${n}`;
      put(h.id, { h, step: 'leaving', label, n, toast: toastId, restore });
      const still = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      later(still ? 0 : LEAVE_MS, () => {
        const c = current.current[h.id];
        if (c?.n === n && c.step === 'leaving') put(h.id, { ...c, step: 'pending' });
      });
      const over = () => {
        const c = current.current[h.id];
        if (c?.n === n && undoable(c)) end(h.id, 'HUP');
      };
      const atStake = stakes(h, executorsOf(h.id))[0];
      toast(`Closed ${label}`, {
        id: toastId,
        description: atStake,
        duration: atStake ? UNDO_AT_STAKE_MS : UNDO_MS,
        action: {
          label: 'Undo',
          onClick: () => {
            const c = current.current[h.id];
            if (c?.n !== n || !undoable(c)) return;
            put(h.id, null);
            c.restore();
          },
        },
        onAutoClose: over,
        onDismiss: over,
      });
    },
  };
}
