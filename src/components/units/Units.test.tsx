// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import Units, { type UnitsProps } from './Units';
import { broken, definition, exported, faults, fixtureCodec, gaps, shipped } from './fixture';
import { faultLine, words, type UnitRead } from './unit';

let root: Root; let host: HTMLDivElement;
const onImport = vi.fn<UnitsProps['onImport']>();
const onExport = vi.fn<UnitsProps['onExport']>();
const flush = () => act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); });
const render = async (codec = fixtureCodec([])) => {
  await act(async () => root.render(<Units shipped={shipped} codec={codec} onImport={onImport} onExport={onExport}/>));
  await flush();
};
const q = <T extends HTMLElement>(sel: string) => host.querySelector<T>(sel)!;
const button = (name: string) => [...host.querySelectorAll('button')].find(b => b.textContent === name);
const click = async (name: string) => { await act(async () => button(name)!.click()); await flush(); };
const editor = () => q<HTMLTextAreaElement>('textarea');
const status = () => q('.units-status').textContent;
const preview = () => host.querySelector<HTMLElement>('article');
const type = (value: string) => act(async () => {
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(editor(), value);
  editor().dispatchEvent(new Event('input', { bubbles: true }));
});
const key = (name: string) => act(async () => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true })); });

beforeEach(() => {
  vi.resetAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div'); document.body.append(host); root = createRoot(host);
});
afterEach(async () => { await act(async () => root.unmount()); host.remove(); });

