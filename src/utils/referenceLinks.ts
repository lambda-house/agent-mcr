// Reference links (MCR-455): the person's setting (Settings → Links,
// reference-links.json, checked by the service) as the page holds it, and the
// matcher of each session folder that Live hands to its terminal.
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useMemo } from 'react';
import { create } from 'zustand';
import { HARNESS_PREFERENCES_CHANGED } from './harness';
import { referenceFor, referenceMatcher, rulesFor, type ReferenceMatcher, type ReferenceRules, type ReferenceSettings, type RepoKind } from './terminalLinks';

/**
 * `error`: reference-links.json is there but not valid; `settings` is then
 * empty (nothing is a link), and a save replaces the file. `found`: what such
 * a file holds when it reads as a setting, for Settings → Links to show and
 * mend; never what a terminal links by
 */
export interface ReferenceRead { settings: ReferenceSettings; error?: string; found?: ReferenceSettings }
/** A running session's folder and the project pages its git remotes name */
export interface RemoteSuggestion { folder: string; remotes: { name: string; kind: RepoKind; url: string }[] }

const NOTHING: ReferenceSettings = { jira: [], repos: [] };

interface ReferenceStore {
  settings: ReferenceSettings;
  loaded: (read: ReferenceRead) => void;
}
export const useReferenceLinks = create<ReferenceStore>(set => ({
  settings: NOTHING,
  // The same content keeps the same object, so no terminal builds its matcher again for a read that changed nothing
  loaded: read => set(s => JSON.stringify(s.settings) === JSON.stringify(read.settings) ? s : { settings: read.settings }),
}));

export const referenceLinksApi = {
  read: async () => {
    const read = await invoke<ReferenceRead>('harness_reference_links', {});
    useReferenceLinks.getState().loaded(read);
    return read;
  },
  /** Saves the setting whole (checked by the service) and reads it back */
  save: async (settings: ReferenceSettings) => {
    const read = await invoke<ReferenceRead>('harness_reference_links', { settings });
    useReferenceLinks.getState().loaded(read);
    return read;
  },
  /** By session id: the folder is the runner's, never the page's */
  suggest: (id: string) => invoke<RemoteSuggestion>('harness_reference_links_suggest', { id }),
};

let watching = false;
/** Reads the setting once, and again when the window comes back or the harness settings change: the file may be edited by hand. A read that fails keeps what was read before. */
function watch() {
  if (watching) return;
  watching = true;
  const read = () => { referenceLinksApi.read().catch(() => {}); };
  window.addEventListener('focus', read);
  window.addEventListener(HARNESS_PREFERENCES_CHANGED, read);
  read();
}

/**
 * For Live: the matcher of a session's folder, or null when the setting
 * names nothing for it. The same folder gets the same function until the
 * setting changes, so a terminal looks at its links again only then.
 */
export function useReferenceMatchers(): (cwd: string) => ReferenceMatcher | null {
  const settings = useReferenceLinks(s => s.settings);
  useEffect(() => { watch(); }, []);
  return useMemo(() => {
    const made = new Map<string, ReferenceMatcher | null>();
    return (cwd: string) => {
      if (!settings.jira.length && !settings.repos.length) return null;
      if (!made.has(cwd)) made.set(cwd, referenceMatcher(rulesFor(cwd, settings)));
      return made.get(cwd) ?? null;
    };
  }, [settings]);
}

/**
 * For the cockpit (MCR-457): the address a whole reference
 * opens under the setting of a session's folder, or null. `cwd` is the folder
 * of the session that wrote the text (for the Supervisor's part, the
 * Supervisor session's); no folder, no link. The terminal's resolver, so a
 * reference opens the same address wherever it is shown.
 */
export function useReferenceResolver(): (token: string, cwd: string | undefined) => string | null {
  const settings = useReferenceLinks(s => s.settings);
  useEffect(() => { watch(); }, []);
  return useMemo(() => {
    const made = new Map<string, ReferenceRules>();
    return (token: string, cwd: string | undefined) => {
      if (!cwd || (!settings.jira.length && !settings.repos.length)) return null;
      if (!made.has(cwd)) made.set(cwd, rulesFor(cwd, settings));
      return referenceFor(token, made.get(cwd)!);
    };
  }, [settings]);
}

/** The rules of one session's folder for a Live row (MCR-457), or null when the setting names nothing. */
export function useReferenceRules(cwd: string): ReferenceRules | null {
  const settings = useReferenceLinks(s => s.settings);
  useEffect(() => { watch(); }, []);
  return useMemo(() => (settings.jira.length || settings.repos.length ? rulesFor(cwd, settings) : null), [settings, cwd]);
}
