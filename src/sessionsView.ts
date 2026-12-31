import { create } from 'zustand';
import type { AgentCheck } from './utils/harness';

// Which view of Sessions is shown, and the hosted session Live should bring
// forward. A store of its own, so whatever navigates (the palette, a panel,
// a found session) does it the same way from anywhere. The view is
// remembered per viewer; the focus is not.

const VIEW_KEY = 'agent-mcr.sessions.view';

/** Agent MCR's own views of Sessions: Live, Past (`history`), Units and Integrations (`slack`); a plugin's come between Live and Past by default (order 100). */
export const SESSIONS_VIEWS = { live: 10, history: 200, units: 210, slack: 220 } as const;

/** Views that are gone: one saved before is Live. */
const RETIRED_VIEWS = ['board'];

/** The view chosen last, Live the first time. */
export function savedView(): string {
  try {
    const view = localStorage.getItem(VIEW_KEY);
    return view && !RETIRED_VIEWS.includes(view) ? view : 'live';
  } catch { return 'live'; }
}

interface SessionsView {
  view: string;
  /** A hosted session to show in Live; `at` makes asking again for the same one count. `resumed`: the conversation it was opened to continue. */
  focus?: { id: string; at: number; resumed?: string };
  /** An automatic return to Live must not send the next keystroke into a terminal. */
  passive: boolean;
  show: (view: string, passive?: boolean) => void;
  /** Show a hosted session in Live. `resumed`, for a continue: the install panel an earlier try of that conversation left there goes. */
  openLive: (id: string, resumed?: string) => void;
  /** A continue from another view whose agent is missing (MCR-281): Live shows its install panel; `at` makes a repeat count */
  missing?: { agent: string; cwd: string; resume: string; check?: AgentCheck; at: number };
  /** Show Live with the install panel for a start that found its agent missing */
  openMissing: (missing: { agent: string; cwd: string; resume: string; check?: AgentCheck }) => void;
}

export const useSessionsView = create<SessionsView>()((set, get) => ({
  view: savedView(),
  passive: false,
  show: (view, passive = false) => {
    set({ view, passive });
    try { localStorage.setItem(VIEW_KEY, view); } catch { /* per-viewer convenience only */ }
  },
  openLive: (id, resumed) => {
    set({ focus: { id, at: Date.now(), resumed } });
    get().show('live');
  },
  openMissing: (missing) => {
    set({ missing: { ...missing, at: Date.now() } });
    get().show('live');
  },
}));
