// Feature channels (features.rs): the preset the person chose (Stable, Beta,
// Experimental) and the features that are not stable, each on or off. A flag
// decides what the app offers, never what the service allows.
import { invoke } from '@tauri-apps/api/core';
import { useEffect } from 'react';
import { create } from 'zustand';
import { HARNESS_PREFERENCES_CHANGED } from './harness';

export type Channel = 'stable' | 'beta' | 'alpha';

export const FEATURE = {
  supervision: 'supervision',
  planFirst: 'plan-first',
  memory: 'memory',
  work: 'work',
  slack: 'slack',
  localModel: 'local-model',
  codexHooks: 'codex-hooks',
  programStatus: 'program-status',
  outsideAgents: 'outside-agents',
  deliveringLead: 'delivering-lead',
  referenceLinks: 'reference-links',
  askInSession: 'ask-in-session',
  workUnits: 'work-units',
  conversationView: 'conversation-view',
  runtimePlugins: 'runtime-plugins',
  autoModeRoots: 'auto-mode-roots',
  track: 'track',
} as const;
export type FeatureId = typeof FEATURE[keyof typeof FEATURE];

export interface FeatureState {
  id: FeatureId; channel: Channel; label: string; summary: string;
  on: boolean;
  /** Its own settings have it on: it stays on and cannot be switched off here */
  inUse: boolean;
  /** The person's own switch, when there is one */
  own: boolean | null;
}
export interface FeaturesStatus {
  preset: Channel;
  /** False: never chosen (an install from before this file), or the welcome card not yet answered */
  chosen: boolean;
  /** A new install whose welcome card has not asked yet: its preset (Stable) holds meanwhile */
  pending?: boolean;
  features: FeatureState[];
  /** previews.json (MCR-251) says supervision is off */
  previewsSupervisionOff?: boolean;
}
/** `onlyIfUnset`: the backend applies it only while the kept file has no preset at all, checked under its lock */
export interface FeaturesChange { preset?: Channel; pending?: boolean; onlyIfUnset?: boolean; id?: FeatureId; on?: boolean; clear?: boolean }

export const FEATURES_CHANGED = 'features-changed';

export const CHANNEL_LABEL: Record<Channel, string> = { stable: 'Stable', beta: 'Beta', alpha: 'Experimental' };
export const PRESET_SUMMARY: Record<Channel, string> = {
  stable: 'What is ready for everyone: agent sessions, Live, Past, Changes, Documents, Usage and the tools sessions use to talk to each other.',
  beta: 'Also roles and supervision (Supervisor, Cockpit, executors), plan first by default, links for tickets and pull requests, asking about a selection in a sub-session, and the Conversation view. Working, still being checked.',
  alpha: 'Also memory, the Work pane, Slack, the local model server, Codex hooks, program status queries, outside supervisors, delivering leads, Agent Units, runtime plugins (each one still waits for your approval), adding auto-mode roots and the Timeline of a session. Early: expect rough edges.',
};

export const featuresApi = {
  status: () => invoke<FeaturesStatus>('features_status'),
  /** One write at a time, in the order asked: each answer is the state its write left, read under the backend's lock */
  set: (change: FeaturesChange) => {
    const next = writing.then(() => write(change));
    writing = next.catch(() => {});
    return next;
  },
};

let writing: Promise<unknown> = Promise.resolve();
const write = async (change: FeaturesChange) => {
    const s = await invoke<FeaturesStatus>('features_set', { change });
    useFeatures.getState().loaded(s);
    // The start menu's roles depend on it: Live asks the harness status again
    window.dispatchEvent(new Event(FEATURES_CHANGED));
    window.dispatchEvent(new Event(HARNESS_PREFERENCES_CHANGED));
    return s;
};

interface FeaturesStore {
  status: FeaturesStatus | null;
  /** Counts the answers of writes: a read that started before the last one is older than it */
  writes: number;
  loaded: (s: FeaturesStatus) => void;
  refresh: () => Promise<void>;
}

export const useFeatures = create<FeaturesStore>((set, get) => ({
  status: null,
  writes: 0,
  loaded: (status) => set(s => ({ status, writes: s.writes + 1 })),
  refresh: async () => {
    const before = get().writes;
    try {
      const status = await featuresApi.status();
      // A write answered meanwhile: its status is newer than this read's
      if (get().writes === before) set({ status });
    } catch { /* no backend (tests, a page without Tauri): unknown stays unknown */ }
  },
}));

/**
 * Whether a feature is on. Before the first answer it is what an install
 * that never chose has (the Beta preset), so nothing flickers away on an
 * earlier install; alpha features wait for the answer.
 */
export function featureOn(status: FeaturesStatus | null, id: FeatureId): boolean {
  const f = status?.features.find(x => x.id === id);
  if (f) return f.on;
  if (id === FEATURE.workUnits || id === FEATURE.runtimePlugins || id === FEATURE.autoModeRoots) return false; // Requires explicit backend support
  if (status) return true; // A stable feature, or one this build's backend does not know
  return id === FEATURE.supervision || id === FEATURE.planFirst;
}

let watching = false;
/**
 * Reads the status once for this window, and again each time the window is
 * looked at: a change made in another window (Settings in a memory reader,
 * or the main window seen from a reader) reaches this one. Every reader of
 * the status calls it
 */
export function watchFeatures(): boolean {
  if (watching) return false;
  watching = true;
  void useFeatures.getState().refresh();
  window.addEventListener('focus', () => void useFeatures.getState().refresh());
  return true;
}

/** Whether a feature is on, kept fresh across the window */
export function useFeature(id: FeatureId): boolean {
  const status = useFeatures(s => s.status);
  useEffect(() => { watchFeatures(); }, []);
  return featureOn(status, id);
}

/**
 * An install from before channels that finished its welcome card: keep
 * what it had, written down once (owner's decision of 10 Dec 2026). Its
 * features in use stay on by themselves; delivering leads were offered.
 */
export async function keepEarlierInstall(status: FeaturesStatus, welcome: 'shown' | 'done' | undefined): Promise<FeaturesStatus | null> {
  if (status.chosen || status.pending || welcome !== 'done') return null;
  // One write, and only while the kept file has no preset: a stop between two writes, or a status read before
  // a newer write, never turns a chosen or pending install into an earlier one
  return featuresApi.set({ preset: 'beta', id: FEATURE.deliveringLead, on: true, onlyIfUnset: true });
}

/**
 * A new install answered the background question: Stable holds from then
 * on until the card asks, so a card left without an answer (a first session
 * started from the list) never makes it look like an earlier install
 */
export async function holdStableUntilAsked(status: FeaturesStatus | null): Promise<void> {
  if (status?.chosen || status?.pending) return;
  await featuresApi.set({ preset: 'stable', pending: true, onlyIfUnset: true });
}
