import type React from 'react';
import { createElement } from 'react';
import { Puzzle } from 'lucide-react';
import { PluginRegistry, useSurfaceShown, type LayoutNode, type PaletteProvider, type PluginApi as WorkbenchPluginApi, type WorkbenchView, type WorkbenchWindowTool } from '@lambda-house/workbench';
import { SESSIONS_VIEWS } from '../sessionsView';
import { carryOver } from './carryOver';
import { appDrawn, Contained } from './contain';
import type { LayoutPreset, PaneItem } from '../utils/paneLayout';
import type { HarnessStatus, Hosted, Resumable } from '../utils/harness';
import type { Session } from '../utils/sessions';

export type PluginEventMap = {
  'session:selected': { id: string };
  'session:started': { id: string; profile: string; cwd: string };
  'session:closed': { id: string };
  'pane:split': { leafId: string; dir: 'row' | 'col' };
  'pane:closed': { leafId: string };
  'doc:opened': { path: string };
  'doc:saved': { path: string };
  'command-panel:open': Record<string, never>;
};

export type PluginEventName = keyof PluginEventMap;

export interface TopTabContext {
  active: boolean;
}

/** A view of Sessions, in its switch: Live is 10, Past 200 and Integrations 220; a plugin's is 100 unless it says otherwise. */
export interface TopTabPlugin {
  id: string;
  label: string;
  title?: string;
  order?: number;
  icon: React.ReactNode;
  render: (ctx: TopTabContext) => React.ReactNode;
}

export interface LiveSidebarState {
  status: HarnessStatus | null;
  resumable: Resumable[];
  titles: Record<string, string>;
  starting: boolean;
  error: string;
  copied: boolean;
  setCopied: (v: boolean) => void;
  setError: (msg: string) => void;
  setStatus: React.Dispatch<React.SetStateAction<HarnessStatus | null>>;
  selectSession: (id: string) => void;
  openSupervisor: () => void;
  startSession: (profile?: string, cwd?: string, resumeId?: string) => Promise<void>;
  renderSessionRow: (h: Hosted) => React.ReactNode;
  openNewAgentInDir: (dir: string) => void;
  renderSupervisorMenu: (supervisor: Hosted) => React.ReactNode;
}

export interface LiveControllerContext {
  active: boolean;
  hosted: Hosted[];
  opened: string[];
  selected: string;
  /** Live's layout: the list, the panes sessions open in (session, custom and empty panes) and any panel. */
  layout: LayoutNode;
  /** The pane a session opens in. */
  focusedPane: string;
  setFocusedPane: (leafId: string) => void;
  openItem: (item: PaneItem) => void;
  assignPaneItem: (leafId: string, item: PaneItem) => void;
  clearItemFromLayout: (predicate: (item: PaneItem) => boolean) => void;
  splitPane: (leafId: string, dir: 'row' | 'col') => void;
  closePane: (leafId: string) => void;
  applyPreset: (preset: LayoutPreset) => void;
  openNewAgent: (targetLeafId?: string) => void;
  reportError: (msg: string) => void;
  sidebarState?: LiveSidebarState;
}

export interface PaneRenderContext {
  leafId: string;
  item: PaneItem;
  multiPane: boolean;
  isFocused: boolean;
  controller: LiveControllerContext;
}

export interface PaneTypePlugin {
  kind: string;
  label: string;
  renderTitle: (ctx: PaneRenderContext) => React.ReactNode;
  renderBody: (ctx: PaneRenderContext) => React.ReactNode;
}

export interface SidebarSectionPlugin {
  id: string;
  order?: number;
  render: (ctx: LiveControllerContext) => React.ReactNode;
}

export interface EmptyActionContext {
  leafId: string;
  controller: LiveControllerContext;
}

export interface EmptyActionPlugin {
  id: string;
  title: string;
  subtitle: string;
  order?: number;
  icon: React.ReactNode;
  onClick: (ctx: EmptyActionContext) => void;
}

export interface SessionBadge {
  label: string;
  tone?: 'accent' | 'muted' | 'warn';
}

export interface SessionEnricher {
  id: string;
  enrichResumable?: (r: Resumable) => { role?: string; tags?: string[]; badges?: SessionBadge[] } | null;
}

