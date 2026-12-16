import { useEffect, type ReactNode } from 'react';
import { PanelLeft } from 'lucide-react';
import { createPlugin } from '../sdk';
import { documentWindowPath } from '../../utils/documentWindow';
import { useTitleBar } from '../../utils/windowChrome';
import { PLATFORM } from '../../utils/platform';
import SimpleWorkspace from './SimpleWorkspace';
import { useRexMode } from './store';
import './rex-mode.css';

const SHORTCUT_LABEL = PLATFORM === 'macos' ? '⇧⌘M' : 'Ctrl+Shift+M';

function RexModeWrapper({ children }: { children: ReactNode }) {
  const enabled = useRexMode((s) => s.enabled);
  const toggle = useRexMode((s) => s.toggle);
  const titleBar = useTitleBar();

  // Global Cmd+Shift+M / Ctrl+Shift+M shortcut to enter Simple Mode from Full UI
  useEffect(() => {
    if (documentWindowPath || enabled) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = PLATFORM === 'macos' ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
      if (mod && e.shiftKey && !e.altKey && e.key.toLowerCase() === 'm') {
        e.preventDefault();
        toggle();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [enabled, toggle]);

  if (!documentWindowPath && enabled) {
    return <SimpleWorkspace titleBar={titleBar} />;
  }
  return <>{children}</>;
}

function RexModeButton() {
  if (documentWindowPath) return null;
  return (
    <button
      type="button"
      className="wb-mode-switch"
      title={`Switch to Simple Mode (Rex-style UI, ${SHORTCUT_LABEL})`}
      aria-label="Switch to Simple Mode"
      onClick={() => useRexMode.getState().setEnabled(true)}
    >
      <PanelLeft size={12} />
      <span>Simple</span>
    </button>
  );
}

export const plugin = createPlugin({
  id: 'rex-mode',
  name: 'Simple Mode (Rex)',
  version: '1.0.0',
  description: 'Minimalist Rex-style workspace (sidebar + tabs + split terminals + Cmd+K) with 1-click switching back to Full UI.',
  setup(api) {
    api.registerAppWrapper({
      id: 'rex-mode',
      order: 0,
      wrap: (children) => <RexModeWrapper>{children}</RexModeWrapper>,
    });

    api.registerWindowTool({
      id: 'rex-mode-switch',
      order: 5,
      render: () => <RexModeButton />,
    });

    api.registerPaletteProvider({
      id: 'rex-mode',
      order: 900,
      surface: 'sessions',
      useResults(query) {
        const q = query.trim().toLowerCase();
        const match =
          !q ||
          'switch to simple mode rex'.includes(q) ||
          'simple mode'.includes(q) ||
          'rex'.includes(q);
        if (!match) return { items: [] };
        return {
          items: [
            {
              id: 'rex-mode:enable',
              group: 'View',
              label: 'Switch to Simple Mode (Rex)',
              icon: <PanelLeft size={14} />,
              shortcut: SHORTCUT_LABEL,
              run: () => useRexMode.getState().setEnabled(true),
            },
          ],
        };
      },
    });
  },
});

export { useRexMode } from './store';
export default plugin;
