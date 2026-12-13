import { createMenuStore, type Command as WorkbenchCommand, type MenuItem as WorkbenchMenuItem, type Submenu as WorkbenchSubmenu } from '@lambda-house/workbench';
import { useMemo } from 'react';
import { focusedGroupOf, readerCommands, type ReaderState } from '@lambda-house/reader';
import { journalCommands } from '@lambda-house/journal';
import { layoutCommands, windowCommands, zoomCommands } from '@lambda-house/workbench';
import { useStore, panelShown, type AppState } from '../store';
import { useReader } from '../reader';
import { reader } from '../readerHost';
import { journal } from '../journal';
import { liveNav } from './liveNav';
import { terminalTask, TASK_SHORTCUT } from './terminalTask';
import { PLATFORM } from './platform';
import { documentWindowPath } from './documentWindow';

// The app's commands in one place: the main menu shows them (MainMenu.tsx)
// and the keyboard handler in App.tsx runs them, so a command, its place in
// the menu and its shortcut are defined once.

// ============================================================
// Commands: the types and helpers are the workbench's
// ============================================================

/** What a command's `enabled` and `checked` read: the app's state and the reader's. */
export type CommandContext = AppState & { reader: ReaderState };

export type Command = WorkbenchCommand<CommandContext>;
export type Submenu = WorkbenchSubmenu<CommandContext>;
export type MenuItem = WorkbenchMenuItem<CommandContext>;
export type { Shortcut } from '@lambda-house/workbench';
export { commandForKey, formatShortcut, isSubmenu, menuCommands } from '@lambda-house/workbench';

/** The menu App builds, for the command palette. */
export const appMenu = createMenuStore<CommandContext>();

/** The command context now (the native menu, the palette). */
export const commandContext = (): CommandContext => ({ ...useStore.getState(), reader: useReader.getState() });

/** The command context as a hook, for the main menu while it is open: re-renders on changes in either store. */
export function useCommandContext(): CommandContext {
  const app = useStore();
  const readerState = useReader((s) => s);
  return useMemo(() => ({ ...app, reader: readerState }), [app, readerState]);
}

