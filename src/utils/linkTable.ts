// Settings → Links as one table (MCR-675): what an agent writes and what it
// opens, entry by entry, and the entries of a setting that stand in each
// other's way. Pure: the page draws what these return.
//
// What a form opens is asked of `referenceMatcher`, which is what a terminal
// links by, so the table cannot show a link the terminal would not make. `conflicts`
// marks with `error` exactly what `Settings::validate` in reference_links.rs
// refuses for naming one thing twice: both run `conflicts` in
// `src-tauri/src/reference_cases.json`.
import { components, listed, projectNames, projectPath, rulesFor, referenceMatcher, type FolderRepo, type JiraSite, type ReferenceRules, type ReferenceSettings, type RepoKind } from './terminalLinks';

export type LinkList = 'jira' | 'repos';
export type LinkGroup = 'jira' | RepoKind;
export const GROUPS: { group: LinkGroup; label: string }[] = [{ group: 'jira', label: 'Jira' }, { group: 'github', label: 'GitHub' }, { group: 'gitlab', label: 'GitLab' }];
export const groupLabel = (group: LinkGroup) => GROUPS.find(g => g.group === group)!.label;

/** One form of an entry: what is written (a Jira site's keys make several) and the address it opens, or null when the terminal would make no link of it */
export interface LinkForm { writes: string[]; opens: string | null; /** Why it is no link, where the table knows */ why?: string }
/** The reason otherwise */
export const NOT_TAKEN = 'the terminal does not take this key or address';
/** An entry of the setting as the table shows it */
export interface LinkEntry {
  group: LinkGroup;
  list: LinkList;
  /** Its place in `jira` or `repos` */
  index: number;
  /** How the entry is called in a sentence: a site's host, a repository's `owner/repo` */
  name: string;
  forms: LinkForm[];
  /** A repository's folder; a Jira site holds in every session */
  folder?: string;
}

