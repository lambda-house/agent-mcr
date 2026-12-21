import { useState } from 'react';
import { ChevronsUpDown, Folder, FolderOpen, FolderPlus, History, Plus, RotateCcw, ShieldAlert } from 'lucide-react';
import { AgentMark, runningFor } from '@agent-mcr/host';

/** A past session the empty grid offers to pick up (`Resumable` of the harness). */
export interface PastSession {
  agent: string;
  id: string;
  cwd: string;
  modified: number;
  title?: string;
  gone?: boolean;
}

export interface EmptyGridProps {
  /** Where an agent starts unless the person picks another folder */
  folder: string;
  /** The person's pinned project folders */
  folders: string[];
  profiles: { id: string; label: string }[];
  past: PastSession[];
  /** No folder yet: nothing pinned, nothing ran, nothing to pick up */
  firstRun: boolean;
  consentNeeded: boolean;
  busy: boolean;
  mod: string;
  /** A folder as the person reads it (`~/…`, shortened) */
  folderLabel: (path: string) => string;
  onStart: (profile: string, cwd: string) => void;
  onPickFolder: () => void;
  onAllow: () => void;
  onResume: (past: PastSession) => void;
  onAllPast: () => void;
}

const PICK = '\u0000pick';

/**
 * Simple Mode with no agent: the grid before its first card. The folder's group with a card slot to
 * start in, the other pinned folders as empty groups, past sessions to pick up and one line of keys.
 * Before the first folder, only the folder choice; before the background service is allowed, only that.
 */
export default function EmptyGrid(props: EmptyGridProps) {
  const { folder, folders, profiles, past, firstRun, consentNeeded, busy, mod, folderLabel } = props;
  const [chosen, setChosen] = useState<string | null>(null);
  const cwd = chosen ?? folder;

  if (consentNeeded) {
    return (
      <div className="rex-empty-grid centered">
        <section className="rex-empty-note">
          <h2>
            <ShieldAlert size={15} aria-hidden="true" />
            Allow the background service
          </h2>
          <p>Agents run in a background service so they keep working when this window closes. Nothing starts until you allow it.</p>
          <button type="button" className="rex-primary-btn" onClick={props.onAllow}>
            Allow background service
          </button>
        </section>
      </div>
    );
  }

  if (firstRun) {
    return (
      <div className="rex-empty-grid centered">
        <section className="rex-empty-frame first">
          <FolderPlus size={22} aria-hidden="true" />
          <h2>Choose a project folder</h2>
          <p>Agents start in a folder; its group appears here.</p>
          <button type="button" className="rex-primary-btn" onClick={props.onPickFolder}>
            <FolderOpen size={12} aria-hidden="true" />
            Choose folder…
          </button>
        </section>
      </div>
    );
  }

  const choices = [...new Set([folder, ...folders, ...(chosen ? [chosen] : [])].filter(Boolean))];
  const others = folders.filter((f) => f !== cwd).slice(0, 3);
  const now = Date.now();

  return (
    <div className="rex-empty-grid">
      <div className="rex-empty-groups">
        <section className="rex-empty-group" aria-label={`Start an agent in ${folderLabel(cwd)}`}>
          <span className="rex-empty-group-label">
            <Folder size={11} aria-hidden="true" />
            {folderLabel(cwd)}
          </span>
          <div className="rex-empty-frame">
            <div className="rex-empty-slot">
              <strong>Start an agent here</strong>
              <label className="rex-empty-folder" title={cwd}>
                <Folder size={11} aria-hidden="true" />
                <span>{folderLabel(cwd)}</span>
                <ChevronsUpDown size={10} aria-hidden="true" />
                <select
                  aria-label="Folder"
                  value={cwd}
                  onChange={(e) => (e.target.value === PICK ? props.onPickFolder() : setChosen(e.target.value))}
                >
                  {choices.map((f) => (
                    <option key={f} value={f}>
                      {folderLabel(f)}
                    </option>
                  ))}
                  <option value={PICK}>Choose another folder…</option>
                </select>
              </label>
              <span className="rex-empty-profiles">
                {profiles.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    className="rex-launch-btn"
                    disabled={busy}
                    onClick={() => props.onStart(p.id, cwd)}
                  >
                    <AgentMark profile={p.id} size={13} />
                    <span>{p.id === 'shell' ? 'Terminal' : p.label}</span>
                  </button>
                ))}
              </span>
            </div>
            <small className="rex-empty-hint">The agent's card takes this place.</small>
          </div>
        </section>
        {others.map((f) => (
          <section key={f} className="rex-empty-group small">
            <span className="rex-empty-group-label" title={f}>
              <Folder size={11} aria-hidden="true" />
              {folderLabel(f)}
              <button type="button" className="rex-empty-add" aria-label={`Start an agent in ${folderLabel(f)}`} onClick={() => setChosen(f)}>
                <Plus size={10} aria-hidden="true" />
                Agent
              </button>
            </span>
            <div className="rex-empty-frame" />
          </section>
        ))}
      </div>

      {past.length > 0 && (
        <section className="rex-empty-past" aria-label="Pick up where you left off">
          <span className="rex-empty-past-head">
            <History size={12} aria-hidden="true" />
            <strong>Pick up where you left off</strong>
            <button type="button" className="rex-empty-link" onClick={props.onAllPast}>
              · All past sessions
            </button>
          </span>
          <span className="rex-empty-past-row">
            {past.slice(0, 3).map((r) => (
              <span key={r.id} className="rex-empty-past-card">
                <span className="rex-empty-past-top">
                  <AgentMark profile={r.agent} size={13} />
                  <strong>{r.title || r.agent}</strong>
                  <small>{runningFor(r.modified, now)} ago</small>
                </span>
                <span className="rex-empty-past-foot">
                  <span title={r.cwd}>{folderLabel(r.cwd)}</span>
                  <button type="button" disabled={busy || r.gone} title={r.gone ? 'Its folder is gone' : undefined} onClick={() => props.onResume(r)}>
                    <RotateCcw size={10} aria-hidden="true" />
                    Resume
                  </button>
                </span>
              </span>
            ))}
          </span>
        </section>
      )}

      <footer className="rex-empty-keys">
        <span>
          <kbd>{mod}K</kbd>Control panel
        </span>
        <span>
          <kbd>{mod}T</kbd>New session
        </span>
        <span>
          <kbd>{mod},</kbd>Settings
        </span>
      </footer>
    </div>
  );
}
