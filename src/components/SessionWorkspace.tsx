import { createContext, useContext, useEffect, useMemo } from 'react';
import { History, Network, Plug, Terminal } from 'lucide-react';
import { useStore as useZustand } from 'zustand';
import { JournalProvider, JournalView, errorText, formatSessionTitle, refreshJournal, type Journal } from '@lambda-house/journal';
import { isTauri } from '../utils/tauri';
import { useStore } from '../store';
import { journal } from '../journal';
import { pluginRegistry, usePluginVersion } from '../plugins';
import '@lambda-house/journal/journal.css';
import '../styles/sessions.css';
import { ShellViews, useViews, type WorkbenchView } from '@lambda-house/workbench';
import { HostedByConversation, JournalRow, useHostedByConversation } from './SessionRow';
import { agentLabel } from '../utils/agents';
import { LEGACY_SERVICE_HINT, harnessApi, slackApi, type Hosted } from '../utils/harness';
import { runningSession } from '../utils/runningSession';
import { SESSIONS_VIEWS, useSessionsView } from '../sessionsView';
import UnitsView from './units/UnitsView';
import LiveWorkspace from './LiveWorkspace';
import PanesView from './PanesView';
import { setSlackWaiting, useSlack } from './SlackView';
import { ChannelBadge } from './ChannelBadge';
import { FeatureGate } from './FeaturesSettings';
import { FEATURE, useFeature, useFeatures } from '../utils/features';

/** How often the snapshot of the index is read while Live is shown: it names earlier sessions there, nothing more (MCR-139) */
export const LIVE_SNAPSHOT_MS = 60_000;

/** What the views of Sessions share, from the surface. */
interface Sessions {
  /** Sessions is shown. */
  active: boolean;
  enabled: boolean;
  titles: Record<string, string>;
  recentDirectories: string[];
  /** The journal's search, in one folder. */
  searchFolder: (path: string) => void;
  /** The hosted sessions by conversation, for the journal's rows. */
  live: Map<string, Hosted>;
  /** The journal whose sessions resume in Live. */
  withResume: Journal;
}

const SessionsContext = createContext<Sessions | null>(null);

function useSessions(): Sessions {
  const sessions = useContext(SessionsContext);
  if (!sessions) throw new Error('A view of Sessions is drawn inside SessionWorkspace');
  return sessions;
}

function LiveViewBody() {
  const { active, recentDirectories, titles, enabled, searchFolder } = useSessions();
  const passive = useSessionsView(s => s.passive);
  const shown = useSessionsView(s => s.view === 'live');
  const focus = useSessionsView(s => s.focus);
  return <div className="hs-live-wrap" onPointerDownCapture={passive ? () => useSessionsView.setState({ passive: false }) : undefined}><LiveWorkspace passive={passive} active={active && shown} sessionAccess={enabled} recentDirectories={recentDirectories} titles={titles} onSearch={enabled ? searchFolder : undefined} focus={focus}/></div>;
}

function JournalViewBody() {
  const { active, live, withResume } = useSessions();
  const liveShown = useSessionsView(s => s.view === 'live');
  return <HostedByConversation.Provider value={live}>
    <JournalProvider journal={withResume} row={JournalRow}><JournalView active={active} refreshInterval={liveShown ? LIVE_SNAPSHOT_MS : undefined}/></JournalProvider>
  </HostedByConversation.Provider>;
}

// A connected Slack account keeps its panes available in Live. On Stable
// the top-level tab needs an explicit opt-in.
function useIntegrationsTab() {
  const on = useFeature(FEATURE.slack);
  return useFeatures(({ status }) => {
    const slack = status?.features.find(f => f.id === FEATURE.slack);
    return on && (status?.preset !== 'stable' || slack?.own === true);
  });
}

/** Slack posts that wait for the person's approval, on the Integrations tab from every view (Slack is its only integration for now). */
function IntegrationsLabel() {
  // While Slack is off there is no count, whatever a reply that was on its way still writes (features.rs)
  const showIntegrations = useIntegrationsTab();
  const count = useSlack(s => s.waiting);
  const slackWaiting = showIntegrations ? count : 0;
  return <>Integrations <ChannelBadge channel="alpha"/>{slackWaiting > 0 && <span className="hs-slack-badge" aria-label={`${slackWaiting} Slack posts waiting for your approval`}>{slackWaiting}</span>}</>;
}

/**
 * Agent MCR's views of Sessions (documents.tsx contributes them): Live, Past
 * (the journal, id `history`), Units and Integrations (Slack's panels for now, id
 * `slack`); the plugins' come between Live and Past. There is no Board view:
 * its panels open in Live's panes.
 */
export const sessionViews: WorkbenchView[] = [
  { surface: 'sessions', id: 'live', order: SESSIONS_VIEWS.live, label: 'Live', icon: <Terminal size={13}/>, keepMounted: 'always', render: () => <LiveViewBody/> },
  // Always mounted: its snapshot names Live's sessions and feeds the palette
  { surface: 'sessions', id: 'history', order: SESSIONS_VIEWS.history, label: 'Past', icon: <History size={13}/>, title: 'Past sessions: find one by text, folder, agent or time', keepMounted: 'always',
    render: () => <JournalViewBody/> },
  { surface: 'sessions', id: 'units', order: SESSIONS_VIEWS.units, label: <>Units <ChannelBadge channel="alpha"/></>, icon: <Network size={13}/>, keepMounted: true,
    render: () => <UnitsView/> },
  { surface: 'sessions', id: 'slack', order: SESSIONS_VIEWS.slack, label: <IntegrationsLabel/>, icon: <Plug size={13}/>, title: 'Integrations. Slack: what is listened to, what sessions may post, and posts that wait for your approval',
    render: () => <FeatureGate id={FEATURE.slack}><PanesView view="slack"/></FeatureGate> },
];

