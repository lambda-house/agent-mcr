import type { KnownRuntimePlugin, RuntimePluginState } from '../plugins/runtime';
import { FORMER_IDS, SHIPPED_PLUGINS } from '../plugins/shipped';
import type { LinkSnapshot, PluginLink } from './pluginLinks';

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
  /** Agent MCR comes with a plugin of this id: it runs whenever this copy does not, by one switch among the built-in ones */
  shipped?: boolean;
  /** The id is a former one of a shipped plugin: this copy never runs */
  former?: {
    /** What the plugin is called now */
    name: string;
    /** Its link at the new id, for the person to confirm; none when that id is linked already */
    moved?: PluginLink;
    /** The plugins folder, while the old copy is in it */
    dir?: string;
  };
}

export interface CardState {
  label: string;
  tone: 'neutral' | 'ok' | 'warn' | 'danger';
  /** What the label does not say; the plugin's own description comes after it */
  text?: string;
  /** What the person can do about it; a card with one comes first */
  action?: 'approve' | 'build' | 'retry' | 'move';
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

function replaced({ id, link, former }: PluginCard): CardState {
  const { name, moved, dir } = former!;
  const parts = [`${name} comes with Agent MCR now, among the built-in plugins below, so this old copy never runs.`];
  if (link && moved) parts.push(`To go on building it from your own source, move the link to its new ID.${link.trusted ? ' The trust does not move with it: you are asked again.' : ''}`);
  else if (link) parts.push('Its new ID is linked already: unlink this one.');
  if (dir) parts.push(`You can delete the folder ${id} in ${dir}.`);
  return { label: 'Replaced', tone: link ? 'warn' : 'neutral', text: parts.join(' '), action: link && moved ? 'move' : undefined };
}

export function cardState(card: PluginCard, featureOn: boolean): CardState {
  if (card.former) return replaced(card);
  const state = ownState(card, featureOn);
  if (!card.shipped) return state;
  const which = card.running === undefined ? 'The version that comes with Agent MCR is used instead.' : 'This copy is used instead of the version that comes with Agent MCR.';
  return { ...state, text: state.text ? `${state.text} ${which}` : which };
}

function ownState(card: PluginCard, featureOn: boolean): CardState {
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
  // Files that only lie there, while the app has its own: nothing waits for the person
  if (card.shipped && !link && card.known && card.known.approvedDigest === undefined) return { label: 'Not used', tone: 'neutral', text: 'You have not approved this copy.' };
  if (waitsForApproval(card)) return waiting(card);
  if (!card.known) return { label: 'No build yet', tone: 'neutral', text: 'Its source is linked. Build it, or edit the source, to get the plugin.' };
  if (running === undefined) return { label: 'Not running', tone: 'neutral', text: 'It is approved, but not loaded.' };
  if (!card.enabled) return { label: 'Switched off', tone: 'neutral' };
  return { label: 'Running', tone: 'ok' };
}

/** The link of a plugin whose id changed, where its source and command are now by the same names */
const movedLink = ({ id, sourceDir, buildCommand, buildCwd }: PluginLink, now: string): PluginLink => ({
  id: now, sourceDir: sourceDir.replace(new RegExp(`([\\\\/])${id}([\\\\/]*)$`), `$1${now}$2`), buildCommand: buildCommand.split(id).join(now), buildCwd,
});

/** Every plugin once: those with something for the person to do first, then by name. */
export function pluginCards(state: RuntimePluginState, links: LinkSnapshot[], enabled: (id: string) => boolean, featureOn: boolean): PluginCard[] {
  const failed = [...state.errors.keys()].filter((id) => PLUGIN_ID.test(id));
  const ids = new Set([...state.known.keys(), ...links.map((l) => l.id), ...failed]);
  const cards = [...ids].map((id): PluginCard => {
    const known = state.known.get(id);
    const loaded = state.loaded.get(id);
    const link = links.find((l) => l.id === id);
    const now = FORMER_IDS.get(id);
    const by = SHIPPED_PLUGINS.find((p) => p.id === (now ?? id));
    const former = by && now ? {
      name: by.name, dir: state.errors.has(id) ? state.dir : undefined,
      moved: link && !links.some((l) => l.id === now) ? movedLink(link, now) : undefined,
    } : undefined;
    return {
      id, known, name: known?.manifest.name ?? id, running: loaded?.manifest.version, enabled: loaded && enabled(id),
      error: state.errors.get(id), link, shipped: !!by && !now, former,
    };
  });
  const rank = (card: PluginCard) => (cardState(card, featureOn).action ? 0 : 1);
  return cards.sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
}