export type OverrideSlot =
  | 'live:empty-pane'
  | 'live:sidebar'
  | 'live:new-agent'
  | 'live:layout-bar'
  | 'live:pane-tools'
  | 'live:session-header';

export interface ComponentOverrideMap {
  'live:empty-pane': (ctx: EmptyActionContext & { defaultRender: () => React.ReactNode }) => React.ReactNode;
  'live:sidebar': (ctx: { controller: LiveControllerContext; defaultRender: () => React.ReactNode }) => React.ReactNode;
  'live:new-agent': (ctx: { open: boolean; onClose: () => void; controller: LiveControllerContext; defaultRender: () => React.ReactNode }) => React.ReactNode;
  'live:layout-bar': (ctx: { leavesCount: number; controller: LiveControllerContext; defaultRender: () => React.ReactNode }) => React.ReactNode;
  /** Buttons in a pane's title bar (split, close); the core shows none */
  'live:pane-tools': (ctx: { leafId: string; multiPane: boolean; controller: LiveControllerContext }) => React.ReactNode;
  'live:session-header': (ctx: {
    session: Hosted;
    leafId: string;
    multiPane: boolean;
    isFocused: boolean;
    /** The Profile pane beside the terminal (MCR-495; it was Usage, and keeps the names): the launch profile, then Usage. The open flags are true only in the focused pane, which shows the side pane */
    statsOpen: boolean;
    toggleStats: () => void;
    /** The Changes pane beside the terminal (MCR-176) */
    changesOpen: boolean;
    toggleChanges: () => void;
    /** The Memory pane beside the terminal (the button reads "Memory"; its id stays `documents`): the memory notes and agent documents of the session's folder */
    documentsOpen: boolean;
    toggleDocuments: () => void;
    controller: LiveControllerContext;
    defaultRender: () => React.ReactNode;
  }) => React.ReactNode;
}

export interface AppWrapperPlugin {
  id: string;
  order?: number;
  wrap: (children: React.ReactNode) => React.ReactNode;
}

export interface GlobalOverlayContext {
  enabled: boolean | null;
  sessions: Session[];
  directory: string;
  onClearDirectory: () => void;
  onSelectSession: (key: string) => void;
  /** Show a hosted session in Live */
  onOpenLive?: (hostedId: string) => void;
  onNavigateView: (viewId: string) => void;
  onOpenSettings: () => void;
  onRefresh: () => void;
  onEnableAccess: () => void;
}

export interface GlobalOverlayPlugin {
  id: string;
  order?: number;
  render: (ctx: GlobalOverlayContext) => React.ReactNode;
}

export interface SettingsTabPlugin {
  id: string;
  label: string;
  group?: string;
  order?: number;
  icon?: React.ReactNode;
  render: () => React.ReactNode;
}

export interface PluginApi {
  /** A view of Sessions (the workbench's `workbench:view`). */
  registerTopTab: (tab: TopTabPlugin) => void;
  /** A source of the palette's items (the workbench's `workbench:palette-provider`). */
  registerPaletteProvider: (provider: PaletteProvider) => void;
  registerPaneType: (pane: PaneTypePlugin) => void;
  registerSidebarSection: (section: SidebarSectionPlugin) => void;
  registerEmptyAction: (action: EmptyActionPlugin) => void;
  registerSessionEnricher: (enricher: SessionEnricher) => void;
  registerAppWrapper: (wrapper: AppWrapperPlugin) => void;
  registerWindowTool: (tool: WorkbenchWindowTool) => void;
  registerGlobalOverlay: (overlay: GlobalOverlayPlugin) => void;
  registerSettingsTab: (tab: SettingsTabPlugin) => void;
  overrideComponent: <K extends OverrideSlot>(slot: K, render: ComponentOverrideMap[K]) => void;
  onEvent: <E extends PluginEventName>(event: E, handler: (payload: PluginEventMap[E]) => void) => () => void;
  emitEvent: <E extends PluginEventName>(event: E, payload: PluginEventMap[E]) => void;
}

