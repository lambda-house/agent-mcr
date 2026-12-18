import { useIncidentState } from '../utils/incidents';
import React, { useEffect, useRef, useState, type ReactNode } from 'react';
import { Button, SettingRow } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import { CHANNEL_LABEL, PRESET_SUMMARY, featuresApi, featureOn, useFeatures, watchFeatures, type Channel, type FeatureId, type FeatureState } from '../utils/features';
import { ChannelBadge } from './ChannelBadge';

const err = (e: unknown) => e instanceof Error ? e.message : String(e);
const PRESETS: Channel[] = ['stable', 'beta', 'alpha'];

/** The status, read when shown and kept fresh when the window is looked at again */
function useFeaturesStatus() {
  const status = useFeatures(s => s.status);
  // The window's first read is watchFeatures' own; a later showing of the tab reads again. Once per showing:
  // development's StrictMode runs this effect twice on the same tab, and the ref outlives that
  const read = useRef(false);
  useEffect(() => {
    if (read.current) return;
    read.current = true;
    if (!watchFeatures()) void useFeatures.getState().refresh();
  }, []);
  return status;
}

/** Stable, Beta or Experimental: three choices with what each adds. Used here and on the welcome card */
export function PresetChoice({ value, onChange, disabled = false }: { value: Channel; onChange: (c: Channel) => void; disabled?: boolean }) {
  return <div className="hs-presets" role="radiogroup" aria-label="Features to offer">
    {PRESETS.map(c => (
      <label key={c} className={`hs-preset${value === c ? ' active' : ''}`}>
        <input type="radio" name="features-preset" value={c} checked={value === c} disabled={disabled} onChange={() => onChange(c)}/>
        <span><strong>{CHANNEL_LABEL[c]}</strong> <small>{PRESET_SUMMARY[c]}</small></span>
      </label>
    ))}
  </div>;
}

function why(f: FeatureState): string {
  if (f.inUse) return 'In use: turn it off in its own settings first.';
  if (f.own !== null) return f.own ? 'On by your choice.' : 'Off by your choice.';
  return 'As the preset says.';
}

/**
 * Settings → Features: the preset, then each feature that is not stable with
 * its switch. What is switched is what the app offers; a feature that
 * changes what the service does still asks in its own settings.
 */
export const FeaturesSettings: React.FC = () => {
  const status = useFeaturesStatus();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useIncidentState('settings.features.failed', '');
  const change = (c: Parameters<typeof featuresApi.set>[0]) => {
    setBusy(true); setError('');
    featuresApi.set(c).catch(e => setError(err(e))).finally(() => setBusy(false));
  };
  return (
    <SettingsSection title="Features">
      <p className="settings-section-description">
        Agent MCR offers what is ready for everyone, and on request what is still being checked (Beta) or early (Experimental). Every agent you have installed is offered whatever you choose here; its badge says how far its support is.
      </p>
      {error && <p role="alert">{error}</p>}
      {!status && !error && <p role="status">Loading features…</p>}
      {status && <>
        <div className="settings-card">
          <PresetChoice value={status.preset} disabled={busy} onChange={preset => change({ preset })}/>
          {status.features.some(f => f.own !== null) && <SettingRow label="Your own switches" description="Features you switched on or off by themselves keep that choice when you change the preset." control={
            <Button size="sm" disabled={busy} onClick={() => change({ clear: true })}>Follow the preset</Button>
          }/>}
        </div>
        {(['beta', 'alpha'] as const).map(channel => (
          <div key={channel} className="settings-card" aria-label={`${CHANNEL_LABEL[channel]} features`}>
            {status.features.filter(f => f.channel === channel).map(f => (
              <SettingRow key={f.id} label={<>{f.label} <ChannelBadge channel={f.channel}/></>} description={<>{f.summary} <em>{why(f)}</em>
                {f.id === 'slack' && f.inUse && status.preset === 'stable' && f.own !== true && <>
                  {' '}<Button size="sm" disabled={busy} onClick={() => change({ id: 'slack', on: true })}>Show Integrations tab</Button>
                </>}{f.id === 'supervision' && status.previewsSupervisionOff ? <> <b>previews.json in Agent MCR's config folder turns it off.</b></> : null}</>} control={
                <label className="settings-toggle">
                  <input type="checkbox" aria-label={f.label} checked={f.on} disabled={busy || (f.inUse && f.on) || (f.id === 'supervision' && !!status.previewsSupervisionOff)} onChange={e => change({ id: f.id, on: e.target.checked })}/>
                  <span className="settings-toggle-slider"/>
                </label>
              }/>
            ))}
          </div>
        ))}
      </>}
    </SettingsSection>
  );
};

/**
 * In place of a surface whose feature is off: what it is and a way to turn
 * it on. The surface itself is not mounted.
 */
export function FeatureGate({ id, children }: { id: FeatureId; children: ReactNode }) {
  const status = useFeaturesStatus();
  const [error, setError] = useIncidentState('settings.preset.failed', '');
  if (featureOn(status, id)) return <>{children}</>;
  // Not known yet: nothing, rather than an off note that may be wrong
  if (!status) return null;
  const f = status?.features.find(x => x.id === id);
  // previews.json (MCR-251) wins over any switch here: say so instead of offering one that does nothing
  const byFile = id === 'supervision' && status?.previewsSupervisionOff;
  return <div className="hs-feature-off" role="note">
    <p><strong>{f?.label ?? 'This feature'}</strong> <ChannelBadge channel={f?.channel}/> is off. {f?.summary}</p>
    {byFile ? <p><code>previews.json</code> in Agent MCR's config folder turns it off, whatever is chosen here. Remove the file, or its <code>"supervision": false</code>, and the switch in Settings → Features decides again.</p> : <p>
      <Button size="sm" onClick={() => { setError(''); featuresApi.set({ id, on: true }).catch(e => setError(err(e))); }}>Turn it on</Button>
      {' '}<small>Settings → Features has every feature that is not stable yet.</small>
    </p>}
    {error && <p role="alert">{error}</p>}
  </div>;
}

export default FeaturesSettings;
