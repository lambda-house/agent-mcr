import { useIncidentState } from '../utils/incidents';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Button } from '@lambda-house/ui';
import { PLATFORM } from '../utils/platform';
import { harnessApi, type AgentCheck, type AgentFound, type Hosted, type InstallOffer, type Resumable } from '../utils/harness';
import { openExternal } from '../utils/tauri';
import { agentInfo, agentLabel, agentProgram, isCheckedProgram } from '../utils/agents';

// MCR-281: a session of an agent program (Claude Code, Codex, Qwen Code, Antigravity, OpenCode, Pi) whose program is missing. The
// panel says so, offers the install command of the fixed table in Rust
// (`agent_install.rs`) to run in a terminal pane on the person's click, the
// commands to copy and the vendor's guide, Check again, and the line that
// puts an installed agent's folder on PATH. It never edits a shell profile.

// The agents the check knows, their names and programs: `agents[]` from the backend (MCR-406)
export { agentProgram } from '../utils/agents';
const NEEDS: Record<string, string> = { brew: 'Homebrew', npm: 'Node.js (npm)', curl: 'curl' };
/** Read at each render, so a test can say which system it is */
const windows = () => PLATFORM === 'windows';

const err = (e: unknown) => e instanceof Error ? e.message : String(e);

/**
 * The agent a start would run, for the check before it (MCR-281): the
 * resumed conversation's, the built-in profile's, or an agent profile's
 * adapter. Null for a terminal and for any other harness.
 */
export function agentToCheck(profile: string, resume: string, agentProfiles: { id: string; adapter: string }[], resumable: Resumable[]): string | null {
  const agent = resume
    ? resumable.find(r => r.id === resume)?.agent
    : isCheckedProgram(profile) ? profile : agentProfiles.find(p => p.id === profile)?.adapter;
  return agent && isCheckedProgram(agent) ? agent : null;
}

/** The agent an install command installs, by its id (`claude-native`) */
export const installAgent = (id: string) => id.split('-')[0];

/** What a session's line would find of `agent` */
export const foundOf = (check: AgentCheck | null, agent: string): AgentFound | undefined => check?.agents.find(a => a.id === agent);
const here = (found: AgentFound | undefined) => !!found && (!!found.path || found.function);

/** The command Install for me runs: the first of the agent's that runs and whose needs are on PATH */
export function primaryInstall(check: AgentCheck | null, agent: string): InstallOffer | undefined {
  return check?.checked === 'done' ? check.installs?.find(o => o.agent === agent && o.runs && o.ready) : undefined;
}

/** What Install for me needs first, when none of the agent's commands can run */
function needsFirst(check: AgentCheck | null, agent: string): string {
  const needs = [...new Set((check?.installs ?? []).filter(o => o.agent === agent && o.runs && o.needs).map(o => NEEDS[o.needs!] ?? o.needs!))];
  return needs.length ? `Install for me needs ${needs.join(' or ')} first.` : '';
}

/** A line to copy, with its Copy button */
function Copyable({ text, copied, onCopy }: { text: string; copied: string; onCopy: (text: string) => void }) {
  return <span className="hs-install-line"><code>{text}</code> <Button variant="ghost" size="xs" onClick={() => onCopy(text)}>{copied === text ? 'Copied' : 'Copy'}</Button></span>;
}

