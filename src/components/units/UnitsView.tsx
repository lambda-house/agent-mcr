import { useIncidentState } from '../../utils/incidents';
import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from '@lambda-house/ui';
import { FEATURE, useFeature } from '../../utils/features';
import Units from './Units';
import UnitProject from './UnitProject';
import type { UnitCodec } from './unit';

interface Preset { shipped: string; yaml: string; revision: string; runtime: boolean }
const codec: UnitCodec = { parse: text => invoke('units_preview', { text }) };

export default function UnitsView() {
  const enabled = useFeature(FEATURE.workUnits);
  return enabled ? <Editor/> : null;
}

function Editor() {
  const [preset, setPreset] = useState<Preset>();
  const [error, setError] = useIncidentState('units.read.failed', '');
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let current = true;
    invoke<Preset>('units_load').then(
      result => { if (current) setPreset(result); },
      reason => { if (current) setError(String(reason)); },
    );
    return () => { current = false; };
  }, [attempt]);
  if (!preset) return error
    ? <p role="alert">{error} <Button onClick={() => { setError(''); retry(attempt + 1); }}>Retry</Button></p>
    : <p role="status">Loading Units…</p>;
  return <Units shipped={preset.shipped} preset={preset} codec={codec}
    onImport={() => invoke('units_import')}
    onSave={(text, previous) => invoke('units_save', { text, previous })}
    onExport={(_, text) => invoke('units_export', { text })}
    project={preset.runtime ? (revision, busy) => <UnitProject key={revision} revision={revision} busy={busy}/> : undefined}/>;
}
