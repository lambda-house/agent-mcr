import { useIncidentState } from '../utils/incidents';
import { useEffect, useState } from 'react';
import { Button, SettingRow } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import { harnessApi, shortPath, type Hosted } from '../utils/harness';
import { referenceLinksApi, type ReferenceRead, type RemoteSuggestion } from '../utils/referenceLinks';
import { referenceFor, type FolderRepo, type JiraSite, type ReferenceSettings, type RepoKind } from '../utils/terminalLinks';

export const LINKS_DESCRIPTION = 'Agents name a ticket as MCR-417, a pull request as #88 and a commit by its hash. Name your Jira site and each folder\'s repository here, and those are links in a session\'s terminal: a click opens the address in your browser. In the cockpit and the list of what needs you a link asks first. On a Jira site named here only the page of one issue, such as /browse/MCR-417, asks without the stronger warning: a board, a filter, a project and any other page there keep it. Agent MCR sends nothing to these sites and keeps no key for them. Agents see the forms with whoami.';

const KINDS: { kind: RepoKind; label: string }[] = [{ kind: 'github', label: 'GitHub' }, { kind: 'gitlab', label: 'GitLab' }];

/** The keys typed with spaces or commas between them, in capitals, without repeats. */
export const parseKeys = (text: string): string[] => [...new Set(text.toUpperCase().split(/[\s,]+/).filter(Boolean))];

/** Drafts keep the keys as typed, and a folder's remotes when a session offered them */
export interface SiteDraft { key: number; site: string; keys: string }
export interface RepoDraft { key: number; repo: FolderRepo; offered?: RemoteSuggestion['remotes'] }
export const fromDrafts = (sites: SiteDraft[], repos: RepoDraft[]): ReferenceSettings => ({
  jira: sites.map(s => ({ site: s.site.trim(), projects: parseKeys(s.keys) })),
  repos: repos.map(({ repo }) => ({ folder: repo.folder.trim(), kind: repo.kind, url: repo.url.trim() })),
});
const nextKey = (drafts: { key: number }[]) => Math.max(-1, ...drafts.map(d => d.key)) + 1;

/** What a site's first key opens, as the terminal will: said under the row, so a wrong address is seen before a click */
const siteExample = (s: JiraSite) => {
  const key = s.projects[0];
  const opens = key && s.site ? referenceFor(`${key}-123`, { jira: [s], repo: null }) : null;
  return opens ? `${key}-123 opens ${opens}` : '';
};
const repoExample = (r: FolderRepo) => {
  if (!r.url) return '';
  const rules = { jira: [], repo: r };
  const request = r.kind === 'gitlab' ? '!123' : '#123';
  const opens = referenceFor(request, rules), commit = referenceFor('1a2b3c4', rules);
  return opens && commit ? `${request} opens ${opens}, and a commit hash ${commit.replace(/1a2b3c4$/, '…')}` : '';
};

