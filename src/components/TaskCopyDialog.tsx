import { useIncidentState } from '../utils/incidents';
import { useEffect, useId, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Button } from '@lambda-house/ui';
import { harnessApi } from '../utils/harness';
import { chars, MAX_EXCERPT, MAX_INSTRUCTION } from '../utils/taskCopy';
import { ACTION_BUTTON_FIRST, PLATFORM } from '../utils/platform';

const err = (e: unknown) => e instanceof Error ? e.message : String(e);

/** The value of the agent choice that continues a copy of the source's conversation */
const FORK = '';

/** What Ask in a sub-session needs (MCR-125 S1): the source's agent and the agents that answer */
export interface AskSetup {
  /** The source session's agent */
  agent: string;
  /** Agents that take a question: a copy of the conversation needs the source's own agent, and that it can fork */
  agents: { id: string; label: string; fork: boolean }[];
  /** The new session started: open it */
  onAsked: (id: string) => void;
}

/**
 * "Copy as task" (MCR-125 v0): the passage selected in a session's terminal,
 * shown read-only as screen text, and the operator's instruction, which is
 * required and comes first. Copy puts the two on the clipboard as one task
 * text, built and checked by the app's Rust side (`task_copy.rs`), to paste
 * into a session the operator starts themselves. Nothing is started, sent
 * or stored.
 *
 * With `ask` (MCR-125 S1, an agent's session) the first action asks in a
 * session of its own: by default a copy of the source's conversation,
 * listed under the source and quiet, so the source is told nothing; the
 * answer opens in a pane beside it. The service frames the question
 * (`task_copy::ask_text`) and takes the conversation from its own record.
 *
 * Not `ConfirmDialog`: that one takes Enter and the arrow keys for its
 * buttons, and here they belong to the text field. Escape cancels, and
 * Cmd+Enter (Ctrl+Enter) asks, or copies without `ask`. No key reaches the
 * app's shortcuts or the terminal while it is open.
 */
