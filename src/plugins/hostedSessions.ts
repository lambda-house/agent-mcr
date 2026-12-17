import { useSyncExternalStore } from 'react';
import { keepSame } from '@lambda-house/ui';
import { harnessApi, type Hosted } from '../utils/harness';

const POLL_MS = 2000;

/**
 * The live session list for plugins: one shared poll of `listSince`, running only while a plugin
 * component uses it, and kept across a hot swap so the remounted tree starts with the list it had.
 */
let list: Hosted[] | null = null;
let stamp = '';
let timer: ReturnType<typeof setInterval> | null = null;
let busy = false;
const listeners = new Set<() => void>();

async function poll(): Promise<void> {
  if (busy || document.hidden) return;
  busy = true;
  try {
    const answer = await harnessApi.listSince(stamp);
    if (answer.sessions) {
      stamp = answer.stamp;
      const next = keepSame(list ?? [], answer.sessions);
      if (list === null || next !== list) {
        list = next;
        listeners.forEach((fn) => fn());
      }
    }
  } catch {
    // keep the last list: the service is away or has not been allowed yet
  } finally {
    busy = false;
  }
}

function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  if (!timer) {
    void poll();
    timer = setInterval(() => void poll(), POLL_MS);
  }
  return () => {
    listeners.delete(fn);
    if (listeners.size === 0 && timer) {
      clearInterval(timer);
      timer = null;
    }
  };
}

/** The hosted sessions, `null` until the first read answers. */
export function useHostedSessions(): Hosted[] | null {
  return useSyncExternalStore(subscribe, () => list);
}

/** For tests: forget the list. */
export function resetHostedSessions(): void {
  list = null;
  stamp = '';
}