export interface McrPlugin {
  id: string;
  name: string;
  version?: string;
  description?: string;
  defaultDisabled?: boolean;
  setup: (api: PluginApi) => void | (() => void);
}

// Agent MCR's extension points, slots and events in the workbench's plugin
// registry (@lambda-house/workbench), declared by merging. Its plugins keep
// the typed API above; the registry does the rest (shared UI spec §5.7).
// Views of Sessions, palette providers, wrappers and Settings tabs go to the
// workbench's own points, which the Workbench (and Sessions, for its views)
// draws with the reader's, the journal's and the app's.
interface McrPoints {
  'sessions:overlay': GlobalOverlayPlugin;
  'live:pane-type': PaneTypePlugin;
  'live:sidebar-section': SidebarSectionPlugin;
  'live:empty-action': EmptyActionPlugin;
  'live:session-enricher': SessionEnricher;
}

declare module '@lambda-house/workbench' {
  interface WorkbenchPoints extends McrPoints {}
  interface WorkbenchSlots extends ComponentOverrideMap {}
  interface WorkbenchEvents extends PluginEventMap {}
}

/** A plugin's view of Sessions: `active` while Sessions shows it. */
function TopTabView({ tab }: { tab: TopTabPlugin }) {
  return tab.render({ active: useSurfaceShown() });
}

/** Agent MCR's plugin API on the workbench's: each register* contributes to its point. What draws is contained, so a crash is the plugin's alone. */
function mcrApi(api: WorkbenchPluginApi, onCrash: (error: unknown) => void): PluginApi {
  const contained = (owner: unknown, draw: () => React.ReactNode, fallback?: () => React.ReactNode) =>
    createElement(Contained, { owner, draw, fallback, onCrash });
  const icon = (owner: unknown, node: React.ReactNode) => node && contained(owner, () => node);
  return {
    registerTopTab: tab => api.contribute('workbench:view', {
      surface: 'sessions', id: tab.id, label: tab.label, title: tab.title, icon: icon(tab, tab.icon), order: tab.order,
      render: () => contained(tab, () => createElement(TopTabView, { tab })),
    }),
    registerPaletteProvider: provider => api.contribute('workbench:palette-provider', provider),
    registerPaneType: pane => api.contribute('live:pane-type', {
      ...pane, renderTitle: ctx => contained(pane, () => pane.renderTitle(ctx)), renderBody: ctx => contained(pane, () => pane.renderBody(ctx)),
    }),
    registerSidebarSection: section => api.contribute('live:sidebar-section', { ...section, render: ctx => contained(section, () => section.render(ctx)) }),
    registerEmptyAction: action => api.contribute('live:empty-action', { ...action, icon: icon(action, action.icon) }),
    // Live calls it while it draws its list: it gets words or nothing, never an error
    registerSessionEnricher: enricher => api.contribute('live:session-enricher', {
      ...enricher,
      enrichResumable: past => {
        try {
          const said = enricher.enrichResumable?.(past);
          return said ? { ...said, role: typeof said.role === 'string' ? said.role : undefined, tags: said.tags?.filter(tag => typeof tag === 'string') } : null;
        } catch (error) {
          // Not while Live draws: the plugin is unloaded for it
          queueMicrotask(() => onCrash(error));
          return null;
        }
      },
    }),
    // Without its wrapper the window is the full UI
    registerAppWrapper: wrapper => api.contribute('workbench:wrapper', { ...wrapper, wrap: children => {
      const app = appDrawn(() => children);
      return contained(wrapper, () => wrapper.wrap(app), () => app);
    } }),
    registerWindowTool: tool => api.contribute('workbench:window-tool', { ...tool, render: () => contained(tool, tool.render) }),
    registerGlobalOverlay: overlay => api.contribute('sessions:overlay', { ...overlay, render: ctx => contained(overlay, () => overlay.render(ctx)) }),
    // A plugin's tab without a group or icon goes under Workspace & Agent, with the puzzle
    registerSettingsTab: tab => api.contribute('workbench:settings-tab', {
      id: tab.id, label: tab.label, group: tab.group ?? 'Workspace & Agent', order: tab.order ?? 100,
      icon: icon(tab, tab.icon) ?? createElement(Puzzle, { size: 15 }), render: () => contained(tab, tab.render),
    }),
    overrideComponent: (slot, render) => {
      const draw = render as (ctx: { defaultRender?: () => React.ReactNode }) => React.ReactNode;
      const drawn: typeof draw = ctx => {
        const { defaultRender } = ctx;
        const own = defaultRender && (() => appDrawn(defaultRender));
        return contained(render, () => draw(own ? { ...ctx, defaultRender: own } : ctx), own);
      };
      api.overrideSlot(slot, drawn as typeof render);
    },
    onEvent: (event, handler) => api.onEvent(event, handler),
    emitEvent: (event, payload) => api.emitEvent(event, payload),
  };
}