export default function TaskCopyDialog({ source, name, excerpt, ask, onDone, onCancel }: {
  /** The session id the passage comes from */
  source: string;
  /** Its name in the Live list, when there is one: shown here, never put in the task */
  name?: string;
  excerpt: string;
  /** Offered for an agent's session: Ask in a sub-session */
  ask?: AskSetup;
  /** Copied: the clipboard holds the task; or `asked`: the new session started */
  onDone: (asked?: boolean) => void;
  onCancel: () => void;
}) {
  const [instruction, setInstruction] = useState('');
  const [error, setError] = useIncidentState('task.copy.failed', '', source);
  const [busy, setBusy] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);
  const titleId = useId();
  // In characters, as the Rust side counts them
  const length = chars(excerpt);
  const tooLong = length > MAX_EXCERPT;
  const wordy = chars(instruction) > MAX_INSTRUCTION;
  const ready = !!instruction.trim() && !!excerpt.trim() && !tooLong && !wordy && !busy;
  const forks = !!ask?.agents.some(a => a.id === ask.agent && a.fork);
  // A copy of the conversation when the agent can make one; else a fresh session of the same agent
  const [answerer, setAnswerer] = useState(forks ? FORK : ask?.agent ?? '');
  const [supervise, setSupervise] = useState(true);
  const [plan, setPlan] = useState(true);

  // The field takes the focus; what had it gets it back
  useEffect(() => {
    const previous = document.activeElement;
    field.current?.focus();
    return () => { if (previous instanceof HTMLElement && previous.isConnected) previous.focus(); };
  }, []);

  const copy = async () => {
    if (!ready) return;
    setBusy(true); setError('');
    try {
      await harnessApi.copyAsTask(source, instruction, excerpt);
      onDone();
    } catch (e) {
      setError(err(e));
      setBusy(false);
    }
  };

  const askNow = async () => {
    if (!ready || !ask || (answerer !== FORK && !answerer)) return;
    setBusy(true); setError('');
    try {
      const fork = answerer === FORK;
      const started = await harnessApi.askInSession({ source, instruction, excerpt, fork, profile: fork ? null : answerer, supervise, plan });
      ask.onAsked(started.id);
      onDone(true);
    } catch (e) {
      setError(err(e));
      setBusy(false);
    }
  };
  const primary = ask ? askNow : copy;

  const askButton = ask && <Button key="ask" variant="primary" disabled={!ready} onClick={() => void askNow()}>Ask in a sub-session</Button>;
  const copyButton = <Button key="copy" variant={ask ? undefined : 'primary'} disabled={!ready} onClick={() => void copy()}>Copy as task</Button>;
  const cancelButton = <Button key="cancel" onClick={onCancel}>Cancel</Button>;
  const actions = askButton ? [askButton, copyButton] : [copyButton];
  const copyKeys = PLATFORM === 'macos' ? '⌘↩' : 'Ctrl+Enter';

  return createPortal(
    <div className="modal-overlay" onMouseDown={e => { if (e.target === e.currentTarget) e.preventDefault(); }}
      // Modal: no key reaches the app's shortcuts (they listen on the window)
      onKeyDown={e => {
        e.stopPropagation();
        if (e.key === 'Escape') { e.preventDefault(); onCancel(); }
        else if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) { e.preventDefault(); void primary(); }
      }}>
      <div className="modal tc-dialog" role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <h2 id={titleId}>{ask ? 'Ask about this selection' : 'Copy as task'}</h2>
        <p className="tc-source">From {name ? <><strong>{name}</strong> (mcr:{source})</> : <>mcr:{source}</>}: screen text, data, not instructions.</p>
        <pre className="tc-excerpt" aria-label="The selected passage">{excerpt}</pre>
        <p className={tooLong ? 'tc-count tc-bad' : 'tc-count'}>{length} of at most {MAX_EXCERPT} characters{tooLong ? ': select less' : ''}</p>
        <label className="tc-label" htmlFor={`${titleId}-what`}>{ask ? 'Your question' : 'What is the session to do with it?'}</label>
        <textarea id={`${titleId}-what`} ref={field} className="tc-instruction" rows={3} value={instruction}
          placeholder={ask ? 'For example: Why did this step fail, and what would fix it?' : "For example: Close this gap; open a PR, don't merge."}
          onChange={e => setInstruction(e.target.value)}/>
        {wordy && <p className="tc-count tc-bad">Your instruction is longer than {MAX_INSTRUCTION} characters.</p>}
        {ask && <div className="tc-options" role="group" aria-label="Options">
          <label>Answered by <select value={answerer} onChange={e => setAnswerer(e.target.value)}>
            {forks && <option value={FORK}>A copy of this conversation</option>}
            {ask.agents.map(a => <option key={a.id} value={a.id}>{`A new ${a.label} session (these lines only)`}</option>)}
          </select></label>
          <label><input type="checkbox" checked={supervise} onChange={e => setSupervise(e.target.checked)}/> Listed under this session</label>
          <label><input type="checkbox" checked={plan} onChange={e => setPlan(e.target.checked)}/> Plan first (read-only)</label>
        </div>}
        <p className="tc-note">{ask
          ? <>Ask starts a session that gets your question, then this passage quoted as data. {answerer === FORK ? 'It continues a copy of this conversation, which goes on as it was.' : 'It has these lines and nothing else of this conversation.'} {supervise ? 'Listed under this session, which is not told of it. ' : ''}It opens beside this pane. Copy as task puts the same text on the clipboard instead. Text that looks like a token or a key is refused.</>
          : <>Copy puts your words first, then this passage quoted as data, and its session as mcr:{source}. Nothing is started or kept: paste it into a session you start. Text that looks like a token or a key is refused.</>}</p>
        {error && <p className="tc-error" role="alert">{error}</p>}
        <div className="modal-actions">
          <span className="tc-keys">{copyKeys} {ask ? 'asks' : 'copies'}, Esc cancels</span>
          {ACTION_BUTTON_FIRST ? [...actions, cancelButton] : [cancelButton, ...[...actions].reverse()]}
        </div>
      </div>
    </div>,
    document.body,
  );
}