/**
 * The Sessions surface: its views, from the plugin registry (Live, Past: the
 * Journal of @lambda-house/journal, Units, Integrations and the plugins' views).
 * The journal stays mounted while another view is shown: its snapshot names
 * Live's sessions and feeds the palette.
 */
export default function SessionWorkspace({ active = true }: { active?: boolean }) {
  usePluginVersion();
  const views = useViews(pluginRegistry.workbench, 'sessions');
  const globalOverlays = pluginRegistry.getGlobalOverlays();
  const view = useSessionsView(s => s.view);
  const { show, openLive, openMissing } = useSessionsView.getState();
  // Posts that wait for the person's approval: shown on the Integrations tab from every view; Slack's panes read them while shown
  const showIntegrations = useIntegrationsTab();
  const showUnits = useFeature(FEATURE.workUnits);
  const loaded = useFeatures(s => s.status !== null);
  const showingSlack = view === 'slack';
  // Keep a saved selection until the first feature response.
  const fallback = (showingSlack && !showIntegrations) || (view === 'units' && !showUnits);
  useEffect(() => {
    if (loaded && fallback && useSessionsView.getState().view === view) show('live', true);
  }, [loaded, fallback, show, view]);
  useEffect(() => {
    if (!showIntegrations || !active || showingSlack || !isTauri()) return;
    let live = true;
    const look = () => { if (!document.hidden) slackApi.waiting().then(count => { if (live) setSlackWaiting(count); }).catch(() => {}); };
    look();
    const timer = setInterval(look, 4000);
    return () => { live = false; clearInterval(timer); };
  }, [active, showingSlack, showIntegrations]);

  const { store } = journal;
  const enabled = useZustand(store, s => s.enabled);
  const sessions = useZustand(store, s => s.snapshot.sessions);
  const directory = useZustand(store, s => s.lists[s.lastList]?.directory ?? '');
  const setDirectory = (path: string) => store.getState().setFilters(store.getState().lastList, { directory: path });
  /**
   * Continue an earlier session in a hosted terminal, in its own folder, and
   * show that one in Live. Its agent is checked first, in that folder
   * (MCR-281): if it is missing, Live shows the install panel instead.
   * One that runs already is shown as it is, with nothing checked (MCR-865).
   */
  const withResume = useMemo<Journal>(() => ({
    store,
    host: { ...journal.host, resume: async (s) => {
      const running = await runningSession(s.id);
      if (running) { openLive(running.id, s.id); return; }
      // What the running service starts, asked first, as Live asks (MCR-406 review r10): an older service that
      // outlived the update starts only the agents it lists, so a continue never reaches it with another
      const status = await harnessApi.status();
      if (status.legacyService && !status.profiles.some(p => p.id === s.provider)) {
        throw new Error(`${agentLabel(s.provider)} is not started by the running harness service, which is from an earlier build. ${LEGACY_SERVICE_HINT}`);
      }
      // A check that cannot be asked never stops a continue
      const asked = await Promise.resolve().then(() => harnessApi.agentReady(s.provider, s.cwd)).catch(() => null);
      if (asked && !asked.ready) { openMissing({ agent: s.provider, cwd: s.cwd, resume: s.id, check: asked.check }); return; }
      const resumed = await harnessApi.spawn('', '', 120, 32, s.id).catch(async e => {
        // It may have started since it was looked for
        const started = await runningSession(s.id);
        if (!started) throw e;
        return started;
      });
      openLive(resumed.id, s.id);
    } },
  }), [store, openLive, openMissing]);

  // The same cleaned names in Live and the palette, joined by conversation id
  const titles = useMemo(() => Object.fromEntries(sessions.filter(s => !s.parentId).map(s => [s.id, formatSessionTitle(s)])), [sessions]);
  // A found session that runs now is drawn as its Live row
  const live = useHostedByConversation(active && view === 'history' && !!enabled, 5000);
  const searchFolder = (path: string) => { setDirectory(path); show('history'); };
  const recentDirectories = useMemo(() => [...new Set([...sessions].sort((a, b) => b.modified - a.modified).map(s => s.cwd).filter(Boolean))].slice(0, 30), [sessions]);
  const shared: Sessions = { active, enabled: !!enabled, titles, recentDirectories, searchFolder, live, withResume };
  return <section className="session-cockpit">
    <SessionsContext.Provider value={shared}>
      {/* The view switch goes into the window's top bar, and each view's tools while it is shown */}
      <ShellViews label="Sessions view" views={views.filter(v => (v.id !== 'slack' || showIntegrations) && (v.id !== 'units' || showUnits))} value={view} onChange={show}/>
      {fallback && !loaded && <p role="status">Waiting for {showingSlack ? 'Slack' : 'Units'} settings. You can select Live or Past.</p>}
    </SessionsContext.Provider>
    {/* Only while Sessions is shown: an overlay may listen for keys, and over Documents those are the editor's */}
    {active && globalOverlays.map(o => o.render({
      enabled,
      sessions,
      directory,
      onClearDirectory: () => setDirectory(''),
      onSelectSession: (key) => { store.getState().show(key); show('history'); },
      onOpenLive: openLive,
      onNavigateView: show,
      onOpenSettings: () => useStore.getState().setSettingsOpen(true),
      onRefresh: () => void refreshJournal(journal),
      onEnableAccess: async () => { try { store.getState().setEnabled(await journal.host.enable()); } catch (e) { store.getState().setError(errorText(e)); } },
    }))}
  </section>;
}
