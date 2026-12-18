import { useVisibleIncident } from '../utils/incidents';
import { useEffect, useMemo, useState } from 'react';
import { Button, SettingRow } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import { DEFAULT_TERMINAL_FONT, TERMINAL_FONT_SIZE, cleanFamily, cleanSize, fontAvailable, fontMonospaced, offeredFamilies, terminalFontFamily, useTerminalFont, webMonospaceFamilies } from '../utils/terminalFont';
import { installedMonospaceFonts } from '../utils/tauri';

const PREVIEW = ['$ git log --oneline -3', '0O 1lI {}[]() -> => != <= _gjpqy', '│ ╭──╮ ✓ ✗ … ⏺'];

/** Whether `next` is `before` with one character typed or deleted, as typing changes a field. */
export function oneKeyApart(before: string, next: string): boolean {
  if (Math.abs(before.length - next.length) !== 1) return false;
  const [long, short] = before.length > next.length ? [before, next] : [next, before];
  let i = 0;
  while (i < short.length && long[i] === short[i]) i++;
  return long.slice(i + 1) === short.slice(i);
}

/** Settings → Terminal: the font and size every hosted terminal draws in. */
export default function TerminalSettings() {
  const family = useTerminalFont((s) => s.family);
  const size = useTerminalFont((s) => s.size);
  const setFont = useTerminalFont((s) => s.setFont);
  const reset = useTerminalFont((s) => s.reset);
  // Typed text is a draft until Enter, leaving the field, or a pick from the list:
  // a half-typed name would make every terminal measure its cells again. A pick replaces
  // the text at once, so "Hack" typed on the way to "Hack Nerd Font Mono" is no pick
  const [familyDraft, setFamilyDraft] = useState(family);
  const [sizeDraft, setSizeDraft] = useState(String(size));
  useEffect(() => { setFamilyDraft(family); }, [family]);
  useEffect(() => { setSizeDraft(String(size)); }, [size]);
  // The list: the monospaced fonts installed here, as the system's font folders have them, and the page's own,
  // each shown as soon as it is known
  const [installed, setInstalled] = useState<string[]>([]);
  const [web, setWeb] = useState<string[]>([]);
  useEffect(() => {
    let live = true;
    installedMonospaceFonts().then((names) => { if (live) setInstalled(names); }, () => {});
    webMonospaceFamilies().then((names) => { if (live) setWeb(names); }, () => {});
    return () => { live = false; };
  }, []);
  const suggestions = useMemo(() => offeredFamilies([...installed, ...web]), [installed, web]);
  const missing = useMemo(() => family !== '' && fontAvailable(family) === false, [family]);
  useVisibleIncident('terminal.font.missing', missing);
  const proportional = useMemo(() => family !== '' && !missing && fontMonospaced(family) === false, [family, missing]);

  const commitFamily = (value = familyDraft) => {
    setFont({ family: value });
    setFamilyDraft(cleanFamily(value));
  };
  const editSize = (value: string) => {
    setSizeDraft(value);
    const n = Number(value);
    // Only a size in range is taken while typing: "1" on the way to "14" is not 8 for a moment
    if (value.trim() && Number.isInteger(n) && n >= TERMINAL_FONT_SIZE.min && n <= TERMINAL_FONT_SIZE.max) setFont({ size: n });
  };
  const commitSize = () => {
    const n = cleanSize(sizeDraft.trim() ? sizeDraft : size);
    setFont({ size: n });
    setSizeDraft(String(n));
  };
  const changed = family !== DEFAULT_TERMINAL_FONT.family || size !== DEFAULT_TERMINAL_FONT.size;

  return (
    <SettingsSection title="Terminal" description="How hosted terminals draw their text. Open terminals change at once.">
      <div className="settings-card">
        <SettingRow
          label="Font"
          description={<>
            The name of a monospaced font installed on this computer. Empty for the default: the system's monospaced font.
            {missing && <><br/><span role="status" className="hs-local-error">{`"${family}" is not installed, or this window cannot draw it: terminals use the default.`}</span></>}
            {proportional && <><br/><span role="status" className="hs-local-warning">{`"${family}" is not monospaced: terminals fit each letter to a column, so text looks uneven.`}</span></>}
          </>}
          control={<>
            <input
              type="text" className="hs-local-field" aria-label="Terminal font" list="hs-terminal-fonts" placeholder="Default" spellCheck={false} maxLength={64}
              value={familyDraft}
              onChange={(e) => {
                const value = e.target.value;
                const picked = suggestions.includes(value) && !oneKeyApart(familyDraft, value);
                setFamilyDraft(value);
                if (picked) commitFamily(value);
              }}
              onBlur={() => commitFamily()}
              onKeyDown={(e) => { if (e.key === 'Enter') commitFamily(); }}
            />
            <datalist id="hs-terminal-fonts">{suggestions.map((name) => <option key={name} value={name}/>)}</datalist>
          </>}
        />
        <SettingRow
          label="Size"
          description={`In pixels, ${TERMINAL_FONT_SIZE.min} to ${TERMINAL_FONT_SIZE.max}. The default is ${DEFAULT_TERMINAL_FONT.size}.`}
          control={<input
            type="number" className="hs-local-field hs-font-size" aria-label="Terminal font size"
            min={TERMINAL_FONT_SIZE.min} max={TERMINAL_FONT_SIZE.max} step={1}
            value={sizeDraft}
            onChange={(e) => editSize(e.target.value)}
            onBlur={commitSize}
            onKeyDown={(e) => { if (e.key === 'Enter') commitSize(); }}
          />}
        />
        <div className="hs-font-preview" role="figure" aria-label="Terminal font preview" style={{ fontFamily: terminalFontFamily(family), fontSize: size }}>
          {PREVIEW.map((line) => <div key={line}>{line}</div>)}
        </div>
        <SettingRow
          label="Default font"
          description={`${DEFAULT_TERMINAL_FONT.size} pixels in the system's monospaced font.`}
          control={<Button size="sm" disabled={!changed} onClick={reset}>Reset</Button>}
        />
      </div>
    </SettingsSection>
  );
}