/** Installed in a known place that PATH misses: the line to add, shown and copied, never written */
function PathHint({ agent, found, profile, copied, onCopy }: { agent: string; found: AgentFound; profile: string; copied: string; onCopy: (text: string) => void }) {
  const at = found.elsewhere;
  if (!at) return null;
  const name = agentLabel(agent);
  return <div className="hs-install-path">
    {windows()
      ? <p>{name} is installed at <code>{at.path}</code>, but its folder is not on your PATH. Run this in PowerShell to add it to your user PATH:</p>
      : <p>{name} is installed at <code>{at.path}</code>, but your login shell's PATH does not include its folder. Add this line to <code>{profile || '~/.zshrc'}</code>, then click Check again:</p>}
    <Copyable text={at.line} copied={copied} onCopy={onCopy}/>
    {windows()
      ? <p>Windows gives the new PATH only to programs started after the change, and Agent MCR and its background processes started before it. Stop the background processes in Settings → Harnesses → Background processes, quit Agent MCR and open it again, then start the session.</p>
      : <p>Agent MCR does not change your shell profile.</p>}
  </div>;
}

/**
 * Copy and Check again, kept on screen while a new answer comes. With an
 * agent and its session's folder, Check again asks as the start does, in
 * that folder; without, as the welcome card does. The panel's question is
 * always a fresh one: an answer kept from before the program went would say
 * that it is installed (MCR-320 review r2, 2)
 */
function useCheck(initial: AgentCheck | null, agent = '', cwd = '') {
  const [check, setCheck] = useState<AgentCheck | null>(initial);
  const [checking, setChecking] = useState(false);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const [error, setError] = useIncidentState('agents.install.failed', '');
  const run = useCallback(() => {
    setChecking(true); setError('');
    Promise.resolve().then(() => agent && cwd ? harnessApi.agentReady(agent, cwd, true).then(r => r?.check) : harnessApi.agentCheck())
      .then(c => { if (mounted.current && c) setCheck(c); })
      .catch(e => { if (mounted.current) setError(err(e)); })
      .finally(() => { if (mounted.current) setChecking(false); });
  }, [agent, cwd]);
  const [copied, setCopied] = useState('');
  const copy = useCallback((text: string) => {
    harnessApi.copyText(text).then(() => { if (mounted.current) setCopied(text); }).catch(e => { if (mounted.current) setError(err(e)); });
  }, []);
  return { check, checking, run, error, setError, copied, copy };
}

/**
 * The install panel: what is missing and why the session did not start,
 * Install for me (the exact command shown, run only on the click), the
 * commands to copy with the vendor's guide, the PATH line when it is
 * installed elsewhere, and Check again. Found again, it offers the start.
 */
export function AgentInstall({ agent, why, code, folder, cwd, initial, installing, problem, onInstall, onStart, onStartAnyway, onClose }: {
  agent: string;
  /** Before a start (`before`), or after a session ended at once with "not found" (`ended`) */
  why: 'before' | 'ended';
  /** The exit code of an `ended` session: 127, or cmd.exe's 9009 */
  code?: number | null;
  /** The folder it was to start in, as shown */
  folder?: string;
  /** That folder's path: Check again looks there, as the start does */
  cwd?: string;
  /** The answer the start rested on; without one the panel asks */
  initial?: AgentCheck | null;
  /** An install is being started */
  installing?: boolean;
  /** Why the install asked here did not start */
  problem?: string;
  onInstall: (id: string) => void;
  /** Starts the session it was asked for; shown once the agent is found */
  onStart?: () => void;
  /**
   * Starts it as asked without the check (review 17904 P2-1): a PATH this
   * check does not see can still find the agent; if not, it ends at once
   */
  onStartAnyway?: () => void;
  onClose?: () => void;
}) {
  const { check, checking, run, error, copied, copy } = useCheck(initial ?? null, agent, cwd);
  // Without an answer to show, the panel asks once
  const asked = useRef(false);
  useEffect(() => { if (!initial && !asked.current) { asked.current = true; run(); } }, [initial, run]);
  const name = agentLabel(agent);
  const found = foundOf(check, agent);
  const ok = check?.checked === 'done' && here(found);
  const primary = primaryInstall(check, agent);
  const offers = (check?.installs ?? []).filter(o => o.agent === agent);
  // An agent with no line Agent MCR offers (Pi, OpenCode) still links its maker's guide (MCR-406)
  const docs = offers[0]?.docs ?? agentInfo(agent)?.installDocs ?? undefined;
  const command = <code>{agentProgram(agent)}</code>;
  const title = ok ? `${name} is installed` : found?.elsewhere ? `${name} is not on your PATH` : `${name} is not installed`;
  const where = folder ? <> in <b title={folder}>{folder}</b></> : null;
  const exit = code ?? 127;
  const finder = windows() ? 'Windows' : 'your login shell';
  return <div className="hs-install" role="region" aria-label={`Install ${name}`} aria-busy={checking}>
    <strong>{title}</strong>
    {ok
      ? why === 'ended'
        // Found, and still "not found": some other command was missing (review 17904 P3-4)
        ? <p>{name}{found?.version ? ` ${found.version}` : ''} was found, but the session ended at once with exit {exit}: a command was not found, possibly one {name} needs (for example <code>node</code> for an npm install). The terminal below shows which.</p>
        : <p>{name}{found?.version ? ` ${found.version}` : ''} was found. {onStart ? 'Start it now; the first time it asks you to sign in.' : ''}</p>
      : why === 'before'
        ? <p>Agent MCR did not start {name}{where}: {finder} does not find the {command} command there.</p>
        : <p>The session ended at once with exit {exit}: a command was not found, most likely {command}, which {finder} does not find either. The terminal below shows which command it was.</p>}
    {!ok && check && check.checked !== 'done' && <p>Agent MCR could not check which agents are installed{check.checked === 'timeout' ? ': your shell did not answer within 4 seconds' : ''}.</p>}
    {!ok && found && <PathHint agent={agent} found={found} profile={check?.profile ?? ''} copied={copied} onCopy={copy}/>}
    {!ok && <>
      <h4>Install for me</h4>
      {primary
        ? <>
          <p>Agent MCR runs this command in a terminal here, where you can watch it and stop it:</p>
          <p><code className="hs-install-run">{primary.line}</code></p>
          <div className="hs-welcome-go"><Button variant="primary" size="sm" disabled={installing} onClick={() => onInstall(primary.id)}>{installing ? 'Starting…' : 'Install for me'}</Button></div>
        </>
        : <p>{needsFirst(check, agent) || 'There is no install command Agent MCR can run here.'} You can still install it yourself.</p>}
      <h4>Do it yourself</h4>
      {offers.length > 0 && <ul className="hs-welcome-install">
        {offers.map(o => <li key={o.id}><Copyable text={o.line} copied={copied} onCopy={copy}/>{o.note ? ` ${o.note}` : ''}{!o.ready && o.needs ? ` Needs ${NEEDS[o.needs] ?? o.needs}.` : ''}</li>)}
      </ul>}
      {/* No command to give (OpenCode, Pi): the guide is the way (review r30, 2) */}
      <p>{offers.length > 0 ? `Run one in ${windows() ? 'PowerShell' : 'Terminal'}, then click Check again.` : 'Install it with its install guide, then click Check again.'}{windows() ? ' Windows gives a changed PATH only to programs started after the change, and Agent MCR and its background processes started before it: if Check again still does not find it, stop the background processes in Settings → Harnesses → Background processes, quit Agent MCR and open it again.' : ''}{docs ? (offers.length > 0
        ? <> The <a href={docs} onClick={e => { e.preventDefault(); void openExternal(docs).catch(() => {}); }}>install guide</a> has more ways.</>
        : <> <a href={docs} onClick={e => { e.preventDefault(); void openExternal(docs).catch(() => {}); }}>Open the install guide</a>.</>) : null}</p>
    </>}
    {!ok && onStartAnyway && <p className="hs-install-anyway">Installed in a way this check does not see, such as a version manager? Start anyway starts {name} as asked. If it is missing, the session ends at once and says so.</p>}
    <div className="hs-welcome-go">
      {ok && onStart && <Button variant="primary" size="sm" onClick={onStart}>Start {name} here</Button>}
      <Button variant="secondary" size="sm" disabled={checking} onClick={run}>{checking ? 'Checking…' : 'Check again'}</Button>
      {!ok && onStartAnyway && <Button variant="ghost" size="sm" onClick={onStartAnyway}>Start anyway</Button>}
      {onClose && <Button variant="ghost" size="sm" onClick={onClose}>Close</Button>}
    </div>
    {error && <div className="hs-error" role="alert">{error}</div>}
    {problem && <div className="hs-error" role="alert">{problem}</div>}
  </div>;
}

/**
 * Above an install's own terminal: what it installs, then, when it ended
 * with 0, a fresh check and the start it was for; otherwise its exit code.
 */
export function InstallRun({ session, onStart, onInstalled }: {
  session: Hosted;
  /** Starts the session the install was for; none when it was for no folder */
  onStart?: () => void;
  /** The install ended with 0 and the check found the agent */
  onInstalled?: () => void;
}) {
  const agent = installAgent(session.meta.install ?? '');
  const name = agentLabel(agent);
  const { check, checking, run, error, copied, copy } = useCheck(null);
  const exit = session.exit;
  const succeeded = !!exit && exit.code === 0 && !exit.signal;
  // Asked once when the install ended with 0
  const asked = useRef(false);
  useEffect(() => { if (succeeded && !asked.current) { asked.current = true; run(); } }, [succeeded, run]);
  const found = foundOf(check, agent);
  const ok = check?.checked === 'done' && here(found);
  const told = useRef(false);
  useEffect(() => { if (ok && !told.current) { told.current = true; onInstalled?.(); } }, [ok, onInstalled]);
  let line: React.ReactNode;
  if (!exit) line = <>Installing {name}. Its output is below; Ctrl-C there stops it.</>;
  else if (!succeeded) line = <>The install ended {exit.signal ? `with ${exit.signal}` : `with code ${exit.code}`}. The terminal below shows why.</>;
  else if (!check || (checking && !ok)) line = <>The install finished. Looking for {name}…</>;
  else if (ok) line = <>{name}{found?.version ? ` ${found.version}` : ''} is installed.{onStart ? ' The first time it starts it asks you to sign in.' : ''}</>;
  else line = <>The install finished, but {windows() ? 'Windows' : 'your login shell'} does not find the <code>{agentProgram(agent)}</code> command yet.</>;
  return <div className="hs-install hs-install-run-strip" role="status" aria-label={`Install ${name}`}>
    <p>{line}</p>
    {succeeded && !ok && found && <PathHint agent={agent} found={found} profile={check?.profile ?? ''} copied={copied} onCopy={copy}/>}
    {exit && <div className="hs-welcome-go">
      {ok && onStart && <Button variant="primary" size="sm" onClick={onStart}>Start {name} here</Button>}
      {!ok && <Button variant="secondary" size="sm" disabled={checking} onClick={run}>{checking ? 'Checking…' : 'Check again'}</Button>}
    </div>}
    {error && <div className="hs-error" role="alert">{error}</div>}
  </div>;
}
