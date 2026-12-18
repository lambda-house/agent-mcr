import { useState } from 'react';
import { Badge, Button } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import { runtimePluginApi, useRuntimePluginState, type KnownRuntimePlugin } from '../plugins/runtime';
import { FEATURE } from '../utils/features';
import { useIncidentState } from '../utils/incidents';
import { FeatureGate } from './FeaturesSettings';

// Settings → Plugins: the plugins in Agent MCR's plugins folder (MCR-596),
// each with the person's approval. The question itself is a native dialog
// (ui_plugins.rs); nothing here can answer it.

const err = (e: unknown) => (e as { message?: string })?.message ?? String(e);

const describe = (p: KnownRuntimePlugin, running: boolean): [label: string, tone: 'ok' | 'warn' | 'neutral', text: string] => {
  if (p.approvedDigest === undefined) return ['Not approved', 'warn', 'It does not run until you approve it. Approve it only if you wrote it or trust who did.'];
  if (p.approvedDigest !== p.digest) {
    return ['Changed', 'warn', running
      ? 'Its files changed since you approved it. The version you approved runs until you approve the new one or the window closes.'
      : 'Its files changed since you approved it. It does not run until you approve them.'];
  }
  return running ? ['Approved', 'ok', 'It runs with full access.'] : ['Approved', 'neutral', 'It is approved but not running.'];
};

const RuntimePlugins = () => {
  const { dir, known, loaded, errors } = useRuntimePluginState();
  const [busy, setBusy] = useState('');
  const [failed, setFailed] = useIncidentState('settings.plugins.failed', '');
  const run = async (id: string, act: (id: string) => Promise<unknown>) => {
    setBusy(id);
    setFailed('');
    try { await act(id); } catch (e) { setFailed(err(e)); } finally { setBusy(''); }
  };

  return <>
    <p>
      A runtime plugin is code that runs inside Agent MCR with the app's full access: it can read your sessions, type into
      their terminals and run commands as you. Each one waits for your approval, and again after every change to its files,
      a rebuild of a linked source included. Folder: <code>{dir}</code>
    </p>
    {known.size === 0 && <p>No runtime plugins in the folder.</p>}
    {[...known.values()].map((p) => {
      const { id, name, version, dev } = p.manifest;
      const [label, tone, text] = describe(p, loaded.has(id));
      return <div key={id} className="settings-card settings-plugin-link-card" data-runtime-plugin={id}>
        <div className="settings-plugin-link-title">
          <strong>{name}</strong> <code>{id}</code> <span>{version}{dev ? ' (dev)' : ''}</span> <Badge tone={tone}>{label}</Badge>
        </div>
        <div className="settings-plugin-link-meta">
          <span>{text}</span>
          <span>SHA-256 <code>{p.digest}</code></span>
        </div>
        <div className="settings-plugin-link-actions">
          {p.approvedDigest !== p.digest && <Button size="sm" disabled={busy !== ''} onClick={() => void run(id, runtimePluginApi.approve)}>Review and approve…</Button>}
          {p.approvedDigest !== undefined && <Button size="sm" disabled={busy !== ''} onClick={() => void run(id, runtimePluginApi.revoke)}>Revoke</Button>}
        </div>
      </div>;
    })}
    {failed && <p role="alert">{failed}</p>}
    {errors.size > 0 && <div className="settings-plugin-errors" role="alert">
      {[...errors].map(([id, message]) => <div key={id}><strong>{id}</strong>: {message}</div>)}
    </div>}
  </>;
};

export const RuntimePluginsSection = () => (
  <SettingsSection title="Runtime plugins">
    <FeatureGate id={FEATURE.runtimePlugins}><RuntimePlugins /></FeatureGate>
  </SettingsSection>
);

export default RuntimePluginsSection;
