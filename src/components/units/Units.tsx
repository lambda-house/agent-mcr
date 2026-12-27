import { incident, useIncidentState, useVisibleIncident } from '../../utils/incidents';
import { useEffect, useId, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Badge, Button, EmptyState, Tabs } from '@lambda-house/ui';
import UnitPreview from './UnitPreview';
import { faultLine, type UnitCodec, type UnitRead } from './unit';
import './units.css';

export interface UnitsProps {
  /** The YAML of the unit the app ships; read once, at the first render */
  shipped: string;
  /** The Rust side; keep it the same object between renders */
  codec: UnitCodec;
  /** Asks for a file and gives its text; null when the person cancelled */
  onImport: () => Promise<string | null>;
  preset?: { yaml: string; revision: string };
  onSave?: (text: string, previous: string) => Promise<string>;
  /** Rust serializes the checked editor text and writes to the chosen file. False on cancellation. */
  onExport: (fileName: string, yaml: string) => Promise<boolean>;
}

type View = 'preview' | 'yaml';

/** Units (MCR-576): one unit as a preview and as YAML. It configures and starts nothing: Live starts the saved revision (MCR-670). */
export default function Units({ shipped, codec, onImport, onExport, preset, onSave }: UnitsProps) {
  const id = useId();
  const editor = useRef<HTMLTextAreaElement>(null);
  const [view, setView] = useState<View>('preview');
  // Each question is an object of its own, and an answer counts only for the question it was given
  // to: after an edit there is none until the new text's arrives, so nothing stale can be shown
  const [saved, setSaved] = useState(preset);
  const [asked, setAsked] = useState({ text: preset?.yaml ?? shipped });
  // An import of the exact saved text is still a new, unapproved draft.
  const [imported, setImported] = useState(false);
  const [answer, setAnswer] = useState<{ asked: object; read?: UnitRead; failed?: string } | null>(null);
  const [replaced, setReplaced] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState('');
  const [failure, setFailure] = useIncidentState('units.definition.failed', '');

  useEffect(() => {
    let live = true;
    codec.parse(asked.text).then(
      read => { if (live) setAnswer({ asked, read }); },
      e => { if (live) setAnswer({ asked, failed: incident('units.preview.failed', String(e)) }); },
    );
    return () => { live = false; };
  }, [asked, codec]);

  const { text } = asked;
  const dirty = imported || text !== (saved?.yaml ?? shipped);
  const current = answer?.asked === asked ? answer : null;
  const unit = current?.read && 'definition' in current.read ? current.read : null;
  const error = current?.read && 'error' in current.read ? current.read.error : null;
  useVisibleIncident('units.yaml.invalid', error !== null);
  const line = error === null ? null : faultLine(error);

  const say = (done: string, failed = '') => { setNote(done); setFailure(failed); };
  const edit = (next: string) => { say(''); setAsked({ text: next }); };
  // For a button that goes away or is disabled by its own click: the focus moves to the open view's tab
  const focusTab = () => document.getElementById(`${id}-${view}`)?.focus();
  const checkAgain = () => { setAsked({ text }); focusTab(); };
  /** Another unit in place of the text. The last draft this replaced can be restored; a replacement that takes no draft away leaves it be */
  const replace = (next: string) => { if (text !== shipped && text !== next) setReplaced(text); edit(next); };
  const replaceByButton = (next: string) => { if (busy) return; replace(next); focusTab(); };

  const run = async (what: string, job: () => Promise<string>) => {
    if (busy) return;
    setBusy(true); say('');
    try { say(await job()); }
    catch (e) { say('', `${what} failed: ${String(e)}`); }
    finally { setBusy(false); }
  };
  const importFile = () => run('Import', async () => {
    const next = await onImport();
    if (next === null) return '';
    setImported(true);
    replace(next);
    return 'Imported as a draft. Nothing was saved or approved.';
  });
  const saveFile = () => saved && onSave && unit && run('Save', async () => {
    const revision = await onSave(text, saved.revision);
    setSaved({ yaml: text, revision });
    setImported(false);
    return 'Saved locally. A unit started from now on uses it; a Work unit needs the new charter approved first.';
  });
  const exportFile = () => unit && run('Export', async () => {
    const name = `${unit.definition.metadata.name}.yaml`;
    return await onExport(name, text) ? `Exported ${name}.` : '';
  });

  const toFault = () => {
    flushSync(() => setView('yaml'));
    const el = editor.current;
    if (!el) return;
    el.focus();
    if (line === null) return;
    // Its own value, not `text`: the field turns CRLF into LF, and the selection counts in that
    const lines = el.value.split('\n');
    const start = lines.slice(0, line - 1).reduce((sum, l) => sum + l.length + 1, 0);
    el.setSelectionRange(start, start + (lines[line - 1]?.length ?? 0));
    el.scrollTop = el.scrollHeight / lines.length * (line - 4);
  };

  return <section className="units" aria-label="Units">
    <div className="units-bar">
      <Tabs className="units-tabs" label="Unit" idPrefix={id} value={view} onChange={setView} tabs={[{ value: 'preview', label: 'Preview' }, { value: 'yaml', label: 'YAML' }]}/>
      <Badge>{dirty ? 'Draft, not saved' : saved && saved.revision !== 'shipped' ? 'Saved locally' : 'Shipped with the app'}</Badge>
      <span className="units-actions">
        {saved && dirty && <Button size="sm" aria-disabled={busy} onClick={() => {
          if (!busy) { setImported(false); replaceByButton(saved.yaml); }
        }}>Discard draft</Button>}
        {replaced !== null && replaced !== text && <Button size="sm" aria-disabled={busy} onClick={() => replaceByButton(replaced)}>Restore last replaced draft</Button>}
        <Button size="sm" aria-disabled={busy} disabled={text === shipped} onClick={() => replaceByButton(shipped)}>Reset to shipped</Button>
        <Button size="sm" aria-disabled={busy} onClick={() => void importFile()}>Import…</Button>
        {onSave && <Button size="sm" aria-disabled={busy} disabled={!unit || !dirty} onClick={() => void saveFile()}>Save preset</Button>}
        <Button size="sm" variant="primary" aria-disabled={busy} disabled={!unit} title="Writes the checked unit anew, without its comments" onClick={() => void exportFile()}>Export…</Button>
      </span>
    </div>

    <div className="units-status">
      <span id={`${id}-status`} role="status" className={error !== null || current?.failed !== undefined ? 'units-error' : undefined}>
        {!current ? 'Checking…'
          : error !== null ? `Not a valid unit: ${error}`
          : current.failed !== undefined ? `The unit could not be checked: ${current.failed}`
          : unit?.gaps === null ? 'Valid. The roles were not checked.'
          : unit?.gaps.length ? 'Valid, but this installation lacks roles it needs.'
          : 'Valid. This installation has its roles.'}
      </span>
      {error !== null && (line !== null || view === 'preview') && <Button size="xs" onClick={toFault}>{line === null ? 'Edit the YAML' : `Go to line ${line}`}</Button>}
      {current?.failed !== undefined && <Button size="xs" onClick={checkAgain}>Check again</Button>}
      {note && <span role="status">{note}</span>}
      {failure && <span role="alert" className="units-error">{failure}</span>}
    </div>

    <div role="tabpanel" id={`${id}-preview-panel`} aria-labelledby={`${id}-preview`} className="units-panel" tabIndex={0} hidden={view !== 'preview'}>
      {unit
        ? <>
          {saved && <p className="units-hint" data-launch-hint>Start a saved unit from Live → +. {dirty
            ? `Live starts the saved revision ${saved.revision.slice(0, 8)}, not these unsaved edits.`
            : `Saved revision ${saved.revision.slice(0, 8)}.`}</p>}
          <UnitPreview definition={unit.definition} gaps={unit.gaps} onCheckAgain={checkAgain} draft={unit}/>
        </>
        : current && <EmptyState title="No preview">Only a unit that passed the check is shown.</EmptyState>}
    </div>
    <div role="tabpanel" id={`${id}-yaml-panel`} aria-labelledby={`${id}-yaml`} className="units-panel" hidden={view !== 'yaml'}>
      <textarea ref={editor} className="units-yaml" aria-label="Unit YAML" aria-invalid={error !== null} aria-describedby={`${id}-status`}
        value={text} readOnly={busy} spellCheck={false} wrap="off" onChange={e => edit(e.target.value)}/>
    </div>
  </section>;
}
