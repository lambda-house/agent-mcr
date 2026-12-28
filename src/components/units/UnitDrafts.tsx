import type { ReactNode } from 'react';
import { create } from 'zustand';
import { Button } from '@lambda-house/ui';
import { formatAge } from '../../utils/agent';
import type { DraftWaiting } from '../../utils/harness';
import { quotedText } from './runtime';
import { openUnitDraft } from './UnitStart';
import './units.css';

/** The drafts Live's one read of the cockpit named last, for the Work pane: the rows here and those in Needs you are of one read (MCR-822) */
export const useDrafts = create<{ drafts: DraftWaiting[] }>(() => ({ drafts: [] }));

/** One draft that waits for the operator, the same in both lists. The words are the harness's own but for the session's name and the reference. The button opens the form and nothing else */
export function DraftRow({ draft, onOpen, children }: { draft: DraftWaiting; onOpen?: () => void; children?: ReactNode }) {
  const named = draft.reference.replace(/^jira:/, '');
  return <li className="ck-action" data-draft={draft.id}>
    <div className="ck-action-head"><strong>Start a unit for {named}?</strong><span className="ck-age">{formatAge(draft.at)}</span></div>
    <p className="ck-fact">{quotedText(draft.by)} prepared its work manifest. Read it in the start form and change what you like: nothing starts before you approve it.</p>
    <p className="ck-buttons">
      <Button variant="ghost" size="xs" wrap className="ck-do quiet" aria-label={`Open the form for ${named}`} onClick={() => { onOpen?.(); openUnitDraft(draft.id); }}>Open the form…</Button>
      {children}
    </p>
  </li>;
}

/** Above the Work pane's own way to a start: with memory off too */
export function DraftRows() {
  const drafts = useDrafts(all => all.drafts);
  if (!drafts.length) return null;
  return <ul className="units-drafts" aria-label="Prepared work manifests">{drafts.map(draft => <DraftRow key={draft.id} draft={draft}/>)}</ul>;
}