/** `plugin`: the one registered then, for another may have its id since */
export type CrashHandler = (pluginId: string, error: unknown, plugin: McrPlugin) => void;

/** The registry under the names Agent MCR's code reads it by. Which plugins are off stays under agent-mcr:* in localStorage. */
class McrPluginRegistry {
  readonly workbench = new PluginRegistry(typeof localStorage === 'undefined' ? null : localStorage, 'agent-mcr');
  private crashHandlers = new Set<CrashHandler>();

  /** Something a plugin drew threw. It is no longer drawn, whoever listens. */
  onCrash = (handler: CrashHandler): (() => void) => {
    this.crashHandlers.add(handler);
    return () => { this.crashHandlers.delete(handler); };
  };

  subscribe = (fn: () => void): (() => void) => this.workbench.subscribe(fn);

  register(plugin: McrPlugin): void {
    this.workbench.register({ ...plugin, setup: api => plugin.setup(mcrApi(api, error => this.crashHandlers.forEach(fn => fn(plugin.id, error, plugin)))) });
  }

  unregister(pluginId: string): void { this.workbench.unregister(pluginId); }
  isEnabled(pluginId: string): boolean { return this.workbench.isEnabled(pluginId); }
  setEnabled(pluginId: string, enabled: boolean): void { this.workbench.setEnabled(pluginId, enabled); }
  listPlugins(): Array<Omit<McrPlugin, 'setup'> & { enabled: boolean }> { return this.workbench.listPlugins().map(({ setup: _setup, ...plugin }) => plugin); }

  /** The views of Sessions the plugins added (Agent MCR's own are Live, Past and Integrations). */
  getTopTabs(): WorkbenchView[] { return this.workbench.items('workbench:view').filter(v => v.surface === 'sessions' && !Object.keys(SESSIONS_VIEWS).includes(v.id)); }
  /** The last plugin to register a kind has it. */
  getPaneType(kind: string): PaneTypePlugin | undefined { return this.workbench.items('live:pane-type').filter(p => p.kind === kind).pop(); }
  getSidebarSections(): SidebarSectionPlugin[] { return this.workbench.items('live:sidebar-section'); }
  getEmptyActions(): EmptyActionPlugin[] { return this.workbench.items('live:empty-action'); }
  getSessionEnrichers(): SessionEnricher[] { return this.workbench.items('live:session-enricher'); }
  getAppWrappers(): AppWrapperPlugin[] { return this.workbench.items('workbench:wrapper'); }
  getGlobalOverlays(): GlobalOverlayPlugin[] { return this.workbench.items('sessions:overlay'); }
  /** Every tab of the Settings dialog: the plugins', the reader's, the journal's, the app's. */
  getSettingsTabs(): SettingsTabPlugin[] { return this.workbench.items('workbench:settings-tab'); }
  getOverride<K extends OverrideSlot>(slot: K): ComponentOverrideMap[K] | undefined { return this.workbench.slot(slot); }

  onEvent<E extends PluginEventName>(event: E, handler: (payload: PluginEventMap[E]) => void): () => void { return this.workbench.onEvent(event, handler); }
  emitEvent<E extends PluginEventName>(event: E, payload: PluginEventMap[E]): void { this.workbench.emitEvent(event, payload); }
}

if (typeof localStorage !== 'undefined') carryOver(localStorage);
export const pluginRegistry = new McrPluginRegistry();

export function createPlugin(plugin: McrPlugin): McrPlugin {
  return plugin;
}
