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
 * The page shows what goes wrong: `setInvalid` for the links file,
 * `setFailed` for a read or an action.
 */
export function usePluginLinks(api: PluginLinksApi, setInvalid: (message: string) => void, setFailed: (message: string) => void) {
  const [links, setLinks] = useState<LinkSnapshot[]>([]);
  const [read, setRead] = useState(false);
  const [unread, setUnread] = useState(false);
  const [stopped, setStopped] = useState(false);
  const [busy, setBusy] = useState(false);
  const mounted = useRef(true);
  const unreadRef = useRef(false);
  const stoppedRef = useRef(false);

  const apply = useCallback((snap: PluginLinksSnapshot) => {
    setLinks(snap.links);
    setInvalid(snap.error ?? '');
    if (unreadRef.current) setFailed('');
    unreadRef.current = false;
    stoppedRef.current = false;
    setUnread(false);
    setStopped(false);
  }, [setInvalid, setFailed]);

  const refresh = useCallback(async () => {
    try {
      const snap = await api.read();
      if (mounted.current) apply(snap);
    } catch (e) {
      if (!mounted.current) return;
      stoppedRef.current = notAllowed(e);
      unreadRef.current = !stoppedRef.current;
      setStopped(stoppedRef.current);
      setUnread(unreadRef.current);
      setFailed(stoppedRef.current ? '' : `The saved plugin links could not be read, so nothing can be saved over them: ${errorText(e)}`);
    }
    if (mounted.current) setRead(true);
  }, [api, apply, setFailed]);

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
    try {
      await act();
      return true;
    } catch (e) {
      if (mounted.current) setFailed(errorText(e));
      return false;
    } finally {
      if (mounted.current) setBusy(false);
    }
  }, [setFailed]);

  const answered = (snap: PluginLinksSnapshot) => { if (mounted.current) apply(snap); };
  return {
    links, read, unread, stopped, busy, refresh, run,
    save: (next: PluginLink[], rebuildId?: string) => run(async () => answered(await api.save(next, rebuildId))),
    rebuild: (id: string) => run(async () => answered(await api.rebuild(id))),
  };
}
