import { useMemo, type ReactNode } from 'react';
import { SettingsDialog, appearanceTab, shortcutsTab, usePlugins, type SettingsTab } from '@lambda-house/workbench';
import { createPlugin, pluginRegistry } from '../sdk';
import { documentWindowPath } from '../../utils/documentWindow';
import { useTitleBar } from '../../utils/windowChrome';
import { appMenu } from '../../utils/commands';
import { useStore } from '../../store';
import SimpleWorkspace from './SimpleWorkspace';
import './rex-mode.css';

function RexModeShell({ children }: { children: ReactNode }) {
  const titleBar = useTitleBar();
  const settingsOpen = useStore((s) => s.settingsOpen);
  const setSettingsOpen = useStore((s) => s.setSettingsOpen);
  const theme = useStore((s) => s.theme);
  const setTheme = useStore((s) => s.setTheme);
  const revision = usePlugins(pluginRegistry.workbench);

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
      <SimpleWorkspace titleBar={titleBar} />
      <SettingsDialog open={settingsOpen} onClose={() => setSettingsOpen(false)} tabs={settingsTabs} />
    </>
  );
}

export const plugin = createPlugin({
  id: 'rex-mode',
  name: 'Simple Mode (Rex)',
  version: '1.0.0',
  description:
    'Minimalist Rex-style workspace (sidebar + tabs + split terminals + Control Panel). Enable this plugin to use Simple Mode; disable it to return to the full Workbench UI.',
  defaultDisabled: true,
  setup(api) {
    api.registerAppWrapper({
      id: 'rex-mode',
      order: 0,
      wrap: (children) => <RexModeShell>{children}</RexModeShell>,
    });
  },
});

export default plugin;