/** The main menu, top to bottom: Agent MCR's commands, the reader's, the journal's and the workbench's. */
export function buildMenu(): MenuItem[] {
  const state = useStore.getState;
  const documents = useReader.getState;
  /**
   * Commands that act on what the Documents surface shows (a memory window's
   * document). They wait while another surface is shown, by key, in the menu
   * and from the native menu, whose events look at `enabled` but not at the
   * surface: in the main window, which has no Documents surface, they never run.
   */
  const inDocuments = () => state().surface === 'documents';
  const onDocuments = (command: Command): Command => ({
    ...command,
    surface: 'documents',
    enabled: (s) => s.surface === 'documents' && (command.enabled?.(s) ?? true),
    run: () => { if (inDocuments()) command.run(); },
  });
  const doc = readerCommands(reader);
  const journalCmd = journalCommands(journal);
  const win = windowCommands({
    // The palette (the command panel) works in Sessions: over Documents its key stays free
    palette: { open: () => state().setPaletteOpen(true), enabled: () => state().surface === 'sessions', label: 'Command Panel…' },
    settings: { open: () => state().setSettingsOpen(true) },
    theme: { get: () => state().theme, set: (theme) => state().setTheme(theme) },
    statusBar: { pinned: () => state().statusBarPinned, setPinned: (pinned) => state().setStatusBarPinned(pinned) },
  });
  const [splitPaneRight, splitPaneDown, closePane, focusNext, focusPrevious, resetLayout] = layoutCommands();
  // Zoom acts on the focused pane; before any pane had the focus, on the document
  const [zoomIn, zoomOut, resetZoom] = zoomCommands({
    get: () => focusedGroupOf(documents()).zoom,
    // Not a document group nobody sees (the main window)
    step: (direction) => { if (inDocuments()) (direction === 0 ? documents().resetZoom() : direction > 0 ? documents().zoomIn() : documents().zoomOut()); },
  });

  return [
    onDocuments(doc.save),
    {
      label: 'Export As',
      items: [onDocuments(doc.exportMarkdown), onDocuments(doc.exportHtml)],
    },
    onDocuments(doc.saveAll),
    'separator',
    {
      label: 'View',
      items: [
        onDocuments({
          id: 'view.filePanel',
          label: 'Agent Documents',
          shortcut: { mod: true, key: 'b' },
          checked: (s) => panelShown(s, 'agent-docs'),
          run: () => state().togglePanel('agent-docs'),
        }),
        onDocuments({
          id: 'view.toc',
          label: 'Table of Contents',
          shortcut: { mod: true, shift: true, key: 'o' },
          checked: (s) => panelShown(s, 'contents'),
          run: () => state().toggleTocVisible(),
        }),
        // The app-wide counters, from the chart button left of Settings (MCR-495); a memory window has no Live list
        {
          id: 'view.allSessionStats',
          label: 'All Session Stats',
          checked: (s) => s.allStatsOpen,
          enabled: () => !documentWindowPath,
          run: () => { if (!documentWindowPath) state().setAllStatsOpen(!state().allStatsOpen); },
        },
        win.pinStatusBar,
        'separator',
        onDocuments(doc.splitRight),
        onDocuments(doc.splitDown),
        splitPaneRight,
        splitPaneDown,
        closePane,
        focusNext,
        focusPrevious,
        resetLayout,
        'separator',
        zoomIn,
        zoomOut,
        resetZoom,
        'separator',
        win.darkTheme,
        win.lightTheme,
      ],
    },
    {
      label: 'Edit',
      items: [
        onDocuments(doc.editDocument),
        // MCR-125: the passage selected in the terminal that last had the keyboard, with the
        // operator's question, asked in a session of its own (S1, an agent's) or copied as a task
        {
          id: 'edit.copyAsTask',
          label: 'Ask About Terminal Selection…',
          // macOS only: elsewhere Ctrl+Shift+C is the terminal's copy
          shortcut: PLATFORM === 'macos' ? { ...TASK_SHORTCUT } : undefined,
          enabled: () => terminalTask.current?.hasSelection() ?? false,
          run: () => terminalTask.current?.open(),
        },
      ],
    },
    {
      label: 'Search',
      items: [
        win.palette,
        onDocuments(doc.find),
      ],
    },
    {
      label: 'Tabs',
      items: [
        onDocuments(doc.nextTab),
        onDocuments(doc.previousTab),
        // Through the Live view's history while it is shown, the document tabs' on the Documents
        // surface (a memory window), nothing elsewhere (MCR-108). One command per key: the first
        // command that matches a key is the one that runs
        {
          ...doc.back,
          aliases: PLATFORM === 'macos' ? [{ mod: true, key: '[' }] : [],
          enabled: (s) => liveNav.current ? liveNav.current.canBack() : s.surface === 'documents' && doc.back.enabled?.(s) !== false,
          run: () => { if (liveNav.current) liveNav.current.back(); else if (inDocuments()) doc.back.run(); },
        },
        {
          ...doc.forward,
          aliases: PLATFORM === 'macos' ? [{ mod: true, key: ']' }] : [],
          enabled: (s) => liveNav.current ? liveNav.current.canForward() : s.surface === 'documents' && doc.forward.enabled?.(s) !== false,
          run: () => { if (liveNav.current) liveNav.current.forward(); else if (inDocuments()) doc.forward.run(); },
        },
        'separator',
        onDocuments(doc.closeTab),
        onDocuments(doc.closeAllTabs),
        onDocuments(doc.reopenClosedTab),
      ],
    },
    {
      label: 'Past',
      items: [{ ...journalCmd.refresh, surface: 'sessions' }, { ...journalCmd.newList, surface: 'sessions' }],
    },
    'separator',
    win.settings,
  ];
}