/** Settings → Links (MCR-455): the Jira sites and each folder's repository. One Save. */
export default function ReferenceLinksSettings() {
  const [saved, setSaved] = useState<ReferenceSettings | null>(null);
  const [sites, setSites] = useState<SiteDraft[]>([]);
  const [repos, setRepos] = useState<RepoDraft[]>([]);
  const [loaded, setLoaded] = useState(false);
  // A setting the page could not read is never written over
  const [unread, setUnread] = useState(false);
  // reference-links.json is there but not valid: shown until a save replaces it
  const [broken, setBroken] = useIncidentState('settings.links.invalid', '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useIncidentState('settings.links.failed', '');
  const [note, setNote] = useState('');
  // The running sessions whose folder may be added: asked once, when the page opens
  const [sessions, setSessions] = useState<Hosted[]>([]);

  const show = (r: ReferenceRead) => {
    setBroken(r.error ?? '');
    setSaved(r.settings);
    setSites(r.settings.jira.map((j, key) => ({ key, site: j.site, keys: j.projects.join(' ') })));
    setRepos(r.settings.repos.map((repo, key) => ({ key, repo })));
  };
  useEffect(() => {
    let active = true;
    referenceLinksApi.read().then(r => { if (active) { show(r); setLoaded(true); } })
      .catch(e => { if (active) { setError(String(e)); setUnread(true); setLoaded(true); } });
    harnessApi.list().then(list => { if (active) setSessions(list.filter(h => !h.exit && h.cwd)); }).catch(() => {});
    return () => { active = false; };
  }, []);

  const next = fromDrafts(sites, repos);
  // A file that is not valid is replaced by any save, even of nothing
  const changed = !!saved && (!!broken || JSON.stringify(next) !== JSON.stringify(saved));
  // What the service would refuse anyway, said before the click
  const missing = next.jira.map(j => !j.site ? 'Give every Jira site its address.' : j.projects.length === 0 ? `Add at least one project key to ${j.site}.` : '').find(Boolean)
    ?? next.repos.map(r => !r.folder ? 'Give every repository its folder.' : !r.url ? `Give ${r.folder} its repository's address.` : '').find(Boolean) ?? '';
  // An edit makes the last refusal or note stale
  const touched = () => { if (!unread) setError(''); setNote(''); };
  const editSite = (i: number, patch: Partial<SiteDraft>) => { setSites(ds => ds.map((d, j) => j === i ? { ...d, ...patch } : d)); touched(); };
  const editRepo = (i: number, patch: Partial<FolderRepo>) => { setRepos(ds => ds.map((d, j) => j === i ? { ...d, repo: { ...d.repo, ...patch } } : d)); touched(); };
  const addSite = () => { setSites(ds => [...ds, { key: nextKey(ds), site: '', keys: '' }]); touched(); };
  const addRepo = (repo: FolderRepo, offered?: RemoteSuggestion['remotes']) => { setRepos(ds => [...ds, { key: nextKey(ds), repo, offered }]); touched(); };
  // The folder of a running session, with the project page of its first remote; the others are offered beside it
  const addFrom = async (id: string) => {
    setBusy(true); touched();
    try {
      const found = await referenceLinksApi.suggest(id);
      const first = found.remotes[0];
      addRepo({ folder: found.folder, kind: first?.kind ?? 'github', url: first?.url ?? '' }, found.remotes);
      if (!first) setNote('That folder has no git remote that names a project page: type the repository\'s address.');
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  const save = async () => {
    setBusy(true); setError(''); setNote('');
    try {
      show(await referenceLinksApi.save(next));
      setNote('Saved. Terminals link them from now on.');
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  if (!loaded) return null;
  const status = error
    ? <span role="alert" className="hs-local-error">{unread ? `The saved links could not be read, so nothing can be saved over them: ${error}` : error}</span>
    : broken ? <span role="alert" className="hs-local-error">{`The saved links are not valid, so nothing is linked until they are fixed: ${broken} Set them here and save to replace the file.`}{missing && changed ? ` ${missing}` : ''}</span>
    // A note is about the last thing done and goes with the next edit: it is said before what is still missing
    : note ? <span role="status">{note}</span>
    : missing && changed ? <span role="status">{missing}</span>
    : changed ? 'Not saved yet.' : next.jira.length || next.repos.length ? 'Saved.' : 'Nothing is set: no ticket, request or commit is a link.';
  // One row per folder: sessions of the same folder would add the same thing
  const folders = sessions.filter((h, i) => sessions.findIndex(o => o.cwd === h.cwd) === i && !repos.some(r => r.repo.folder.trim() === h.cwd));
  return <SettingsSection title="Links" description={LINKS_DESCRIPTION}>
    {sites.map((s, i) => <div className="settings-card" key={s.key} aria-label={`Jira site ${s.site}`}>
      <SettingRow label="Jira site" description="The address before /browse/, with no user name, password or query: https://example.atlassian.net." control={
        <input type="url" className="hs-local-field hs-local-url" aria-label="Jira site address" value={s.site} maxLength={512} placeholder="https://example.atlassian.net" spellCheck={false} disabled={busy} onChange={ev => editSite(i, { site: ev.target.value })}/>
      }/>
      <SettingRow label="Project keys" description={<>The part before the number, as in MCR-417, with spaces between them. Only these keys are links, so UTF-8 never is.{siteExample(next.jira[i]) ? <><br/>{siteExample(next.jira[i])}</> : null}</>} control={
        <span className="hs-local-actions">
          <input type="text" className="hs-local-field hs-local-url" aria-label="Jira project keys" value={s.keys} placeholder="MCR MEM" spellCheck={false} disabled={busy} onChange={ev => editSite(i, { keys: ev.target.value })}/>
          <Button size="sm" disabled={busy || unread} onClick={() => { setSites(sites.filter((_, j) => j !== i)); touched(); }}>Remove</Button>
        </span>
      }/>
    </div>)}
    <div className="settings-card">
      <SettingRow label="Add a Jira site" description="Up to 16. A project key opens one site." control={
        <Button size="sm" disabled={busy || unread || sites.length >= 16} onClick={addSite}>Add</Button>
      }/>
    </div>
    {repos.map(({ key, repo: r, offered }, i) => <div className="settings-card" key={key} aria-label={`Repository of ${r.folder}`}>
      <SettingRow label="Folder" description="Sessions in this folder and below it (its worktrees too) link to the repository. The longest folder wins." control={
        <input type="text" className="hs-local-field hs-local-url" aria-label="Repository folder" value={r.folder} maxLength={1024} placeholder="/Users/you/work/project" spellCheck={false} disabled={busy} onChange={ev => editRepo(i, { folder: ev.target.value })}/>
      }/>
      <SettingRow label="Kind" description="GitHub: #88 is a pull request or an issue. GitLab: !42 is a merge request, #88 an issue." control={
        <select aria-label="Repository kind" value={r.kind} disabled={busy} onChange={ev => editRepo(i, { kind: ev.target.value as RepoKind })}>
          {KINDS.map(k => <option key={k.kind} value={k.kind}>{k.label}</option>)}
        </select>
      }/>
      <SettingRow label="Repository" description={<>The project's page, without .git: https://github.com/owner/repo.{repoExample(next.repos[i]) ? <><br/>{repoExample(next.repos[i])}</> : null}</>} control={
        <span className="hs-local-actions">
          <input type="url" className="hs-local-field hs-local-url" aria-label="Repository address" value={r.url} maxLength={512} placeholder="https://github.com/owner/repo" spellCheck={false} disabled={busy} onChange={ev => editRepo(i, { url: ev.target.value })}/>
          <Button size="sm" disabled={busy || unread} onClick={() => { setRepos(repos.filter((_, j) => j !== i)); touched(); }}>Remove</Button>
        </span>
      }/>
      {offered && offered.length > 1 && <SettingRow label="Its git remotes" description="This folder has more than one remote. Pick the one whose pull requests and commits your agents mean." control={
        <select aria-label="Repository remote" value={offered.some(o => o.url === r.url.trim()) ? r.url.trim() : ''} disabled={busy} onChange={ev => { const o = offered.find(o => o.url === ev.target.value); if (o) editRepo(i, { url: o.url, kind: o.kind }); }}>
          <option value="">Another address</option>
          {offered.map(o => <option key={o.url} value={o.url}>{o.name}: {o.url}</option>)}
        </select>
      }/>}
    </div>)}
    <div className="settings-card">
      <SettingRow label="Add a folder's repository" description="Up to 64. From a running session: its folder, and the project page its git remotes name (read from the folder, nothing is asked of the site)." control={
        <span className="hs-local-actions">
          {folders.length > 0 && <select aria-label="Add from a running session" value="" disabled={busy || unread || repos.length >= 64} onChange={ev => { if (ev.target.value) void addFrom(ev.target.value); }}>
            <option value="">From a session…</option>
            {folders.map(h => <option key={h.id} value={h.id}>{shortPath(h.cwd)}</option>)}
          </select>}
          <Button size="sm" disabled={busy || unread || repos.length >= 64} onClick={() => addRepo({ folder: '', kind: 'github', url: '' })}>Add</Button>
        </span>
      }/>
    </div>
    <div className="settings-card">
      <SettingRow label="Changes" description={status} control={
        <Button variant="primary" size="sm" disabled={busy || unread || !changed || !!missing} onClick={() => void save()}>Save</Button>
      }/>
    </div>
  </SettingsSection>;
}
