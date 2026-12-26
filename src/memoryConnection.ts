import { incident } from './utils/incidents';
import { useEffect } from 'react';
import { create } from 'zustand';
import { keepSame } from '@lambda-house/ui';
import { memoryApi, type MemoryStatus } from './utils/harness';
import { sharedPoll } from './utils/sharedPoll';
import { useStore } from './store';

/**
 * The memory server's connection (D16) as the window knows it (MCR-196): one
 * status for Settings and the Live list's connect card, one poll while a
 * sign-in is under way, a read when either is shown and when the window gets
 * the focus. Connecting and disconnecting ask in a native dialog.
 */
export interface MemoryConnectionState {
  status: MemoryStatus | null;
  error: string;
  /** A connect or disconnect is on its way */
  busy: boolean;
}

export const useMemoryConnection = create<MemoryConnectionState>(() => ({ status: null, error: '', busy: false }));

const err = (e: unknown) => e instanceof Error ? e.message : String(e);
/** The sign-in ends in the browser: the service is asked this often until it is over */
export const MEMORY_POLL_MS = 1500;

// A read that was asked before a change must not undo the change's answer
let version = 0;
let changing = false;
/** The `since` of the connection the default memory was last looked for */
let lookedFor: number | null = null;

/** Back to nothing known, for tests. */
export function resetMemoryConnection() {
  version = 0; changing = false; lookedFor = null; users = 0; lookers = 0;
  useMemoryConnection.setState({ status: null, error: '', busy: false });
}

/** What a read brought. The views use the whole state, so one that says the same must leave the state itself as it is (MCR-207). */
const hold = (read: Partial<MemoryConnectionState>) => useMemoryConnection.setState(held => keepSame(held, { ...held, ...read }));

function show(status: MemoryStatus | null | undefined) {
  if (!status) return;
  hold({ status, error: '' });
  // Connected: the card was answered. It comes back after a sign-out
  if (status.state === 'connected' && useStore.getState().liveList.memoryCardDismissed) {
    useStore.getState().setLiveList(prefs => ({ ...prefs, memoryCardDismissed: false }));
  }
}

/**
 * Read the status. `check`: the service first looks whether the sign-in
 * reaches the default memory (it asks the memory service at most once a
 * minute). The first read that shows a connection looks once by itself, while
 * a view shows what it finds.
 */
export async function refreshMemory(check = false): Promise<void> {
  const asked = ++version;
  let status: MemoryStatus;
  try { status = await memoryApi.status(check); }
  catch (e) { if (asked === version && !changing) hold({ error: incident('memory.connect.failed', err(e)) }); return; }
  if (asked !== version || changing) return;
  show(status);
  if (status.state === 'connected' && !check && lookers > 0 && lookedFor !== status.since) {
    lookedFor = status.since;
    await refreshMemory(true);
  } else if (status.state === 'connected' && check) {
    lookedFor = status.since;
  }
}

/** One change at a time; its answer is the new status. */
async function change(work: () => Promise<MemoryStatus>): Promise<void> {
  if (changing) return;
  changing = true;
  useMemoryConnection.setState({ busy: true, error: '' });
  try {
    const next = await work();
    changing = false;
    version++;
    show(next);
  } catch (e) {
    useMemoryConnection.setState({ error: incident('memory.connect.failed', err(e)) });
  } finally {
    changing = false;
    useMemoryConnection.setState({ busy: false });
  }
}

/** Asks in a native dialog, then the browser takes over. `name`: the person's part of the client name;
 *  `address`: the memory service's address the person entered (MCR-246). */
export const connectMemory = (name?: string, address?: string) => change(() => memoryApi.connect(name, address));
/** Memory on or off (MCR-246): off asks in a native dialog while signed in, and ends the sign-in. */
export const switchMemory = (on: boolean) => change(() => memoryApi.switch(on));
/** Asks in a native dialog unless a sign-in is only under way. */
export const disconnectMemory = () => change(() => memoryApi.disconnect());

const usePoll = sharedPoll(() => refreshMemory(), MEMORY_POLL_MS);

// The focus listener, one for all the views that use the status
let users = 0;
/** The views on screen that show what a look finds. Without one the memory service is not asked (MCR-223): the Live list's card is mounted all the time and shows none of it */
let lookers = 0;
const onFocus = () => { void refreshMemory(lookers > 0 && useMemoryConnection.getState().status?.state === 'connected'); };

/**
 * The memory status for a view that shows it. `look`: this view is where the
 * person reads about the default memory (Settings): opening it looks again,
 * and so does a focus while it is open.
 */
export function useMemoryStatus({ look = false }: { look?: boolean } = {}): MemoryConnectionState {
  const feed = useMemoryConnection();
  useEffect(() => {
    if (look) lookers++;
    void refreshMemory(look && useMemoryConnection.getState().status?.state === 'connected');
    if (++users === 1) window.addEventListener('focus', onFocus);
    return () => {
      if (look) lookers--;
      if (--users === 0) window.removeEventListener('focus', onFocus);
    };
  }, [look]);
  usePoll(feed.status?.state === 'connecting');
  return feed;
}
