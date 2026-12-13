import { useCallback, useMemo } from 'react';
import { Activity, Bot, FileQuestion, FileText } from 'lucide-react';
import { EmptyState } from '@lambda-house/ui';
import { LayoutView, usePaneTypes, type Layout, type PaneZoom, type Plugin } from '@lambda-house/workbench';
import { useStore, panelShown, PANEL_MIN_WIDTH, PANEL_MAX_WIDTH, type ZoomPanel } from './store';
import { defaultDocumentsLayout } from './store/documentsLayout';
import { pluginRegistry } from './plugins';
import { documentWindowPath } from './utils/documentWindow';
import Toolbar from './components/Toolbar';
import { AgentPane } from '@lambda-house/agents';
import { agents } from './agents';
import { shortPath } from './utils/harness';
import SessionWorkspace, { sessionViews } from './components/SessionWorkspace';
import { boardPanes } from './components/BoardView';
import { slackPanes } from './components/SlackView';
import { emptyPane } from './components/PanesView';
import { PANES_VIEWS } from './sessionsLayout';
import { appSettingsTabs } from './components/SettingsTabs';
import AllSessionStats from './components/AllSessionStats';

// Agent MCR's own part of the window, as a plugin: the Sessions surface and
// its views (Live, Past: the journal, Integrations), the panels of Board and
// Slack in Live and Slack's in Integrations, and its Settings tabs. The main
// window has no Documents surface: a session's agent documents are in its
// Memory pane, beside Changes (SessionDocuments.tsx). A memory reader window is the Documents
// surface, with its one document and no list.

/** An empty document group: how to open a document here. */
export const NO_DOCUMENT = (
  <EmptyState size="lg" icon={<FileQuestion size={64} />} title="No Document Open">
    Select a document from the list on the left
  </EmptyState>
);

/** A panel's zoom, kept in the store. */
export const zoomOf = (panel: ZoomPanel): PaneZoom => ({
  get: () => useStore.getState().panelZoom[panel],
  step: (_, direction) => useStore.getState().zoomPanel(panel, direction),
  subscribe: useStore.subscribe,
});

/** The Documents surface, on the workbench layout the store keeps (store/documentsLayout.ts). */
function Documents() {
  const root = useStore((s) => s.documentsLayout);
  const setDocumentsLayout = useStore((s) => s.setDocumentsLayout);
  // A memory reader window shows its one document and no list
  const filePanelVisible = panelShown({ documentsLayout: root }, 'agent-docs') && !documentWindowPath;

  // Its handles and pane menus change the layout in the store
  const layout = useMemo<Layout>(() => ({ version: 1, root }), [root]);
  const apply = useCallback((next: Layout) => setDocumentsLayout(next.root), [setDocumentsLayout]);
  const reset = useCallback(() => setDocumentsLayout(defaultDocumentsLayout({ withAgentDocs: !documentWindowPath })), [setDocumentsLayout]);
  const paneTypes = usePaneTypes(pluginRegistry.workbench, 'documents');

  return (
    <>
      <Toolbar
        filePanelVisible={filePanelVisible}
        onToggleFilePanel={documentWindowPath ? undefined : () => useStore.getState().togglePanel('agent-docs')}
      />

      <div className="main-content">
        <LayoutView layout={layout} onChange={apply} paneTypes={paneTypes} onReset={reset} />
      </div>
    </>
  );
}

/** Sessions asks for its data only while it is shown. */
function Sessions() {
  const active = useStore((s) => s.surface === 'sessions');
  return <SessionWorkspace active={active} />;
}

export const documentsPlugin: Plugin = {
  id: 'agent-mcr',
  name: 'Agent MCR',
  description: 'The Sessions surface and its views; the Documents surface of a memory window.',
  required: true,
  setup(api) {
    // One surface a window: the top bar shows no switch. A memory window is
    // Documents with its one document; the main window is Sessions, whose
    // sessions show their folder's agent documents beside the terminal
    if (documentWindowPath) {
      api.contribute('workbench:surface', { id: 'documents', label: 'Documents', icon: <FileText size={13} />, keepMounted: false, order: 10, render: () => <Documents /> });
    } else {
      api.contribute('workbench:surface', { id: 'sessions', label: 'Sessions', icon: <Activity size={13} />, order: 20, render: () => <Sessions /> });
      // The app-wide counters, left of Settings on every view (MCR-495)
      api.contribute('workbench:window-tool', { id: 'all-session-stats', order: 10, render: () => <AllSessionStats /> });
      for (const view of sessionViews) api.contribute('workbench:view', view);
      // Live shows any panel, Board's too; Integrations Slack's. Both have the empty pane that asks for one
      for (const view of PANES_VIEWS) {
        const panels = view === 'live' ? [...boardPanes, ...slackPanes] : slackPanes;
        for (const type of [...panels, emptyPane]) api.contribute('workbench:pane-type', { view, type });
      }
    }
    api.contribute('workbench:pane-type', {
      view: 'documents',
      type: {
        type: 'agent-docs', label: 'agent documents', title: 'Agent documents', icon: <Bot size={14} />, singleton: true, collapsible: true,
        min: { w: PANEL_MIN_WIDTH }, max: { w: PANEL_MAX_WIDTH }, zoom: zoomOf('files'),
        render: () => <AgentPane agents={agents} folderLabel={shortPath} about="Covers the agents' own folders (Claude Code, Codex, Gemini CLI) and the folders your sessions work in." />,
      },
    });
    for (const tab of appSettingsTabs()) api.contribute('workbench:settings-tab', tab);
  },
};
