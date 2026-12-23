import { useCallback, useEffect, useRef, useState } from 'react';
import { HARNESS_PREFERENCES_CHANGED, notAllowed } from '../utils/harness';
import type { LinkSnapshot, PluginLink, PluginLinksApi, PluginLinksSnapshot } from '../utils/pluginLinks';

export const POLL_INTERVAL_MS = 1500;

/** What went wrong, in words: a Tauri command rejects with a string or with `{ message }` */
export const errorText = (e: unknown): string => (e as { message?: string } | null)?.message ?? String(e);

/** The links as they are saved: only what the person chose */
export const toLinks = (items: LinkSnapshot[]): PluginLink[] =>
  items.map(({ id, sourceDir, buildCommand, buildCwd }) => ({ id, sourceDir, buildCommand, buildCwd }));

/**
 * The linked plugin sources, read from the service while the page is shown.
 * The page shows what goes wrong: `setInvalid` for the links file, `setUnreadable`
 * for a read of it, `setFailed` for an action, which stays until the next action.
 */
export function usePluginLinks(
  api: PluginLinksApi, setInvalid: (message: string) => void, setUnreadable: (message: string) => void, setFailed: (message: string) => void,
) {
  const [links, setLinks] = useState<LinkSnapshot[]>([]);
  const [read, setRead] = useState(false);
  const [unread, setUnread] = useState(false);
  const [stopped, setStopped] = useState(false);
  const [busy, setBusy] = useState(false);
  const mounted = useRef(true);
  const stoppedRef = useRef(false);
  /** The last action failed for the same reason as `stopped`, which the page says by itself */
  const failedStopped = useRef(false);

  const apply = useCallback((snap: PluginLinksSnapshot) => {
    setLinks(snap.links);
    setInvalid(snap.error ?? '');
    setUnreadable('');
    stoppedRef.current = false;
    setUnread(false);
    setStopped(false);
  }, [setInvalid, setUnreadable]);

  const refresh = useCallback(async () => {
    try {
      const snap = await api.read();
      if (mounted.current) apply(snap);
    } catch (e) {
      if (!mounted.current) return;
      stoppedRef.current = notAllowed(e);
      setStopped(stoppedRef.current);
      setUnread(!stoppedRef.current);
      if (stoppedRef.current && failedStopped.current) setFailed('');
      setUnreadable(stoppedRef.current ? '' : `The saved plugin links could not be read, so nothing can be saved over them: ${errorText(e)}`);
    }
    if (mounted.current) setRead(true);
  }, [api, apply, setUnreadable, setFailed]);

  useEffect(() => {
    mounted.current = true;
    void refresh();
    const timer = setInterval(() => {
      if (!stoppedRef.current && !document.hidden) void refresh();
    }, POLL_INTERVAL_MS);
    const again = () => void refresh();
    window.addEventListener(HARNESS_PREFERENCES_CHANGED, again);
    return () => {
      mounted.current = false;
      clearInterval(timer);
      window.removeEventListener(HARNESS_PREFERENCES_CHANGED, again);
    };
  }, [refresh]);

  /** One action at a time; its error is shown. Answers whether it went through. */
  const run = useCallback(async (act: () => Promise<unknown>): Promise<boolean> => {
    setBusy(true);
    setFailed('');
    failedStopped.current = false;
    try {
      await act();
      return true;
    } catch (e) {
      failedStopped.current = notAllowed(e);
      if (mounted.current) setFailed(errorText(e));
      return false;
    } finally {
      if (mounted.current) setBusy(false);
    }
  }, [setFailed]);

  const answered = (snap: PluginLinksSnapshot) => { if (mounted.current) apply(snap); };
  /** Its trust has ended, also while the links cannot be read again to say so */
  const untrusted = (id: string) => { if (mounted.current) setLinks((all) => all.map((l) => (l.id === id ? { ...l, trusted: false } : l))); };
  return {
    untrusted, links, read, unread, stopped, busy, refresh, run,
    save: (next: PluginLink[], rebuildId?: string) => run(async () => answered(await api.save(next, rebuildId))),
    rebuild: (id: string) => run(async () => answered(await api.rebuild(id))),
  };
}
