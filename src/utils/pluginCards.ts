import type { KnownRuntimePlugin, RuntimePluginState } from '../plugins/runtime';
import type { LinkSnapshot } from './pluginLinks';

// Settings → Plugins (MCR-685): one card per runtime plugin, from the three
// places that know of it: the plugins folder with its approvals, what this
// window runs, and the linked sources the service builds.

export interface PluginCard {
  id: string;
  name: string;
  /** The files in the plugins folder; none before the first build, or when they cannot be read */
  known?: KnownRuntimePlugin;
  /** The version this window runs, which may be older than the files */
  running?: string;
  /** Whether the person has it switched on; undefined while it is not loaded */
  enabled?: boolean;
  /** Why it did not load, or crashed */
  error?: string;
  link?: LinkSnapshot;
}

export interface CardState {
  label: string;
  tone: 'neutral' | 'ok' | 'warn' | 'danger';
  /** What the label does not say; the plugin's own description comes after it */
  text?: string;
  /** What the person can do about it; a card with one comes first */
  action?: 'approve' | 'build' | 'retry';
}

const PLUGIN_ID = /^[a-z0-9][a-z0-9_-]{0,63}$/;

/** Errors of the folder or the approvals file, not of one plugin */
export const folderErrors = (state: RuntimePluginState): string[] =>
  [...state.errors].filter(([id]) => !PLUGIN_ID.test(id)).map(([, message]) => message);

export const waitsForApproval = ({ known }: PluginCard): boolean => !!known && known.approvedDigest !== known.digest;

/** An error as a sentence */
const sentence = (text: string) => text[0].toUpperCase() + text.slice(1).replace(/\.$/, '') + '.';

function waiting(card: PluginCard): CardState {
  const approvedBefore = card.known?.approvedDigest !== undefined;
  const label = 'Waiting for your approval';
  if (card.link?.trusted) {
    // Put there another way, or built before the trust or while runtime plugins were off: which one is not known here
    const meanwhile = card.running ? `Version ${card.running} runs until then.` : 'It does not run until then.';
    return { label, tone: 'warn', text: `These files were not approved as a build of the trusted source. Rebuild it or approve them here. ${meanwhile}`, action: 'approve' };
  }
  const what = approvedBefore ? 'Its files changed since you approved it.' : 'It does not run until you approve it. Approve it only if you wrote it or trust who did.';
  const meanwhile = card.running ? ` Version ${card.running} runs until you approve them.` : approvedBefore ? ' It does not run until you approve them.' : '';
  return { label, tone: 'warn', text: what + meanwhile, action: 'approve' };
}

export function cardState(card: PluginCard, featureOn: boolean): CardState {
  const { link, error, running } = card;
  const status = link?.status;
  if (status?.state === 'error') {
    const reason = status.error || 'The build command failed';
    const folder = /^(Source folder|Cannot watch|Edits are not watched)/.test(reason);
    return { label: folder ? 'Source folder problem' : 'Build failed', tone: 'danger', text: `${sentence(reason)}${running ? ` Version ${running} still runs.` : ''}`, action: 'build' };
  }
  if (error) {
    const crashed = error.startsWith('crashed');
    return { label: crashed ? 'Crashed' : 'Did not load', tone: 'danger', text: `${sentence(error)}${crashed ? ' Agent MCR goes on without it.' : ''}`, action: 'retry' };
  }
  if (status?.state === 'building') return { label: 'Building…', tone: 'neutral', text: running ? `Version ${running} runs meanwhile.` : 'The background service builds its source.' };
  if (!featureOn) return { label: 'Not running', tone: 'neutral', text: 'Runtime plugins are off.' };
  if (waitsForApproval(card)) return waiting(card);
  if (!card.known) return { label: 'No build yet', tone: 'neutral', text: 'Its source is linked. Build it, or edit the source, to get the plugin.' };
  if (running === undefined) return { label: 'Not running', tone: 'neutral', text: 'It is approved, but not loaded.' };
  if (!card.enabled) return { label: 'Switched off', tone: 'neutral' };
  return { label: 'Running', tone: 'ok' };
}

/** Every plugin once: those with something for the person to do first, then by name. */
export function pluginCards(state: RuntimePluginState, links: LinkSnapshot[], enabled: (id: string) => boolean, featureOn: boolean): PluginCard[] {
  const failed = [...state.errors.keys()].filter((id) => PLUGIN_ID.test(id));
  const ids = new Set([...state.known.keys(), ...links.map((l) => l.id), ...failed]);
  const cards = [...ids].map((id): PluginCard => {
    const known = state.known.get(id);
    const loaded = state.loaded.get(id);
    return {
      id, known, name: known?.manifest.name ?? id, running: loaded?.manifest.version, enabled: loaded && enabled(id),
      error: state.errors.get(id), link: links.find((l) => l.id === id),
    };
  });
  const rank = (card: PluginCard) => (cardState(card, featureOn).action ? 0 : 1);
  return cards.sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
}