it('has a fixture of the unit that is shipped now', () => {
  // Word for word, without a parser: comments and the two ways to write a list aside
  const said = (yaml: string) => yaml.replace(/(^|\s)#.*$/gm, '').split(/[\s[\]{},'"|]+/).filter(w => w && w !== '-');
  expect(said(exported)).toEqual(said(shipped));
});

it('previews the shipped unit: members, relations, skills and requested rights', async () => {
  await render();
  expect(preview()!.querySelector('h2')!.textContent).toBe('Feature delivery');
  const members = [...host.querySelectorAll<HTMLElement>('[data-member]')];
  expect(members.map(m => m.dataset.member)).toEqual(['supervisor', 'engineer', 'validator', 'evaluator']);
  const engineer = members[1].textContent!;
  for (const part of ['implementer', '3 sessions', 'implement, focused-work', 'Edit worktree', 'Test']) expect(engineer).toContain(part);
  // Only the lead delivers (MCR-760)
  for (const part of ['Push branch', 'Open PR', 'Update PR', 'Merge PR']) expect(engineer).not.toContain(part);
  // MCR-760: a validator that left its verdict may still run beside the next one
  const validator = members[2].textContent!;
  expect(validator).toContain('One per review; the next waits for its verdict');
  expect(validator).not.toContain('At once');
  expect(members[0].textContent).toContain('At once1 session');
  expect([...host.querySelectorAll('.units-relations li')].map(li => li.textContent)).toEqual([
    'supervisor directs engineer', 'validator reviews supervisor, engineer', 'evaluator observes supervisor, engineer, validator',
  ]);
  const skills = [...host.querySelectorAll('details')];
  expect(skills).toHaveLength(Object.keys(definition.spec.skills).length);
  expect(skills[1].textContent).toContain('Used by engineer, validator');
  expect(skills[1].querySelector('pre')!.textContent).toBe(definition.spec.skills['focused-work'].text);
  expect(q('[aria-label="Delivery"]').textContent).toContain('No P1 P2');
  expect(status()).toBe('Valid. This installation has its roles.');
});

it('names each role gap at its member and checks again on request', async () => {
  const parse = vi.fn(fixtureCodec(gaps).parse);
  await render({ ...fixtureCodec(gaps), parse });
  expect([...host.querySelectorAll('.units-gaps li')].map(li => li.textContent)).toEqual(gaps);
  expect(q('[data-member="evaluator"] .units-gap').textContent).toBe('there is no such role');
  expect(q('[data-member="validator"]').textContent).toContain('a scratch worktree');
  expect(q('[data-member="engineer"]').textContent).not.toContain('Role gap');
  expect(button('Export…')!.disabled).toBe(false); // the file is right; the installation is not
  parse.mockResolvedValue({ definition, gaps: [] });
  await click('Check again');
  expect(host.querySelector('.units-gaps')).toBeNull();
});

it('does not take roles it could not read for roles that fit', async () => {
  await render(fixtureCodec(null));
  expect(status()).toBe('Valid. The roles were not checked.');
  expect(preview()!.textContent).toContain('The roles were not checked');
});

it('shows no preview and exports nothing from the moment of an edit until the new text passed', async () => {
  const waiting = new Map<string, (read: UnitRead) => void>();
  const parse = vi.fn((text: string) => new Promise<UnitRead>(resolve => { waiting.set(text, resolve); }));
  await render({ ...fixtureCodec([]), parse });
  const answer = (text: string, read: UnitRead) => act(async () => waiting.get(text)!(read));
  await answer(shipped, { definition, gaps: [] });
  expect(preview()).not.toBeNull();

  await type('one');
  expect(preview()).toBeNull();
  expect(button('Export…')!.disabled).toBe(true);
  await type('two');
  await answer('two', { error: 'spec.label: 1 to 60 characters' });
  await answer('one', { definition, gaps: [] }); // late, of a text that is gone
  expect(preview()).toBeNull();
  expect(status()).toContain('Not a valid unit: spec.label: 1 to 60 characters');
  expect(editor().getAttribute('aria-invalid')).toBe('true');

  await type('three');
  expect(status()).toBe('Checking…'); // nor does the old error stay
});

it.each(faults)('shows the error of "$to" and leads to the place', async fault => {
  await render();
  await type(broken(fault)); await flush();
  expect(status()).toContain(fault.error);
  expect(preview()).toBeNull();
  const line = faultLine(fault.error);
  await click(line === null ? 'Edit the YAML' : `Go to line ${line}`);
  expect(document.activeElement).toBe(editor());
  expect(q('[id$="-yaml-panel"]').hidden).toBe(false);
  if (line !== null) {
    const { value, selectionStart, selectionEnd } = editor();
    expect(value.slice(selectionStart, selectionEnd)).toBe(value.split('\n')[line - 1]);
    expect(value.slice(selectionStart, selectionEnd)).toContain(fault.to);
  }
});

it('says when the check itself failed, and can ask again', async () => {
  const parse = vi.fn(fixtureCodec([]).parse).mockRejectedValueOnce('the service does not answer');
  await render({ ...fixtureCodec([]), parse });
  expect(status()).toContain('could not be checked: the service does not answer');
  expect(preview()).toBeNull();
  await click('Check again');
  expect(preview()).not.toBeNull();
});

it('moves between the views with the arrow keys, each tab naming its panel', async () => {
  await render();
  const tabs = [...host.querySelectorAll<HTMLElement>('[role="tab"]')];
  for (const tab of tabs) {
    expect(document.getElementById(tab.getAttribute('aria-controls')!)!.getAttribute('aria-labelledby')).toBe(tab.id);
  }
  tabs[0].focus();
  await key('ArrowRight');
  expect(document.activeElement).toBe(tabs[1]);
  expect(q('[id$="-yaml-panel"]').hidden).toBe(false);
  expect(q('[id$="-preview-panel"]').hidden).toBe(true);
  await key('Home');
  expect(document.activeElement).toBe(tabs[0]);
  expect(q('[id$="-preview-panel"]').hidden).toBe(false);
});

it('passes checked YAML to the native exporter and reads back canonical YAML', async () => {
  const codec = fixtureCodec([]);
  onExport.mockResolvedValueOnce(true).mockResolvedValueOnce(false).mockRejectedValueOnce('the disk is full');
  await render(codec);
  await click('Export…');
  expect(onExport).toHaveBeenCalledWith('feature-delivery.yaml', shipped);
  expect(status()).toContain('Exported feature-delivery.yaml.');
  await click('Export…'); // cancelled
  expect(status()).not.toContain('Exported');
  await click('Export…');
  expect(q('[role="alert"]').textContent).toBe('Export failed: the disk is full');

  onImport.mockResolvedValue(exported);
  await click('Import…');
  expect(editor().value).toBe(exported);
  expect(preview()!.querySelector('h2')!.textContent).toBe('Feature delivery');
});

it('imports as a draft, keeps the text on a cancel or an error, and can bring a draft back', async () => {
  await render();
  const draft = broken(faults[0]);
  await type(draft); await flush();
  onImport.mockResolvedValueOnce(null).mockRejectedValueOnce('not a text file').mockResolvedValueOnce('not: a unit');
  await click('Import…');
  expect(editor().value).toBe(draft);
  await click('Import…');
  expect(q('[role="alert"]').textContent).toBe('Import failed: not a text file');
  expect(editor().value).toBe(draft);
  await click('Import…');
  expect(editor().value).toBe('not: a unit');
  expect(preview()).toBeNull();
  expect(status()).toContain('Nothing was saved or approved.');
  await click('Restore last replaced draft');
  expect(editor().value).toBe(draft);
  expect((document.activeElement as HTMLElement).getAttribute('role')).toBe('tab'); // the focus is not lost with the button
  await click('Reset to shipped');
  expect(preview()).not.toBeNull();
});

it('keeps the last replaced draft through a reset and imports that replace nothing', async () => {
  const restore = 'Restore last replaced draft';
  await render();
  const draft = broken(faults[0]);
  onImport.mockResolvedValue(exported);
  await type(draft); await flush();
  await click('Reset to shipped');
  await click('Import…');
  await click('Import…'); // the same file again
  expect(editor().value).toBe(exported);
  await click(restore);
  expect(editor().value).toBe(draft);

  // One level: the import was replaced last, so that is what a reset after it leaves to restore
  await click('Import…');
  await click('Reset to shipped');
  await click(restore);
  expect(editor().value).toBe(exported);
  expect(button(restore)).toBeUndefined(); // it is the text now
  await click('Reset to shipped');
  expect(button(restore)).toBeDefined();
});

it.each([
  ['the status line', { failed: true }],
  ['the role gaps', { gaps }],
  ['the roles not read', { gaps: null }],
])('keeps the focus in the view when Check again goes away: %s', async (_, first) => {
  for (const view of 'failed' in first ? ['Preview', 'YAML'] : ['Preview']) {
    const parse = vi.fn(fixtureCodec([]).parse);
    if ('failed' in first) parse.mockRejectedValueOnce('no answer');
    else parse.mockResolvedValueOnce({ definition, gaps: first.gaps! });
    await render({ ...fixtureCodec([]), parse });
    const tab = [...host.querySelectorAll<HTMLElement>('[role="tab"]')].find(t => t.textContent === view)!;
    await act(async () => tab.click());
    button('Check again')!.focus();
    await click('Check again');
    expect(button('Check again')).toBeUndefined();
    expect(document.activeElement).toBe(tab);
  }
});

it('selects the line of the error in a file with CRLF line ends', async () => {
  // A browser's textarea gives its value with LF, whatever it was set to; happy-dom does not
  const raw = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.get!;
  const value = vi.spyOn(HTMLTextAreaElement.prototype, 'value', 'get').mockImplementation(function (this: HTMLTextAreaElement) {
    return (raw.call(this) as string).replace(/\r\n?/g, '\n');
  });
  try {
    const codec = fixtureCodec([]);
    await render({ ...codec, parse: text => codec.parse(text.replace(/\r\n/g, '\n')) });
    const fault = faults.find(f => f.to === 'activation: at-the-end')!;
    onImport.mockResolvedValue(broken(fault).replace(/\n/g, '\r\n'));
    await click('Import…');
    await click(`Go to line ${faultLine(fault.error)}`);
    const { selectionStart, selectionEnd } = editor();
    expect(editor().value.slice(selectionStart, selectionEnd)).toBe('      activation: at-the-end');
  } finally { value.mockRestore(); }
});

it('reads the words of the file and the line of an error', () => {
  expect(['merge-pr', 'read-ci', 'no-p1-p2', 'build'].map(words)).toEqual(['Merge PR', 'Read CI', 'No P1 P2', 'Build']);
  expect(faultLine('line 7: a `*name` has the name of an `&name`')).toBe(7);
  expect(faultLine('spec.relations: nobody reviews engineer')).toBeNull();
});

// MCR-745: an update ships new words, and a preset saved before it keeps its own until both steps are taken
it('keeps a saved preset over the shipped text until it is reset and saved', async () => {
  const save = vi.fn().mockResolvedValue('second');
  await act(async () => root.render(<Units shipped={shipped} codec={fixtureCodec([])} onImport={onImport} onExport={onExport}
    preset={{ yaml: exported, revision: 'first' }} onSave={save}/>));
  await click('YAML');
  expect(editor().value).toBe(exported);
  await click('Reset to shipped');
  expect(editor().value).toBe(shipped);
  expect(save).not.toHaveBeenCalled();
  expect(q('[data-launch-hint]').textContent).toContain('saved revision first, not these unsaved edits');
  await click('Save preset');
  expect(save).toHaveBeenCalledWith(shipped, 'first');
});

it('names the saved revision Live starts, and says that unsaved edits are not started', async () => {
  const save = vi.fn().mockRejectedValueOnce('stale revision').mockResolvedValueOnce('second');
  onImport.mockResolvedValue(shipped);
  await act(async () => root.render(<Units shipped={shipped} codec={fixtureCodec([])} onImport={onImport} onExport={onExport}
    preset={{ yaml: shipped, revision: 'first' }} onSave={save}/>));
  const hint = () => q('[data-launch-hint]').textContent;
  expect(hint()).toBe('Start a saved unit from Live → +. Saved revision first.');
  await click('Import…');
  expect(hint()).toBe('Start a saved unit from Live → +. Live starts the saved revision first, not these unsaved edits.');
  expect(save).not.toHaveBeenCalled();
  await click('Save preset');
  expect(save).toHaveBeenCalledWith(shipped, 'first');
  expect(hint()).toContain('saved revision first, not these unsaved edits');
  expect(q('[role="alert"]').textContent).toContain('stale revision');
  await click('Save preset');
  expect(hint()).toBe('Start a saved unit from Live → +. Saved revision second.');
  expect(button('Save preset')!.disabled).toBe(true);
  // The editor holds no repository, task, approval, run or session control
  expect(host.querySelector('.units-launch, .units-runs')).toBeNull();
});
