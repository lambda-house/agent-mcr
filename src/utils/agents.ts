import { useSyncExternalStore } from 'react';
import { invoke } from '@tauri-apps/api/core';

/**
 * One agent or terminal program as the backend describes it (`agents::for_page`, MCR-406): the one
 * list the start menus, Welcome, the install panel, History and Settings → Agents read, in place of
 * lists of names of their own. Every agent is on; an installed one is offered.
 */
/** How the config folder's guard reaches an agent (`envelope::Guard`) */
export type AgentGuard = 'denyRules' | 'permissionBestEffort' | 'sandbox' | 'none';

/** What the page may say of a best-effort guard: never that it protects (MCR-442) */
export const BEST_EFFORT_GUARD = 'Its permission rules are best-effort: a project\'s own OpenCode agent settings can widen them, read-only included, and a write into Agent MCR\'s settings folder from inside its working folder is not reliably denied (MCR-442).';

export interface AgentInfo {
  id: string;
  label: string;
  /** The program its line runs; null for the shell */
  program: string | null;
  kind: 'agent' | 'terminal';
  level: 'C0' | 'C1' | 'C2' | 'C3';
  /** The permission modes a role may name for it, in its own words, lowest rung first (MCR-407) */
  rungs: string[];
  /** Each word with its rung on the one ladder (D7); absent from an older service */
  ladder?: { word: string; rung: 'readOnly' | 'ask' | 'edit' | 'auto' }[];
  /** The mode its bare line starts in */
  bareMode: string | null;
  /** How the config folder's guard reaches it; absent from an older service. `permissionBestEffort`: OpenCode's block, which a project's agent rules can widen (MCR-442) */
  guard?: AgentGuard;
  /** The endpoint APIs it can be pointed at (Settings → Inference, MCR-408) */
  inference: string[];
  history: 'jsonl' | 'database' | 'none';
  resume: boolean;
  /** Its command line continues a copy of a conversation (MCR-125 S1); absent from an older service */
  fork?: boolean;
  /** Takes prompts and ends turns: it can be restarted on its conversation */
  isAgent: boolean;
  takesTasks: boolean;
  canSupervise: boolean;
  channel: 'stable' | 'beta' | 'alpha';
  /** Where it falls short of the agent contract (`envelope::conform`) */
  gaps: string[];
  /** Its maker's install guide; null for the shell */
  installDocs: string | null;
  /** What the kept install check found; null while it has not answered */
  installed: boolean | null;
  version: string | null;
}

let known: AgentInfo[] = [];
const listeners = new Set<() => void>();

/** Keeps the list the backend sent (each `harness_status` brings it); an empty or missing one is ignored */
export function setAgents(list: AgentInfo[] | undefined): void {
  if (!list?.length) return;
  known = list;
  listeners.forEach(l => l());
}

/** Asks the app for the list: no shell, no service; at start, before any status */
export async function loadAgents(): Promise<void> {
  setAgents(await invoke<AgentInfo[]>('harness_agents'));
}

export const agents = (): AgentInfo[] => known;
export const agentInfo = (id: string | undefined): AgentInfo | undefined => known.find(a => a.id === id);
export const agentLabel = (id: string): string => agentInfo(id)?.label ?? id;
/** The command an agent's session runs (`agy` for Antigravity) */
export const agentProgram = (id: string): string => agentInfo(id)?.program ?? id;
/** A program the install check looks for (every adapter but the shell) */
export const isCheckedProgram = (id: string): boolean => !!agentInfo(id)?.program;
/** Its conversations are in the session index: History, Usage, resume */
export const isIndexedAgent = (provider: string | undefined): provider is string => !!provider && (agentInfo(provider)?.history ?? 'none') !== 'none';

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

/** The list, re-rendering when a newer one arrives */
export function useAgents(): AgentInfo[] {
  return useSyncExternalStore(subscribe, agents, agents);
}

/**
 * What a start menu offers (owner, 10 Dec 2026): the installed agents and terminal programs, and the
 * shell always. `installed` is the install check's answer: null while it has not answered, when only
 * the shell is offered and the menu says it is looking; undefined when it could not tell, when every
 * one is offered and the start's own check decides.
 */
export function offered(list: AgentInfo[], installed: string[] | null | undefined): AgentInfo[] {
  return list.filter(a => !a.program || installed === undefined || (installed?.includes(a.id) ?? false));
}
