import { useCallback, useState, useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import sites from './incidentSites.json';

type Count = { site: string; session?: string; count: number };
const pending = new Map<string, Count>();
let enabled = false;
let busy = false;

function schedule() {
  if (busy || !pending.size) return;
  busy = true;
  queueMicrotask(async () => {
    const events = Array.from(pending.values());
    pending.clear();
    try { await invoke('record_incidents', { events }); }
    catch { /* The log never generates its own incident. */ }
    finally { busy = false; schedule(); }
  });
}

// Return the original value to its UI. Never stringify it, classify its text,
// or include it in IPC. A storm uses one in-flight batch and a bounded map.
export function incident<T>(site: string, value: T, session?: string): T {
  if (enabled && sites.includes(site)) {
    const id = session && /^[0-9a-f]{12}$/.test(session) ? session : undefined;
    const key = site + '/' + (id ?? '');
    const found = pending.get(key);
    if (found) found.count = Math.min(0xffffffff, found.count + 1);
    else if (pending.size < 256) pending.set(key, { site, session: id, count: 1 });
    schedule();
  }
  return value;
}

// Record at the setter, outside React's render and updater functions. React
// may render twice or skip a render for 100 identical failures.
export function useIncidentState<T>(site: string, initial: T, session?: string) {
  const [value, set] = useState<T>(initial);
  const show = useCallback((next: T) => set(next ? incident(site, next, session) : next), [site, session]);
  return [value, show, set] as const;
}

export function startIncidentLog() {
  const error = () => incident('page.window.uncaught', true);
  const rejection = () => incident('page.promise.rejected', true);
  enabled = true;
  window.addEventListener('error', error);
  window.addEventListener('unhandledrejection', rejection);
  return () => {
    enabled = false;
    window.removeEventListener('error', error);
    window.removeEventListener('unhandledrejection', rejection);
  };
}

// A diagnostic returned as part of a status snapshot, already rendered by
// the component. Count the transition once, even in React Strict Mode.
export function useVisibleIncident(site: string, shown: boolean) {
  const previous = useRef(false);
  useEffect(() => {
    if (shown && !previous.current) incident(site, true);
    previous.current = shown;
  }, [site, shown]);
}
