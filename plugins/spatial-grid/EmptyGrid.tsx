import { useEffect, useRef, useState, type ReactNode } from 'react';
import { ChevronDown, ChevronsUpDown, Folder } from 'lucide-react';
import { Menu, formatAge } from '@lambda-house/ui';
import { AgentMark } from '@agent-mcr/host';
import { usablePast, usualAgent, usualFolder, type PastSession } from './projects';

export interface EmptyGridProps {
  /** The folder the person chose here; without one, the usual folder */
  chosen: string | null;
  /** The person's pinned project folders */
  pinned: string[];
  /** Every folder to choose from, the pinned ones among them */
  folders: string[];
  /** Where an agent starts when neither a pinned folder nor a past session tells */
  fallback: string;
  /** What can be started here: the installed agents and the terminal */
  profiles: { id: string; label: string }[];
  /** Not known yet which agents are installed: nothing starts */
  looking: boolean;
  past: PastSession[];
  /** No folder yet: nothing pinned, nothing ran, nothing to pick up */
  firstRun: boolean;
  consentNeeded: boolean;
  busy: boolean;
  /** Nothing lies over the screen: it may take the focus */
  active: boolean;
  /** A folder as the person reads it (`~/…`), whole and shortened */
  fullFolder: (path: string) => string;
  shortFolder: (path: string) => string;
  onStart: (profile: string, cwd: string) => void;
  onChooseFolder: (path: string) => void;
  onPickFolder: () => void;
  onAllow: () => void;
  onResume: (past: PastSession) => void;
  onAllPast: () => void;
}

/** The folder list's last entry; folders are absolute paths, so none is called this */
const PICK = 'pick';
const profileName = (p: { id: string; label: string }) => (p.id === 'shell' ? 'Terminal' : p.label);

/**
 * Spatial Grid Mode with no agent: one card with one main action. Before the background service is allowed
 * that is allowing it, before the first folder choosing one, and then starting the usual agent in the
 * usual folder. The other agents and folders are one step away in their menus.
 */
export default function EmptyGrid(props: EmptyGridProps) {
  const { pinned, profiles, looking, past, firstRun, consentNeeded, busy, active, fullFolder, shortFolder } = props;
  const mainRef = useRef<HTMLButtonElement>(null);
  const othersRef = useRef<HTMLButtonElement>(null);
  const [menuAt, setMenuAt] = useState<{ top: number; right: number } | null>(null);

  // The main action takes the focus when nothing else has it. Never the consent: a stray Enter must
  // not allow the background service.
  useEffect(() => {
    if (!active || busy || consentNeeded) return;
    if (!document.activeElement || document.activeElement === document.body) mainRef.current?.focus({ preventScroll: true });
  }, [active, busy, looking, consentNeeded, firstRun]);

  // The menu stands beside the card: inside, the card's entrance transform would misplace it
  const card = (title: string, children: ReactNode, menu?: ReactNode) => (
    <div className="sg-empty-grid">
      <section className="sg-empty-card" aria-label={title}>
        <h2>{title}</h2>
        {children}
      </section>
      {menu}
    </div>
  );

  if (consentNeeded) {
    return card(
      'Allow the background service',
      <>
        <p>Agents run in a background service so they keep working when this window closes. Nothing starts until you allow it.</p>
        <button type="button" className="sg-primary-btn" onClick={props.onAllow}>
          Allow background service
        </button>
      </>,
    );
  }

  if (firstRun) {
    return card(
      'No project folder yet',
      <>
        <p>An agent works inside one folder. Choose the folder of your project.</p>
        <button ref={mainRef} type="button" className="sg-primary-btn" onClick={props.onPickFolder}>
          Choose folder…
        </button>
      </>,
    );
  }

  const cwd = props.chosen ?? usualFolder(pinned, past, props.fallback);
  const folders = props.folders.includes(cwd) ? props.folders : [cwd, ...props.folders];
  const usual = usualAgent(profiles, past, cwd);
  const others = profiles.filter((p) => p.id !== usual.id);
  // One whose folder or agent is gone cannot be resumed: it stays in All past sessions
  const recent = past.filter((r) => usablePast(r) && profiles.some((p) => p.id === r.agent)).slice(0, 3);

  return card(
    'No agents running',
    <>
      {!looking && usual.id === 'shell' && (
        <p>No agent was found on your PATH. Settings → Agents shows what it found, and the install guides.</p>
      )}
      <div className="sg-empty-start">
        <label className="sg-empty-folder" title={fullFolder(cwd)}>
          <Folder size={14} aria-hidden="true" />
          <span>{shortFolder(cwd)}</span>
          <ChevronsUpDown size={12} aria-hidden="true" />
          <select
            aria-label="Folder"
            value={cwd}
            disabled={busy}
            onChange={(e) => (e.target.value === PICK ? props.onPickFolder() : props.onChooseFolder(e.target.value))}
          >
            {folders.map((f) => (
              <option key={f} value={f}>
                {fullFolder(f)}
              </option>
            ))}
            <option value={PICK}>Choose another folder…</option>
          </select>
        </label>
        <div className="sg-empty-split">
          <button
            ref={mainRef}
            type="button"
            className="sg-primary-btn"
            disabled={busy || looking}
            onClick={() => props.onStart(usual.id, cwd)}
          >
            {busy ? 'Starting…' : looking ? 'Looking for agents…' : `Start ${profileName(usual)}`}
          </button>
          {others.length > 0 && (
            <button
              ref={othersRef}
              type="button"
              className="sg-primary-btn sg-empty-others"
              aria-label="Start another agent"
              title="Start another agent"
              aria-haspopup="menu"
              aria-expanded={!!menuAt}
              disabled={busy || looking}
              onClick={(e) => {
                const box = e.currentTarget.getBoundingClientRect();
                setMenuAt(menuAt ? null : { top: box.bottom + 4, right: window.innerWidth - box.right });
              }}
            >
              <ChevronDown size={14} aria-hidden="true" />
            </button>
          )}
        </div>
      </div>

      {past.length > 0 && (
        <div className="sg-empty-past">
          <div className="sg-empty-past-head">
            <h3>Resume</h3>
            <button type="button" className="sg-empty-link" onClick={props.onAllPast}>
              All past sessions
            </button>
          </div>
          {recent.map((r) => {
            const title = r.title || profiles.find((p) => p.id === r.agent)?.label || r.agent;
            const age = formatAge(r.modified);
            return (
              <button
                key={r.id}
                type="button"
                className="sg-empty-past-row"
                aria-label={`Resume ${title}, ${shortFolder(r.cwd)}, ${age}`}
                title={`${title}\n${fullFolder(r.cwd)}`}
                disabled={busy || looking}
                onClick={() => props.onResume(r)}
              >
                <AgentMark profile={r.agent} size={14} />
                <span>
                  <strong>{title}</strong>
                  <small>
                    <span>{shortFolder(r.cwd)}</span> · {age}
                  </small>
                </span>
              </button>
            );
          })}
        </div>
      )}
    </>,
    menuAt && (
      <Menu
        label="Start another agent"
        at={menuAt}
        anchorRef={othersRef}
        onClose={() => setMenuAt(null)}
        items={others.map((p) => ({
          key: p.id,
          label: profileName(p),
          icon: <AgentMark profile={p.id} size={14} />,
          onSelect: () => props.onStart(p.id, cwd),
        }))}
      />
    ),
  );
}
