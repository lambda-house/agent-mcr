import { Fragment, useEffect, useMemo, useRef, type ReactNode } from 'react';
import { Moon, Search, Settings, Sun } from 'lucide-react';
import { cx } from '@lambda-house/ui';
import { Shell, type ShellProps } from './Shell';
import { MainMenu } from './MainMenu';
import { SettingsDialog, appearanceTab, shortcutsTab, type SettingsTab } from './settings';
import { WindowMenuContext, commandForKey, commandTitle, matchesShortcut, menuCommands, type MenuItem } from './commands';
import { WINDOW_COMMANDS } from './windowCommands';
import { usePlugins, type PluginRegistry } from './plugins';
import { ProviderPalette, commandProvider } from './Palette';
import type { PaneType } from './LayoutView';
import type { ShellView } from './Shell';

// The window an app assembles from plugins (shared UI spec §3.3, §5.7): the
// shell with the surfaces plugins bring, the main menu, the palette, settings
// and theme buttons at the end of the bar, the one Settings dialog with their
// tabs, the palette of their providers and the menu's commands, their
// overlays, all inside their wrappers. The menu's shortcuts work in the whole
// window, and the native menu runs its commands by id. The app keeps what its
// commands read: the shown surface, whether Settings or the palette is open,
// the theme.

export interface WorkbenchProps<C> {
  registry: PluginRegistry;
  /** The shown surface; the app keeps it (its commands read it). */
  surface: string;
  onSurface: (surface: string) => void;
  /** The main menu: the app's commands, grouped. Their keys run them on the shown surface. */
  menu: MenuItem<C>[];
  /** What the commands' `enabled` and `checked` read now (the native menu)… */
  commandContext: () => C;
  /** …and as a hook, re-rendering on changes (the main menu while it is open). */
  useCommandContext: () => C;
  /** Before the main menu opens (the editor passes on its pending typing). */
  onMenuOpen?: () => void;
  /** The native menu's events: `run` gets a command's id. Returns how to stop listening. */
  nativeMenu?: (run: (commandId: string) => void) => Promise<() => void>;
  status?: ShellProps['status'];
  /** Whether the top bar is the window's title bar (the app knows its window and full screen). Native by default. */
  titleBar?: ShellProps['titleBar'];
  /**
   * The palette: what the plugins' providers find, then the menu's commands.
   * The ⌕ at the end of the bar opens it; while `enabled` is false the ⌕ is
   * disabled and an open palette closes. Without it, neither.
   */
  palette?: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    enabled?: boolean;
    /** Names it for screen readers ("Command palette"). */
    label?: string;
    placeholder?: string;
  };
  /** The Settings dialog: the ⚙ at the end of the bar opens it. */
  settings: { open: boolean; initialTab?: string; onOpenChange: (open: boolean) => void };
  /** The theme: the Appearance tab and the ☾/☀ at the end of the bar. Without it, neither. */
  appearance?: Parameters<typeof appearanceTab>[0];
  className?: string;
}

/** A view's pane types: what plugins contributed for it, by type. */
export function usePaneTypes(registry: PluginRegistry, view: string): Record<string, PaneType> {
  const revision = usePlugins(registry);
  return useMemo(
    () => Object.fromEntries(registry.items('workbench:pane-type').filter((p) => p.view === view).map((p) => [p.type.type, p.type])),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [registry, view, revision],
  );
}

/** A surface's views: what plugins contributed for it, by `order` (draw them with ShellViews). */
export function useViews(registry: PluginRegistry, surface: string): ShellView[] {
  const revision = usePlugins(registry);
  return useMemo(
    () => registry.items('workbench:view').filter((view) => view.surface === surface),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [registry, surface, revision],
  );
}