const NUMBER = '123', HASH = '1a2b3c4';
const trimmed = (url: string) => url.trim().replace(/\/+$/, '');
/** An address without its scheme: `teob.atlassian.net`, `github.com/owner/repo` */
export const bare = (url: string) => trimmed(url).replace(/^https?:\/\//i, '');
/** A project page's last two parts: `owner/repo` */
const repoName = (url: string) => bare(url).split('/').slice(-2).join('/') || url;
const same = (a: string, b: string) => trimmed(a).toLowerCase() === trimmed(b).toLowerCase();
/** One Jira site: its scheme and host in any case, a path below it letter for letter */
const sameAddress = (a: string, b: string) => {
  const told = (url: string) => trimmed(url).replace(/^[a-z][a-z0-9+.-]*:\/\/[^/]*/i, host => host.toLowerCase());
  return told(a) === told(b);
};
/** What the terminal opens for a token that stands alone in a line, or null when it makes no link of it */
function opened(token: string, rules: ReferenceRules): string | null {
  const found = referenceMatcher(rules)?.(token) ?? [];
  return found.length === 1 && found[0].start === 0 && found[0].end === token.length ? found[0].url : null;
}
const sameParts = (a: string[], b: string[]) => a.length === b.length && a.every((part, i) => part === b[i]);

export function siteForms(site: JiraSite): LinkForm[] {
  const keys = site.projects;
  if (!keys.length) return [];
  const opens = keys.map(key => opened(`${key}-${NUMBER}`, { jira: [site], repo: null }));
  // One line for all the keys of a site; a key that is no link gets its own, so it is seen
  const good = keys.filter((_, i) => opens[i]);
  const first = opens.find(Boolean) ?? null;
  const forms: LinkForm[] = [];
  if (first) forms.push({ writes: good.map(k => `${k}-<n>`), opens: first.replace(new RegExp(`[^/]+-${NUMBER}$`), good.length > 1 ? '<key>-<n>' : `${good[0]}-<n>`) });
  for (const key of keys.filter((_, i) => !opens[i])) forms.push({ writes: [`${key}-<n>`], opens: null });
  return forms;
}

function repoForms(repo: FolderRepo, settings: ReferenceSettings): LinkForm[] {
  const rules = rulesFor(repo.folder, settings);
  const forms: LinkForm[] = [];
  const numbers = (prefix: string) => {
    for (const mark of repo.kind === 'gitlab' ? ['#', '!'] : ['#']) {
      const url = opened(prefix + mark + NUMBER, rules);
      const shared = !url && listed(prefix.trim(), rules).length > 1;
      forms.push({ writes: [prefix + mark + '<n>'], opens: url?.slice(0, -NUMBER.length).concat('<n>') ?? null, ...(shared ? { why: 'several projects in this folder have this name' } : {}) });
    }
  };
  if (repo === rules.repo) {
    numbers('');
    forms.push({ writes: ['<hash>'], opens: opened(HASH, rules)?.replace(/1a2b3c4$/, '<hash>') ?? null });
  }
  if (repo.alias || (rules.repos?.length ?? 0) > 1) {
    const names = projectNames(repo);
    for (const name of names) numbers(name + ' ');
    if (!names.some(n => opened(n + ' #' + NUMBER, rules)) && projectPath(repo)) numbers(projectPath(repo));
  }
  return forms;
}

/** The entries of a setting, in its order */
export function entries(settings: ReferenceSettings): LinkEntry[] {
  return [
    ...settings.jira.map((site, index): LinkEntry => ({ group: 'jira', list: 'jira', index, name: bare(site.site) || 'A site with no address', forms: siteForms(site) })),
    ...settings.repos.map((repo, index): LinkEntry => ({ group: repo.kind, list: 'repos', index, name: repoName(repo.url), forms: repoForms(repo, settings), folder: repo.folder })),
  ];
}

/**
 * Something about an entry that another entry causes. `error`: the service
 * refuses the setting for it, so nothing is a link until it is mended;
 * `warn`: saved, and likely not what was meant; `note`: saved and fine, said
 * so the table explains which entry holds where. `other` is the other
 * entry's place in the same list.
 */
export interface LinkMark { list: LinkList; index: number; level: 'error' | 'warn' | 'note'; text: string; other?: number }

export function conflicts(settings: ReferenceSettings): LinkMark[] {
  const marks: LinkMark[] = [];
  const { jira, repos } = settings;
  jira.forEach((site, index) => {
    for (const key of new Set(site.projects.filter((k, i) => site.projects.indexOf(k) !== i))) {
      marks.push({ list: 'jira', index, level: 'error', text: `${key} is named twice here.` });
    }
    jira.forEach((o, other) => {
      if (other === index) return;
      for (const key of new Set(site.projects.filter(k => o.projects.includes(k)))) {
        marks.push({ list: 'jira', index, level: 'error', other, text: `${key} also opens ${bare(o.site)}: a key opens one site.` });
      }
      if (other < index && sameAddress(site.site, o.site)) {
        marks.push({ list: 'jira', index, level: 'note', other, text: `${bare(o.site)} has a row above: one row can hold all its keys.` });
      }
    });
  });
  const parts = repos.map(r => components(r.folder));
  const inFolder = (index: number) => repos.filter((_, i) => sameParts(parts[i], parts[index]));
  repos.forEach((repo, index) => {
    const here = inFolder(index);
    // An alias of its own links the project whatever else shares its name
    const reached = !!repo.alias && projectNames(repo).includes(repo.alias) && here.every(r => r === repo || !projectNames(r).includes(repo.alias!));
    // Once for the folder, at its last row: where a second project is added
    if (here.length > 1 && here[here.length - 1] === repo && !here.some(r => r.isDefault)) {
      marks.push({ list: 'repos', index, level: 'note', text: 'Several projects in this folder and no default: bare numbers and commit hashes are not links here.' });
    }
    // The nearest folder above this one that has a repository
    let above = -1;
    repos.forEach((o, other) => {
      if (other === index) return;
      if (sameParts(parts[index], parts[other])) {
        if (same(repo.url, o.url)) {
          marks.push({ list: 'repos', index, level: 'error', other, text: 'This repository is already listed in this folder.' });
        } else if (repo.isDefault && o.isDefault) {
          marks.push({ list: 'repos', index, level: 'error', other, text: `${repoName(o.url)} is also the default. Choose one default per folder.` });
        } else if (!reached) {
          for (const name of projectNames(repo).filter(n => projectNames(o).includes(n))) {
            marks.push({ list: 'repos', index, level: 'warn', other, text: `${name} also names ${repoName(o.url)}. Use a unique alias to link this project.` });
          }
        }
        return;
      }
      if (parts[other].length < parts[index].length && parts[other].every((part, i) => part === parts[index][i]) && (above < 0 || parts[other].length > parts[above].length)) above = other;
      if (other < index && sameParts(parts[index].map(p => p.toLowerCase()), parts[other].map(p => p.toLowerCase()))) {
        for (const [at, from] of [[index, other], [other, index]]) {
          marks.push({ list: 'repos', index: at, level: 'warn', other: from, text: `Differs from ${repos[from].folder} only in capital letters: a session's folder must match letter for letter.` });
        }
      }
      if (other < index && same(repo.url, o.url) && repo.kind !== o.kind) {
        for (const [at, from] of [[index, other], [other, index]]) {
          marks.push({ list: 'repos', index: at, level: 'warn', other: from, text: `The same address is ${groupLabel(repos[from].kind)} in ${repos[from].folder}.` });
        }
      }
    });
    if (above < 0) return;
    const outer = repos[above];
    if (parts.some((p, i) => (i !== above && sameParts(p, parts[above])) || (i !== index && sameParts(p, parts[index])))) {
      marks.push({ list: 'repos', index, level: 'note', text: `Projects in this folder replace those from ${outer.folder}.` });
    } else if (same(repo.url, outer.url) && repo.kind === outer.kind) {
      marks.push({ list: 'repos', index, level: 'note', other: above, text: `Already covered by ${outer.folder}, which has the same repository.` });
    } else {
      marks.push({ list: 'repos', index, level: 'note', other: above, text: `Holds here and below, in place of ${repoName(outer.url)} of ${outer.folder}.` });
      marks.push({ list: 'repos', index: above, level: 'note', other: index, text: `Not in ${repo.folder}, which has ${repoName(repo.url)}.` });
    }
  });
  return marks;
}

/** The keys typed with spaces or commas between them, in capitals, without repeats. */
export const parseKeys = (text: string): string[] => [...new Set(text.toUpperCase().split(/[\s,]+/).filter(Boolean))];

/** What the dialog holds: a Jira site with its keys as typed, or a folder's repository */
export type LinkDraft = { kind: 'jira'; site: string; keys: string } | FolderRepo;
/**
 * An entry by what it holds, with the place it had. Not by its place alone:
 * the setting may have changed since the table was drawn. Not by its site or
 * folder alone: a folder has a row for each project, and a file made by hand
 * may name a site twice.
 */
export type LinkRef = { list: 'jira'; index: number; entry: JiraSite } | { list: 'repos'; index: number; entry: FolderRepo };

const sameSite = (a: JiraSite, b: JiraSite) => a.site === b.site && sameParts(a.projects, b.projects);
const sameRepo = (a: FolderRepo, b: FolderRepo) => a.folder === b.folder && a.kind === b.kind && a.url === b.url && a.alias === b.alias && !!a.isDefault === !!b.isDefault;

export function refOf(settings: ReferenceSettings, list: LinkList, index: number): LinkRef | null {
  if (list === 'jira') { const entry = settings.jira[index]; return entry ? { list, index, entry } : null; }
  const entry = settings.repos[index];
  return entry ? { list, index, entry } : null;
}
/** Where the entry is now: at its place when it still stands there, else the first that holds the same; -1 when none does */
export function placeOf(settings: ReferenceSettings, ref: LinkRef): number {
  if (ref.list === 'jira') {
    const is = (j?: JiraSite) => !!j && sameSite(j, ref.entry);
    return is(settings.jira[ref.index]) ? ref.index : settings.jira.findIndex(j => is(j));
  }
  const is = (r?: FolderRepo) => !!r && sameRepo(r, ref.entry);
  return is(settings.repos[ref.index]) ? ref.index : settings.repos.findIndex(r => is(r));
}

/**
 * The setting with the draft added, or put in place of the entry `editing`
 * names. A Jira site that is already there gets the keys: a site never has
 * two rows by this dialog. `index` is where the draft ended up.
 */
export function applied(settings: ReferenceSettings, draft: LinkDraft, editing?: LinkRef | null): { settings: ReferenceSettings; list: LinkList; index: number; merged: boolean } {
  const at = editing ? placeOf(settings, editing) : -1;
  if (draft.kind === 'jira') {
    const entry: JiraSite = { site: draft.site.trim(), projects: parseKeys(draft.keys) };
    const jira = settings.jira.filter((_, i) => !(editing?.list === 'jira' && i === at));
    const twin = jira.findIndex(j => sameAddress(j.site, entry.site));
    if (twin >= 0) {
      jira[twin] = { site: jira[twin].site, projects: [...new Set([...jira[twin].projects, ...entry.projects])] };
      return { settings: { ...settings, jira }, list: 'jira', index: twin, merged: true };
    }
    const index = editing?.list === 'jira' && at >= 0 ? at : jira.length;
    jira.splice(index, 0, entry);
    return { settings: { ...settings, jira }, list: 'jira', index, merged: false };
  }
  const entry: FolderRepo = { folder: draft.folder.trim(), kind: draft.kind, url: draft.url.trim(),
    ...(draft.alias?.trim() ? { alias: draft.alias.trim() } : {}), ...(draft.isDefault ? { isDefault: true } : {}) };
  const repos = [...settings.repos];
  const index = editing?.list === 'repos' && at >= 0 ? at : repos.length;
  repos.splice(index, editing?.list === 'repos' && at >= 0 ? 1 : 0, entry);
  return { settings: { ...settings, repos }, list: 'repos', index, merged: false };
}

/** The setting without the entry `ref` names, and what was taken, with the place it stood at; null when it is no longer there */
export function removed(settings: ReferenceSettings, ref: LinkRef): { settings: ReferenceSettings; taken: LinkRef } | null {
  const index = placeOf(settings, ref);
  if (index < 0) return null;
  return ref.list === 'jira'
    ? { settings: { ...settings, jira: settings.jira.filter((_, i) => i !== index) }, taken: { list: 'jira', index, entry: settings.jira[index] } }
    : { settings: { ...settings, repos: settings.repos.filter((_, i) => i !== index) }, taken: { list: 'repos', index, entry: settings.repos[index] } };
}

/** The setting with what `removed` took put back at its place, or at the end when the list got shorter since */
export function restored(settings: ReferenceSettings, taken: LinkRef): ReferenceSettings {
  if (taken.list === 'jira') {
    const jira = [...settings.jira];
    jira.splice(Math.min(taken.index, jira.length), 0, taken.entry);
    return { ...settings, jira };
  }
  const repos = [...settings.repos];
  repos.splice(Math.min(taken.index, repos.length), 0, taken.entry);
  return { ...settings, repos };
}
