import { useIncidentState } from '../utils/incidents';
import { useEffect, useState } from 'react';
import { Button } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import { harnessApi, type AutoRoot, type AutoRoots } from '../utils/harness';
import { FEATURE } from '../utils/features';
import { FeatureGate } from './FeaturesSettings';

export const AUTO_MODE_DESCRIPTION = 'Folders where agents work without asking you about each step. Below such a root, Claude Code starts in auto mode and Codex\'s own reviewer answers for eligible sessions. Only you add or remove one, here or in auto-mode.json; no agent can.';

/** What a launch does with an entry, in words */
export function rootState(r: AutoRoot): string {
  switch (r.state) {
    case 'used': return 'In use';
    case 'missing': return 'Not there now. It counts again as soon as the folder is back.';
    case 'notAFolder': return 'Not used: this is not a folder.';
    case 'ignored': return `Not used: ${r.why ?? 'it would cover too much'}.`;
    case 'unresolved': return 'Not known: this folder can\'t be read now.';
  }
}

/**
 * Settings → Auto mode (MCR-703): every root of auto-mode.json, with the ones
 * a launch does not use, and their removal by exact entry. Adding one is the
 * app's alone: this page asks for it and names no folder, and the picker and
 * the question are native (`auto_roots.rs`).
 */
export default function AutoModeSettings() {
  const [read, setRead] = useState<AutoRoots | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState('');
  const [error, setError] = useIncidentState('settings.roots.failed', '');
  const load = () => harnessApi.autoRoots.list().then(setRead);
  useEffect(() => { load().catch(e => setError(String(e))); }, []); // eslint-disable-line react-hooks/exhaustive-deps

  /** One step at a time; the list is read again after it, also after one that failed */
  const step = async (run: () => Promise<string>) => {
    if (busy) return;
    setBusy(true); setError(''); setNote('');
    try { setNote(await run()); } catch (e) { setError(String(e)); }
    try { await load(); } catch (e) { setError(String(e)); }
    setBusy(false);
  };
  const unnoted = (why?: string | null) => why ? ` This change may be shown as made outside Agent MCR: ${why}.` : '';
  const add = () => step(async () => {
    const r = await harnessApi.autoRoots.add();
    if (r.covered) return `${r.covered} is below the root ${r.by} already. Nothing was written.`;
    return r.added ? `Added ${r.added}. Sessions you start or restart there from now on use it.${unnoted(r.notNoted)}` : '';
  });
  const remove = (r: AutoRoot) => step(async () => {
    const { notNoted } = await harnessApi.autoRoots.remove(r.entry);
    return `Removed ${r.shown}.${unnoted(notNoted)}`;
  });
  const accept = () => step(async () => { await harnessApi.autoRoots.accept(); return ''; });

  const outside = read?.outside;
  return <SettingsSection title="Auto mode" description={AUTO_MODE_DESCRIPTION}>
    {outside?.changed && <div className="roles-outside" role="alert">
      <span>{outside.first
        ? 'auto-mode.json was not written from this screen. If you wrote it yourself, say so here, and a later change made outside is shown.'
        : 'auto-mode.json changed outside this screen: another program, or an agent, may have written it. It is used as it is. Read the list, and remove what is not yours.'}</span>
      <Button size="sm" disabled={busy} onClick={() => void accept()}>I read it; it is mine</Button>
    </div>}
    {outside?.unknown && <p className="roles-hint">Whether auto-mode.json changed outside this screen is not known: {outside.unknown}.</p>}
    {error && <p role="alert" className="roles-error">{error}</p>}
    {note && <p role="status" className="roles-hint">{note}</p>}
    {read?.error && <p role="alert" className="roles-error">{read.error} Nothing here changes the file until you repair it: {read.file}</p>}
    {read && !read.error && (read.roots.length
      ? <ul className="auto-roots" aria-label="Auto-mode roots">{read.roots.map((r, i) => <li key={`${i}:${r.entry}`} data-state={r.state}>
          <span><code>{r.shown}</code><small>{rootState(r)}</small></span>
          <Button size="sm" disabled={busy} aria-label={`Remove ${r.shown}`} onClick={() => void remove(r)}>Remove</Button>
        </li>)}</ul>
      : <p className="roles-hint">No roots: every session asks you as its own mode says.</p>)}
    {read && !read.error && <p className="roles-hint">
      On macOS, Codex commands using the socket profile under any root can send data to these hosts without a network prompt: <strong>{read.codexAllowedDomains?.join(', ') || 'none configured'}</strong>.
      {' '}Edit <code>codexAllowedDomains</code> in <code>{read.file}</code> to change the list for new and restarted sessions. Use exact hostnames such as <code>api.github.com</code>.
    </p>}
    {read && <FeatureGate id={FEATURE.autoModeRoots}>
      {read.canAdd
        ? <p className="auto-roots-add"><Button size="sm" disabled={busy || !!read.error} onClick={() => void add()}>Add a folder…</Button> <small>You choose the folder and confirm it in your Mac's own dialogs, which say what a root gives.</small></p>
        : <p className="roles-hint">Adding a root here is on macOS only for now. On this system, edit {read.file} yourself.</p>}
    </FeatureGate>}
    <div className="roles-hint auto-roots-after">
      <p>After you remove a root:</p>
      <ul>
        <li>Sessions that run keep their mode until they end or restart.</li>
        <li>Another root may still cover the folder.</li>
        <li>Claude Code still trusts the folders it was started in. To end that, set <code>hasTrustDialogAccepted</code> to <code>false</code> for the folder under <code>projects</code> in <code>~/.claude.json</code>, or in <code>.claude.json</code> in the folder <code>CLAUDE_CONFIG_DIR</code> names.</li>
        <li>What sessions wrote to the shared build caches stays, and later builds use it.</li>
        <li>The MCP servers allowed below every root stay in the file{read?.allowedMcpServers.length ? <>: {read.allowedMcpServers.join(', ')}</> : ' (none now)'}.</li>
      </ul>
    </div>
  </SettingsSection>;
}
