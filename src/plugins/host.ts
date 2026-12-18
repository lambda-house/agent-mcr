/**
 * `@agent-mcr/host` v0 (UNSTABLE).
 *
 * Host surface exposed to external runtime plugins via the static import map in
 * `index.html` and `globalThis.__MCR_HOST__`. Intentionally scoped to what
 * `rex-mode` uses; do not treat this surface as stable across host releases.
 */
import React from 'react';
import * as reactJsxRuntime from 'react/jsx-runtime';
import ReactDOM from 'react-dom';
import * as reactDomClient from 'react-dom/client';
import * as workbench from '@lambda-house/workbench';
import * as ui from '@lambda-house/ui';
import * as journalPkg from '@lambda-house/journal';
import * as lucide from 'lucide-react';

import TerminalPane from '../components/TerminalPane';
import ChangesPane from '../components/ChangesPane';
import { DocumentsPane } from '../components/SessionDocuments';
import SessionProfile from '../components/SessionProfile';
import { AppCountersList } from '../components/AllSessionStats';
import { boardPanes } from '../components/BoardView';
import PanesView from '../components/PanesView';
import { FeatureGate } from '../components/FeaturesSettings';
import AgentMark from '../components/AgentMark';
import { HostedRow, needsYou, rowIdle } from '../components/SessionRow';
import { cacheClass } from '../components/SessionMetrics';
import {
  agentProfileLabel,
  harnessApi,
  hostedState,
  liveSessionLabel,
  notAllowed,
  pathBelow,
  runningFor,
  sectionFolders,
  shellHealth,
  shortPath,
  STATE_LABEL,
  subagentActive,
  subfolderTag,
  tildePath,
  type HarnessStatus,
  type Hosted,
  type Resumable,
} from '../utils/harness';
import { NO_DRAG, topRowProps, useTitleBar, type TitleBar } from '../utils/windowChrome';
import { documentWindowPath } from '../utils/documentWindow';
import { appMenu } from '../utils/commands';
import { pickDirectory } from '../utils/tauri';
import { PLATFORM } from '../utils/platform';
import { FEATURE } from '../utils/features';
import { journal } from '../journal';
import { useStore } from '../store';
import { createPlugin, pluginRegistry } from './sdk';
import { usePluginState } from './pluginState';
import { useHostedSessions } from './hostedSessions';

/** Current unstable host API version matching `manifest.json`'s `hostApi`. */
export const HOST_API_VERSION = '0';

export type {
  HarnessStatus,
  Hosted,
  Resumable,
  TitleBar,
};

export type {
  McrPlugin,
  PluginApi,
  TopTabPlugin,
  PaneTypePlugin,
  SidebarSectionPlugin,
  EmptyActionPlugin,
  SessionEnricher,
  LiveControllerContext,
  PaneRenderContext,
  AppWrapperPlugin,
  GlobalOverlayContext,
  GlobalOverlayPlugin,
  SettingsTabPlugin,
  PluginEventName,
  PluginEventMap,
} from './sdk';

export {
  TerminalPane,
  ChangesPane,
  DocumentsPane,
  SessionProfile,
  AppCountersList,
  boardPanes,
  PanesView,
  FeatureGate,
  AgentMark,
  HostedRow,
  cacheClass,
  needsYou,
  rowIdle,
  agentProfileLabel,
  harnessApi,
  hostedState,
  liveSessionLabel,
  notAllowed,
  pathBelow,
  runningFor,
  sectionFolders,
  shellHealth,
  shortPath,
  STATE_LABEL,
  subagentActive,
  subfolderTag,
  tildePath,
  NO_DRAG,
  topRowProps,
  useTitleBar,
  documentWindowPath,
  appMenu,
  pickDirectory,
  PLATFORM,
  FEATURE,
  journal,
  useStore,
  createPlugin,
  pluginRegistry,
  usePluginState,
  useHostedSessions,
};

const hostExports = {
  HOST_API_VERSION,
  TerminalPane,
  ChangesPane,
  DocumentsPane,
  SessionProfile,
  AppCountersList,
  boardPanes,
  PanesView,
  FeatureGate,
  AgentMark,
  HostedRow,
  cacheClass,
  needsYou,
  rowIdle,
  agentProfileLabel,
  harnessApi,
  hostedState,
  liveSessionLabel,
  notAllowed,
  pathBelow,
  runningFor,
  sectionFolders,
  shellHealth,
  shortPath,
  STATE_LABEL,
  subagentActive,
  subfolderTag,
  tildePath,
  NO_DRAG,
  topRowProps,
  useTitleBar,
  documentWindowPath,
  appMenu,
  pickDirectory,
  PLATFORM,
  FEATURE,
  journal,
  useStore,
  createPlugin,
  pluginRegistry,
  usePluginState,
  useHostedSessions,
};

export interface McrHostGlobals {
  react: typeof React;
  reactJsxRuntime: typeof reactJsxRuntime;
  reactDom: typeof ReactDOM;
  reactDomClient: typeof reactDomClient;
  workbench: typeof workbench;
  ui: typeof ui;
  journal: typeof journalPkg;
  lucide: typeof lucide;
  host: typeof hostExports;
}

declare global {
  var __MCR_HOST__: McrHostGlobals | undefined;
}

/**
 * Populate `globalThis.__MCR_HOST__` with the host's live module instances
 * before any runtime plugin module is imported.
 */
export function initPluginHost(): McrHostGlobals {
  const globals: McrHostGlobals = {
    react: React,
    reactJsxRuntime,
    reactDom: ReactDOM,
    reactDomClient,
    workbench,
    ui,
    journal: journalPkg,
    lucide,
    host: hostExports,
  };
  globalThis.__MCR_HOST__ = globals;
  return globals;
}
