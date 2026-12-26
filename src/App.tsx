import React, { useEffect } from 'react';
import { useStore } from './store';
import { reader } from './readerHost';
import { flushEditorChanges, readerPlugin } from '@lambda-house/reader';
import { journalPlugin } from '@lambda-house/journal';
import { agentsPlugin } from '@lambda-house/agents';
import { Workbench } from '@lambda-house/workbench';
import { onMenuCommand, onWindowCloseRequested } from './utils/tauri';
import { appMenu, buildMenu, commandContext, useCommandContext } from './utils/commands';
import MemoryConnection from './components/MemoryConnection';
import AgentDocumentsAccess, { AGENT_DOCUMENTS_TAB, withSettingsSection } from './components/AgentDocumentsAccess';
import { journal } from './journal';
import { pluginRegistry } from './plugins';
import { agents, useAgentsShown } from './agents';
import { documentWindowPath } from './utils/documentWindow';
import { useTitleBar } from './utils/windowChrome';
import { NO_DOCUMENT, documentsPlugin, zoomOf } from './documents';
import { installBannerHold } from './utils/bannerHold';
import { FeatureGate } from './components/FeaturesSettings';
import { FEATURE } from './utils/features';

// ============================================================
// Agent MCR's window: the Workbench of its plugins (shared UI spec §3.3), the
// reader's, the journal's, the agent documents', Agent MCR's own
// (documents.tsx: Sessions) and the plugins in src/plugins. A memory reader
// window (`documentWindowPath`) is the Documents surface with one document.
// ============================================================

const registry = pluginRegistry.workbench;
registry.register(readerPlugin(reader, {
  empty: NO_DOCUMENT,
  contents: { zoom: zoomOf('toc'), onClose: () => useStore.getState().toggleTocVisible() },
  // No window reads saved tabs back: a memory window shows its one document, and the main
  // window has no Documents surface (its saved tabs stay saved, unopened: readerTabs.ts)
  restore: false,
  windowDocument: documentWindowPath,
  confirmClose: { name: 'Agent MCR', onCloseRequested: onWindowCloseRequested },
}));
// Its view is a view of Sessions (SessionWorkspace); here its tabs. Memories holds the TEOB connection alone:
// a session's memories are in its details in Past (MCR-470). Session access also has reading agent documents: the grant's
// off switch (AgentDocumentsAccess.tsx)
registry.register(withSettingsSection(journalPlugin(journal, { memories: <FeatureGate id={FEATURE.memory}><MemoryConnection /></FeatureGate>, userMemories: false }), AGENT_DOCUMENTS_TAB, () => <AgentDocumentsAccess />));
// Agent documents are watched while a session's Memory pane lists them (a memory window has none)
registry.register(agentsPlugin(agents, { useWatched: () => useAgentsShown((s) => s.shown > 0) }));
registry.register(documentsPlugin);

// The commands, with their shortcuts, are in utils/commands.ts; the main
// menu, the keys, the native menu and the palette all read this one list
const menu = buildMenu();
appMenu.set(menu);

const App: React.FC = () => {
  // The shown surface is the store's: commands of the other one wait
  const surface = useStore((s) => s.surface);
  const setSurface = useStore((s) => s.setSurface);
  const statusBarPinned = useStore((s) => s.statusBarPinned);
  const setStatusBarPinned = useStore((s) => s.setStatusBarPinned);
  const settingsOpen = useStore((s) => s.settingsOpen);
  const settingsTarget = useStore((s) => s.settingsTarget);
  const setSettingsOpen = useStore((s) => s.setSettingsOpen);
  const theme = useStore((s) => s.theme);
  const setTheme = useStore((s) => s.setTheme);
  // The palette (the command panel) works in Sessions: elsewhere the top bar's ⌕ is disabled
  const paletteOpen = useStore((s) => s.paletteOpen);
  const setPaletteOpen = useStore((s) => s.setPaletteOpen);
  const titleBar = useTitleBar();
  // A click on a macOS banner (MCR-180): Live opens its session; the app holds what would leave for the operator
  useEffect(() => installBannerHold(), []);

  return (
    <Workbench
      registry={registry}
      surface={surface}
      onSurface={setSurface}
      menu={menu}
      commandContext={commandContext}
      useCommandContext={useCommandContext}
      onMenuOpen={flushEditorChanges}
      nativeMenu={onMenuCommand}
      status={{ pinned: statusBarPinned, onPinnedChange: setStatusBarPinned }}
      // macOS: the top bar is the window's title bar (MCR-138); elsewhere, and in reader windows, a native one
      titleBar={titleBar}
      palette={{
        open: paletteOpen, onOpenChange: setPaletteOpen, enabled: surface === 'sessions',
        label: 'Control panel', placeholder: 'Search sessions, tickets, models, or commands…',
      }}
      settings={{ open: settingsOpen, initialTab: settingsTarget === 'supervisor' ? 'roles' : settingsTarget, onOpenChange: setSettingsOpen }}
      appearance={{ theme, setTheme }}
    />
  );
};

export default App;