/** The menu's shortcuts in the whole window: a key runs its command on the shown surface. */
function useCommandKeys<C>(menu: MenuItem<C>[], surface: string): void {
  const shown = useRef(surface);
  shown.current = surface;
  useEffect(() => {
    const commands = menuCommands(menu);
    const onKeyDown = (e: KeyboardEvent) => {
      // Already handled: the editor's own keys (its find, Ctrl+S, Alt+arrows)
      if (e.defaultPrevented) return;
      const command = commandForKey(commands, e, shown.current);
      if (command) {
        e.preventDefault();
        command.run();
        return;
      }
      // A command's key on another surface does nothing, rather than the browser's own (print, close)
      if (commands.some((c) => [c.shortcut, ...(c.aliases ?? [])].some((shortcut) => shortcut && matchesShortcut(e, shortcut)))) e.preventDefault();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [menu]);
}

/**
 * At the right end of the bar, on every surface (spec §5.1): the palette,
 * the plugins' window tools, Settings, the theme. Their tooltips are the menu's commands (with their keys).
 */
function WindowTools<C>({ registry, menu, palette, settings, appearance }: Pick<WorkbenchProps<C>, 'registry' | 'menu' | 'palette' | 'settings' | 'appearance'>) {
  const commands = menuCommands(menu);
  const title = (id: string, fallback: string) => {
    const command = commands.find((c) => c.id === id);
    return command ? commandTitle(command) : fallback;
  };
  const theme = appearance?.theme;
  return (
    <div className="wb-tool-group">
      {palette && (
        <button type="button" className="wb-tool" onClick={() => palette.onOpenChange(true)} disabled={palette.enabled === false} title={title(WINDOW_COMMANDS.palette, 'Command Palette')}>
          <Search size={16} />
        </button>
      )}
      {registry.items('workbench:window-tool').map((tool) => <Fragment key={tool.id}>{tool.render()}</Fragment>)}
      <button type="button" className="wb-tool" onClick={() => settings.onOpenChange(true)} title={title(WINDOW_COMMANDS.settings, 'Settings')}>
        <Settings size={16} />
      </button>
      {appearance && (
        <button
          type="button"
          className="wb-tool"
          onClick={() => appearance.setTheme(theme === 'dark' ? 'light' : 'dark')}
          title={theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'}
        >
          {theme === 'dark' ? <Sun size={16} /> : <Moon size={16} />}
        </button>
      )}
    </div>
  );
}

/** The native menu runs the menu's commands by id, when they are enabled. */
function useNativeMenu<C>(menu: MenuItem<C>[], context: () => C, nativeMenu: WorkbenchProps<C>['nativeMenu']): void {
  const read = useRef(context);
  read.current = context;
  useEffect(() => {
    if (!nativeMenu) return;
    let disposed = false;
    let stop: (() => void) | undefined;
    nativeMenu((id) => {
      const command = menuCommands(menu).find((item) => item.id === id);
      if (command && (!command.enabled || command.enabled(read.current()))) command.run();
    }).then((unlisten) => {
      if (disposed) unlisten();
      else stop = unlisten;
    }).catch((error) => console.error('Failed to listen for menu commands:', error));
    return () => { disposed = true; stop?.(); };
  }, [menu, nativeMenu]);
}

export function Workbench<C>({
  registry, surface, onSurface, menu, commandContext, useCommandContext, onMenuOpen,
  nativeMenu, status, titleBar, palette, settings, appearance, className,
}: WorkbenchProps<C>) {
  usePlugins(registry);
  useCommandKeys(menu, surface);
  useNativeMenu(menu, commandContext, nativeMenu);

  // The palette can't stay open where it can't open (Agent MCR's, outside Sessions)
  const paletteStuck = !!palette?.open && palette.enabled === false;
  useEffect(() => { if (paletteStuck) palette?.onOpenChange(false); }, [paletteStuck]);

  const current = useRef(menu);
  current.current = menu;
  const tabs: SettingsTab[] = [
    ...(appearance ? [appearanceTab(appearance)] : []),
    shortcutsTab(() => current.current),
    ...registry.items('workbench:settings-tab'),
  ];

  let window: ReactNode = (
    <div className={cx('wb-window', className)}>
      <Shell
        surfaces={registry.items('workbench:surface')}
        active={surface}
        onActivate={onSurface}
        status={status}
        titleBar={titleBar}
        menu={<MainMenu items={menu} useCommandContext={useCommandContext} onOpen={onMenuOpen} surface={surface} />}
        end={<WindowTools registry={registry} menu={menu} palette={palette} settings={settings} appearance={appearance} />}
      />
      <SettingsDialog open={settings.open} initialTab={settings.initialTab} onClose={() => settings.onOpenChange(false)} tabs={tabs} />
      {palette?.open && palette.enabled !== false && (
        <ProviderPalette
          providers={[...registry.items('workbench:palette-provider'), commandProvider(menu, commandContext, surface)]
            .filter((provider) => !provider.surface || provider.surface === surface)
            .sort((a, b) => (a.order ?? 100) - (b.order ?? 100))}
          onClose={() => palette.onOpenChange(false)}
          label={palette.label}
          placeholder={palette.placeholder}
        />
      )}
      {registry.items('workbench:overlay').map((overlay) => <Fragment key={overlay.id}>{overlay.render()}</Fragment>)}
    </div>
  );
  // The first wrapper is the outermost
  const wrappers = registry.items('workbench:wrapper');
  for (let i = wrappers.length - 1; i >= 0; i--) window = wrappers[i].wrap(window);
  return <WindowMenuContext.Provider value={menu}>{window}</WindowMenuContext.Provider>;
}
