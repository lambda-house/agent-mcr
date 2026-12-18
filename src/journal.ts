import { invoke } from '@tauri-apps/api/core';
import { createJournalStore, type AnalysisStatus, type Journal, type JournalHost } from '@lambda-house/journal';
import { incident } from './utils/incidents';
import { sessionApi } from './utils/sessions';
import { isTauri } from './utils/tauri';
import { documentWindowPath } from './utils/documentWindow';

// Agent MCR's journal (@lambda-house/journal): its store, kept in localStorage
// under `agent-mcr-journal` (the layout, each list's filters, each pane's
// session), and its host, the backend's session index. No remote context and
// no Codex control: Agent MCR talks to no outside service. Resuming a session
// in Live is added where the Sessions views are (SessionWorkspace).

export const JOURNAL_STORAGE = 'agent-mcr-journal';

// The shared Journal displays host failures itself. Keep the error intact
// for its UI and send only a category to the local recorder.
function historyFailure(error: unknown): never {
  throw incident('history.request.failed', error);
}

export const journalHost: JournalHost = {
  appName: 'Agent MCR',
  get available() { return isTauri(); },

  access: () => sessionApi.access().catch(historyFailure),
  enable: () => sessionApi.enable().catch(historyFailure),
  disable: () => sessionApi.disable().catch(historyFailure),
  snapshot: () => sessionApi.snapshot().catch(historyFailure),
  // Only what changed comes across: the changed sessions with their places, the removed ones (MCR-141)
  journalSince: (stamp) => sessionApi.journalSince(stamp).catch(historyFailure),
  detail: (provider, id) => sessionApi.detail(provider, id).catch(historyFailure),
  events: (provider, id, before) => sessionApi.events(provider, id, before).catch(historyFailure),

  memoryAccess: () => sessionApi.memoryAccess().catch(historyFailure),
  enableMemories: () => sessionApi.enableMemories().catch(historyFailure),
  memories: (session) => sessionApi.memories(session).catch(historyFailure),
  readMemory: (key, session) => sessionApi.readMemory(key, session).catch(historyFailure),
  openMemoryWindow: (key, session) => sessionApi.openMemoryWindow(key, session).catch(historyFailure),

  analysis: {
    status: () => invoke<AnalysisStatus>('analysis_access').catch(historyFailure),
    enable: (grant) => invoke<boolean>('enable_analysis', { grant }).catch(historyFailure),
    revoke: () => invoke<void>('revoke_analysis').catch(historyFailure),
    query: (name, args) => invoke<Record<string, unknown>>('run_session_analysis', { name, arguments: args }).catch(historyFailure),
  },
};

/** Not in tests that run without a DOM; a memory window has no journal and keeps nothing. */
const storage = typeof localStorage === 'undefined' || documentWindowPath ? null : localStorage;

export const journal: Journal = {
  store: createJournalStore({ storage, name: JOURNAL_STORAGE }),
  host: journalHost,
};
