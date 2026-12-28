/**
 * Web addresses in a hosted terminal's output: an http(s) address is a link
 * that opens in the browser. The text is an agent's, so the address opened is
 * the one the parser reads, and a link that may not go where it looks is
 * asked about first (`WebTarget.why`).
 */

/** An http(s) address in a line of terminal text: `start` and `end` are indexes into the text (`end` is past the last character). */
export interface WebLink { start: number; end: number; url: string }

// An address ends at a blank, a quote, an angle bracket or the frame an agent draws (box drawing, blocks)
const ADDRESS = /(?<![A-Za-z0-9])https?:\/\/[^\s\u0000-\u001f\u007f<>"'`─-▟]+/gi;
// What ends a sentence or closes Markdown emphasis around an address, not the address
const TRAILING = '.,;:!?*_~…';
const CLOSERS: Record<string, string> = { ')': '(', ']': '[', '}': '{' };

const count = (text: string, char: string) => text.split(char).length - 1;

/**
 * The address without the punctuation after it: a closing bracket stays only
 * when the address opened it. The brackets are counted once, not again for each
 * character taken off: a long run of `)` blocked the window (MCR-506).
 */
function trimmed(text: string): string {
  // For each closing bracket: how many more of it the text has than of its opener
  const extra: Record<string, number> = {};
  let end = text.length;
  for (; end > 0; end--) {
    const last = text[end - 1];
    if (TRAILING.includes(last)) continue;
    const opener = CLOSERS[last];
    if (!opener) break;
    extra[last] ??= count(text.slice(0, end), last) - count(text.slice(0, end), opener);
    if (extra[last]-- <= 0) break;
  }
  return text.slice(0, end);
}

/** The http(s) addresses in a line of terminal text. Other schemes stay plain text. */
export function webLinks(text: string): WebLink[] {
  const found: WebLink[] = [];
  for (const m of text.matchAll(ADDRESS)) {
    const url = trimmed(m[0]);
    if (webTarget(url)) found.push({ start: m.index, end: m.index + url.length, url });
  }
  return found;
}

/** What a click on a web link opens: the address as the parser reads it, its host, and why to ask first (null: open it). */
export interface WebTarget { href: string; host: string; why: string | null }

/**
 * The target of a web link, or null when it is no http(s) address. `shown` is
 * the text the terminal shows for a link whose address is not on screen (an
 * OSC 8 hyperlink). A link is asked about when its text is not its address,
 * when it names a user before the host (`https://known.example@other.example`
 * goes to the second), and when its host is written outside ASCII, where one
 * letter can pass for another: the host is then shown as the browser reads it.
 */
export function webTarget(url: string, shown?: string): WebTarget | null {
  let parsed: URL;
  try { parsed = new URL(url); } catch { return null; }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:' || !parsed.hostname) return null;
  let why: string | null = null;
  if (shown !== undefined && shown.trim() !== url) why = 'The terminal shows other text for this link than its address.';
  else if (parsed.username || parsed.password) why = 'This address names a user before the host. It goes to the host below, not to the name before the @.';
  else if (parsed.hostname.split('.').some(label => label.startsWith('xn--'))) why = 'The host of this address is written in letters outside ASCII, where one letter can pass for another. Below is the host as your browser reads it.';
  return { href: parsed.href, host: parsed.host, why };
}

/*
 * Reference links (MCR-455): the short forms agents write for a ticket, a
 * pull or merge request, an issue and a commit (`MCR-417`, `#88`, `!42`,
 * `be6884b`) are links to the addresses the person's setting names
 * (Settings → Links, `reference_links.rs`). The address is built here from
 * the setting and from digits, a configured key, hex and path parts only: its
 * host is always the setting's, never the text's. `resolve` is the same
 * function as `Rules::resolve` in Rust, and both run the table in
 * `src-tauri/src/reference_cases.json`.
 */

export type RepoKind = 'github' | 'gitlab';
/** A Jira site and the projects whose keys are links to it */
export interface JiraSite { site: string; projects: string[] }
/** A project with an optional short name and preference for bare references */
export interface ProjectRepo { kind: RepoKind; url: string; alias?: string; isDefault?: boolean }
export interface FolderRepo extends ProjectRepo { folder: string }
/** reference-links.json, as the service checked it */
export interface ReferenceSettings { jira: JiraSite[]; repos: FolderRepo[] }
/** The nearest folder's projects. repo is the sole project or explicit default. */
export interface ReferenceRules { jira: JiraSite[]; repo: ProjectRepo | null; repos?: ProjectRepo[] }
/** A reference in a line of terminal text, and the address it opens */
export interface ReferenceLink { start: number; end: number; url: string }
export type ReferenceMatcher = (text: string) => ReferenceLink[];

const KEY = /^[A-Z][A-Z0-9_]{1,11}$/;
const NUMBER = '[1-9][0-9]{0,6}';
// A path part has at most 100 characters and a path at most 20 parts, as
// `MAX_SEGMENT` and `MAX_PARTS` in Rust: an unbounded part made the pattern
// try every split of a long line, which took seconds on one hover
const SEGMENT = '[A-Za-z0-9_][A-Za-z0-9_.-]{0,99}';
const MAX_PARTS = 20;
const WHOLE_NUMBER = new RegExp(`^${NUMBER}$`);
const WHOLE_SEGMENT = new RegExp(`^${SEGMENT}$`);
/** A path that can be written into the pattern: the dialog also tries an address as it is typed */
const LISTED_PATH = /^[A-Za-z0-9_.-]+(?:\/[A-Za-z0-9_.-]+)+$/;
const COMMIT = /^(?:[0-9a-f]{40}|[0-9a-f]{7,10})$/;
// A reference stands alone. Before it: no letter, digit or sign that makes it
// part of a word, a path, an address, a pointer (`mcr:`) or an assignment,
// and no `.` after a word (`file.MCR-1`). After it: none of a word, `-` or
// `/`, and no `.` or `:` that goes on (`be6884b.rs`, `MCR-1:x`); a `.` or
// `:` that ends the sentence is fine
const BEFORE = '(?<![\\p{L}\\p{N}_/\\\\:#!&@=%$~+-])(?<![\\p{L}\\p{N}]\\.)';
const AFTER = '(?![\\p{L}\\p{N}_/-]|[.:][\\p{L}\\p{N}_])';

// What may stand between a listed project and its number: white space as
// Rust's `char::is_whitespace` has it, so a line break in a message or a
// no-break space can't leave a number that opens the default project
const BLANKS = '\\p{White_Space}{0,16}';
const BLANKS_AT_END = /\p{White_Space}{1,16}$/u;

const trimmedSlash = (url: string) => url.replace(/\/+$/, '');

const projects = (rules: ReferenceRules) => rules.repos ?? (rules.repo ? [rules.repo] : []);
const origin = (url: string) => url.split('/').slice(0, 3).join('/');
export const projectPath = (repo: ProjectRepo) => trimmedSlash(repo.url).split('/').slice(3).join('/');
export const projectNames = (repo: ProjectRepo) =>
  [...new Set([projectPath(repo).split('/').pop(), repo.alias].filter((n): n is string => !!n && WHOLE_SEGMENT.test(n)))];

// The folder's projects with this name, alias or path. Of two none is meant:
// a collision never falls back to the default.
export const listed = (name: string, rules: ReferenceRules) =>
  projects(rules).filter(r => name.includes('/') ? projectPath(r) === name : projectNames(r).includes(name));

// The project of a name written against its number. An unlisted full path can
// only inherit a host when the whole folder agrees on it.
function named(name: string, rules: ReferenceRules): ProjectRepo | null {
  const repos = projects(rules), exact = listed(name, rules);
  if (!name.includes('/')) return exact.length === 1 ? exact[0] : null;
  const parts = name.split('/');
  if (parts.length > MAX_PARTS || parts[0].includes('.') || !parts.every(p => WHOLE_SEGMENT.test(p))) return null;
  const repo = exact[0] ?? repos[0];
  if (!repo || exact.length > 1 || (repo.kind === 'github' && parts.length !== 2)) return null;
  if (exact.length) return repo;
  const host = origin(repo.url);
  return repos.every(r => r.kind === repo.kind && origin(r.url) === host) ? { kind: repo.kind, url: host + '/' + name } : null;
}

/** The address a whole token opens under `rules`, or null (as `Rules::resolve` in reference_links.rs). */
export function referenceFor(token: string, rules: ReferenceRules): string | null {
  const at = token.search(/[#!]/);
  if (at >= 0) {
    const path = token.slice(0, at), mark = token[at], n = token.slice(at + 1);
    if (!WHOLE_NUMBER.test(n)) return null;
    const name = path.replace(BLANKS_AT_END, '');
    // Only a project the setting lists may stand apart from its number: `feature/login !42` names none
    const apart = name !== path ? listed(name, rules) : [];
    const repo = !path ? rules.repo : name === path ? named(name, rules) : apart.length === 1 ? apart[0] : null;
    if (!repo) return null;
    const base = trimmedSlash(repo.url);
    if (mark === '#') return repo.kind === 'github' ? `${base}/issues/${n}` : `${base}/-/issues/${n}`;
    return repo.kind === 'gitlab' ? `${base}/-/merge_requests/${n}` : null;
  }
  const dash = token.indexOf('-');
  if (dash >= 0) {
    const key = token.slice(0, dash), n = token.slice(dash + 1);
    const site = rules.jira.find(j => j.projects.includes(key));
    return site && WHOLE_NUMBER.test(n) ? `${trimmedSlash(site.site)}/browse/${key}-${n}` : null;
  }
  if (!rules.repo || !COMMIT.test(token) || !/[0-9]/.test(token) || !/[a-f]/.test(token)) return null;
  return `${trimmedSlash(rules.repo.url)}/${rules.repo.kind === 'github' ? 'commit/' : '-/commit/'}${token}`;
}

/**
 * Finds the references in a line of terminal text under `rules`; null when
 * the rules name nothing, so a terminal with no setting looks for nothing.
 * The pattern only says where a reference may stand; `referenceFor` says
 * whether it is one and what it opens.
 */
export function referenceMatcher(rules: ReferenceRules): ReferenceMatcher | null {
  const keys = rules.jira.flatMap(j => j.projects).filter(k => KEY.test(k));
  // Match known names and paths (even ambiguous ones) with their number so
  // a rejected qualifier cannot expose a bare number to the default.
  const repos = projects(rules);
  const paths = repos.map(projectPath).filter(p => LISTED_PATH.test(p));
  const names = [...new Set([...repos.flatMap(projectNames), ...paths])].map(n => n.replace(/\./g, '\\.'));
  const forms = [
    ...(names.length ? [`(?:${names.join('|')})${BLANKS}[#!]${NUMBER}`] : []),
    ...(keys.length ? [`(?:${keys.join('|')})-${NUMBER}`] : []),
    // A path starts after no `.` either: inside a run of path characters
    // (`_._./a_.a/…`) only its first may then start one, so each character
    // is read by at most one try of up to 20 parts (review of 302b2de)
    ...(repos.length ? [`(?:(?<!\\.)${SEGMENT}(?:/${SEGMENT}){1,${MAX_PARTS - 1}})?[#!]${NUMBER}`] : []),
    ...(rules.repo ? ['[0-9a-f]{40}|[0-9a-f]{7,10}'] : []),
  ];
  if (!forms.length) return null;
  const pattern = new RegExp(`${BEFORE}(?:${forms.join('|')})${AFTER}`, 'gu');
  return text => {
    const found: ReferenceLink[] = [];
    for (const m of text.matchAll(pattern)) {
      const url = referenceFor(m[0], rules);
      if (url) found.push({ start: m.index, end: m.index + m[0].length, url });
    }
    return found;
  };
}

/**
 * A path's parts as Rust's `Path::components` counts them, so the page picks
 * the folder `Settings::rules` picks: no empty or inner `.` part, a root, and
 * on a Windows path (`C:` or `\\`) `\` as a separator and the drive's letter
 * in upper case
 */
export function components(path: string): string[] {
  let rest = /^(?:[A-Za-z]:|\\\\)/.test(path) ? path.replace(/\\/g, '/') : path;
  const parts: string[] = [];
  const drive = /^([A-Za-z]):/.exec(rest);
  if (drive) { parts.push(`${drive[1].toUpperCase()}:`); rest = rest.slice(2); }
  if (rest.startsWith('/')) parts.push('/');
  for (const part of rest.split('/')) if (part && part !== '.') parts.push(part);
  return parts;
}

/** The rules of a session's folder: every Jira site, and the repositories of the longest folder that is the session's or above it. */
export function rulesFor(cwd: string, settings: ReferenceSettings): ReferenceRules {
  const at = components(cwd);
  let repos: FolderRepo[] = [], depth = 0;
  for (const r of settings.repos) {
    const f = components(r.folder);
    if (!f.length || f.length < depth || !f.every((part, i) => part === at[i])) continue;
    if (f.length > depth) { repos = []; depth = f.length; }
    repos.push(r);
  }
  const defaults = repos.length === 1 ? repos : repos.filter(r => r.isDefault);
  const repo = defaults.length === 1 ? defaults[0] : null;
  return { jira: settings.jira, repo, repos };
}

/** Host endings `web_link` in cockpit.rs takes for this machine or a local network */
const LOCAL_ENDS = ['.local', '.localhost', '.internal', '.lan', '.home', '.test'];

/**
 * Whether the cockpit would open this address: the shape `web_link` in
 * cockpit.rs takes (https, a public host name, no user part, port or
 * fragment, at most 500 characters). The panel draws a button only for such
 * an address, so a click that can only be refused is not offered (review
 * 19520, MCR-457). It decides nothing: the service checks again at the click.
 */
export function cockpitOpens(address: string): boolean {
  if ([...address].length > 500 || /[\s\p{Cc}]/u.test(address)) return false;
  let url: URL;
  try { url = new URL(address); } catch { return false; }
  if (url.protocol !== 'https:' || url.username || url.password || url.port || url.hash || address.includes('#')) return false;
  const host = url.hostname.replace(/\.+$/, '').toLowerCase();
  if (!host || host.startsWith('[') || host === 'localhost' || !host.includes('.') || LOCAL_ENDS.some(end => host.endsWith(end))) return false;
  return !host.split('.').every(label => /^[0-9]*$/.test(label)) && !/^(?:0x[0-9a-f]*|[0-9]+)$/i.test(host.split('.').pop() ?? '');
}
