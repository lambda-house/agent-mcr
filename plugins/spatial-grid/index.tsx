import { Fragment, useMemo, type ReactNode } from 'react';
import { SettingsDialog, appearanceTab, shortcutsTab, usePlugins, type SettingsTab } from '@lambda-house/workbench';
import {
  appMenu,
  createPlugin,
  documentWindowPath,
  pluginRegistry,
  useStore,
  useTitleBar,
} from '@agent-mcr/host';
import GridWorkspace from './GridWorkspace';
import '@ui-sdk/core/web.css';
import './spatial-grid.css';

function SpatialGridShell({ children }: { children: ReactNode }) {
  const titleBar = useTitleBar();
  const settingsOpen = useStore((s) => s.settingsOpen);
  const setSettingsOpen = useStore((s) => s.setSettingsOpen);
  const theme = useStore((s) => s.theme);
  const setTheme = useStore((s) => s.setTheme);
  const revision = usePlugins(pluginRegistry.workbench);

  // The Workbench is replaced by the shell, so its overlays (the agents' document watcher, the
  // reader's dialogs) are drawn here instead; they sit inside the providers below.
  const overlays = useMemo(
    () => pluginRegistry.workbench.items('workbench:overlay'),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [revision],
  );

  const settingsTabs = useMemo<SettingsTab[]>(
    () => [
      appearanceTab({ theme, setTheme }),
      shortcutsTab(() => appMenu.get()),
      ...pluginRegistry.workbench.items('workbench:settings-tab'),
    ],
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [theme, setTheme, revision],
  );

  if (documentWindowPath) {
    return <>{children}</>;
  }

  return (
    <>
      <GridWorkspace titleBar={titleBar} />
      <SettingsDialog open={settingsOpen} onClose={() => setSettingsOpen(false)} tabs={settingsTabs} />
      {overlays.map((overlay) => (
        <Fragment key={overlay.id}>{overlay.render()}</Fragment>
      ))}
    </>
  );
}

export const plugin = createPlugin({
  id: 'spatial-grid',
  name: 'Spatial Grid Mode',
  version: '1.1.0',
  description:
    'See all your agents as cards on one grid, grouped by project: which ones work, what they do now and which need you. Open a card to use its terminal. While this is on, it takes the place of the usual window; turn it off to return to the full workspace.',
  defaultDisabled: true,
  setup(api) {
    api.registerAppWrapper({
      id: 'spatial-grid',
      // After the reader (10) and journal (20) providers: the shell replaces the Workbench window,
      // and the host's Memory & Documents pane needs the reader's context above it.
      order: 30,
      wrap: (children) => <SpatialGridShell>{children}</SpatialGridShell>,
    });
  },
});

export default plugin;
