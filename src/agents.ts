import { useEffect } from 'react';
import { create } from 'zustand';
import { createAgents, type AgentHost } from '@lambda-house/agents';
import { disableAgentWorkspace, enableAgentWorkspace, getAgentWorkspace, isTauri, markRead, onAgentFilesChanged, readSnapshot } from './utils/tauri';
import { documentWindowPath } from './utils/documentWindow';

// Agent MCR's agent documents (@lambda-house/agents): the backend's agent
// workspace (src-tauri/src/agent.rs): the agents' own folders under ~/.claude,
// ~/.codex and ~/.gemini, and the folders sessions work in, by session folder.
// A session's Memory pane lists those of its folder (SessionDocuments.tsx).

/** What a scan begun before a Stop answers: off, nothing listed. */
const STOPPED = { enabled: false, entries: [], folders: [], watching: false };
/** Counts Stops, once as one begins and once as it ends: a scan begun before either is dropped. */
let stops = 0;

// The Tauri functions are looked up when called, not when this module loads
// (tests replace that module with only what they use).
export const agentHost: AgentHost = {
  // A memory reader window shows its one document: no list, no scans
  get available() { return isTauri() && !documentWindowPath; },
  // A scan under way when the person pressed Stop answers as the backend was
  // when it began: its answer must not turn the list back on (P3-2 of PR #30)
  workspace: async () => {
    const begun = stops;
    const answer = await getAgentWorkspace();
    return begun === stops ? answer : STOPPED;
  },
  onChange: (handler) => onAgentFilesChanged(handler),
  enable: () => enableAgentWorkspace(),
  disable: async () => {
    stops += 1;
    try { await disableAgentWorkspace(); } finally { stops += 1; }
  },
  markRead: (paths) => markRead(paths),
  readSnapshot: (path) => readSnapshot(path),
};

export const agents = createAgents(agentHost);

/** How many lists of agent documents are on screen: App's agents plugin watches the documents while one is. */
export const useAgentsShown = create<{ shown: number }>()(() => ({ shown: 0 }));

/** Count this list as on screen while `on`: the documents are scanned now, on every change and when the window gets the focus. */
export function useWatchAgents(on: boolean): void {
  useEffect(() => {
    if (!on) return;
    useAgentsShown.setState(s => ({ shown: s.shown + 1 }));
    return () => useAgentsShown.setState(s => ({ shown: s.shown - 1 }));
  }, [on]);
}
