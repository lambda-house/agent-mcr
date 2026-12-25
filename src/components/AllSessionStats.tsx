import { incident } from '../utils/incidents';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { BarChart3 } from 'lucide-react';
import { harnessApi, type AppCounters } from '../utils/harness';
import { useStore } from '../store';
import { AllPromptStats } from './PromptStats';

/** Its tooltip and accessible name (MCR-495) */
export const ALL_SESSION_STATS = 'All session stats';

const size = (bytes: number) => bytes >= 1024 * 1024 ? `${(bytes / 1024 / 1024).toFixed(1)} MB` : bytes >= 1024 ? `${Math.round(bytes / 1024)} KB` : `${bytes} B`;
const err = (e: unknown) => e instanceof Error ? e.message : String(e);

/**
 * The app process's own counts (MCR-155, `app_counters`): Live list polls
 * that sent the full list and its bytes, polls answered unchanged, and the
 * terminal attaches of every pane by outcome. Numbers only, read in this
 * window; nothing is sent anywhere. Read every 10 s while `active` (the
 * popover open) and the window visible.
 */
export function AppCountersList({ active }: { active: boolean }) {
  const [app, setApp] = useState<AppCounters | null>(null);
  const [note, setNote] = useState('');
  // The last answer as text: an equal one sets nothing
  const shown = useRef('');
  useEffect(() => {
    if (!active) return;
    let live = true;
    const load = () => {
      if (document.hidden) return;
      harnessApi.appCounters().then(c => {
        if (!live) return;
        setNote('');
        const text = JSON.stringify(c);
        if (text === shown.current) return;
        shown.current = text;
        setApp(c);
      }).catch(e => { if (live) setNote(incident('usage.read.failed', err(e))); });
    };
    load();
    const timer = setInterval(load, 10_000);
    return () => { live = false; clearInterval(timer); };
  }, [active]);
  if (!app) return <p className="hs-stats-note">{note ? `Not available: ${note}` : 'Reading…'}</p>;
  return <>
    <section>
      <h4 title="Polls of the Live list by this app, every session together">Live list polls</h4>
      <dl>
        <dt title="Polls the service answered with the full list, and the bytes of those lists">Full</dt><dd>{app.liveList.full} · {size(app.liveList.fullBytes)}</dd>
        <dt title="Polls the service answered unchanged">Unchanged</dt><dd>{app.liveList.unchanged}</dd>
      </dl>
    </section>
    <section>
      <h4 title="Terminal attaches of every pane of this app: fresh (the whole scrollback), since (only what it missed) or fell back (the runner no longer held where it left off)">Terminal attaches</h4>
      <dl>
        <dt>Fresh</dt><dd>{app.attach.fresh}</dd>
        <dt>Since</dt><dd>{app.attach.since}</dd>
        <dt>Fell back</dt><dd>{app.attach.fellBack}</dd>
      </dl>
    </section>
    <p className="hs-stats-note">Since Agent MCR started. A session's own last attach is in its Profile pane.</p>
  </>;
}

/**
 * The chart button left of Settings in the top bar, on every view of the
 * main window, and the popover it opens: the app-wide counters that the
 * Usage pane showed before MCR-495, and the prompts of the listed sessions
 * (MCR-702). Open or closed is the store's
 * (`allStatsOpen`), so the View menu's command opens it too. The popover takes
 * the focus when it is mounted, which is a render after it opens (it waits for
 * its place); Escape is heard before the page's own handlers, so a terminal
 * that had the focus (xterm stops it) neither keeps it open nor receives it
 * (review P2).
 */
export default function AllSessionStats() {
  const open = useStore(s => s.allStatsOpen);
  const setOpen = useStore(s => s.setAllStatsOpen);
  const button = useRef<HTMLButtonElement>(null);
  const popover = useRef<HTMLDivElement | null>(null);
  // The focus goes to the popover as it mounts, not when `open` turns true: then it is not there yet
  const mounted = useCallback((el: HTMLDivElement | null) => {
    popover.current = el;
    el?.focus();
  }, []);
  const [at, setAt] = useState<{ top: number; right: number } | null>(null);

  useLayoutEffect(() => {
    if (!open) { setAt(null); return; }
    const place = () => {
      const r = button.current?.getBoundingClientRect();
      setAt(r ? { top: r.bottom + 4, right: Math.max(8, window.innerWidth - r.right) } : { top: 40, right: 8 });
    };
    place();
    window.addEventListener('resize', place);
    return () => window.removeEventListener('resize', place);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      const target = e.target as Node | null;
      if (target && (popover.current?.contains(target) || button.current?.contains(target))) return;
      setOpen(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      button.current?.focus();
    };
    document.addEventListener('mousedown', away);
    // Captured: heard before the terminal's own handler, which stops an Escape
    document.addEventListener('keydown', key, true);
    return () => { document.removeEventListener('mousedown', away); document.removeEventListener('keydown', key, true); };
  }, [open, setOpen]);

  return <>
    <button ref={button} type="button" className={`wb-tool${open ? ' active' : ''}`} title={ALL_SESSION_STATS} aria-label={ALL_SESSION_STATS}
      aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen(!open)}>
      <BarChart3 size={16}/>
    </button>
    {open && at && createPortal(
      <div ref={mounted} className="hs-stats hs-allstats" role="dialog" aria-label={ALL_SESSION_STATS} tabIndex={-1} style={{ top: at.top, right: at.right }}>
        <AllPromptStats/>
        <AppCountersList active={open}/>
      </div>,
      document.body,
    )}
  </>;
}
