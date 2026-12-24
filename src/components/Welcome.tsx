import { useIncidentState } from '../utils/incidents';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Button } from '@lambda-house/ui';
import { PLATFORM } from '../utils/platform';
import { AGENTS_CHECKED, harnessApi, laterAnswer, tildePath, type AgentCheck, type HarnessStatus, type LiveListPrefs } from '../utils/harness';
import { openExternal, pickDirectory } from '../utils/tauri';
import { sessionApi } from '../utils/sessions';
import { journal } from '../journal';
import { useStore } from '../store';
import { BackgroundGate } from './Background';
import { primaryInstall } from './AgentInstall';
import { CellsLogo } from './CellsLogo';
import { ChannelBadge } from './ChannelBadge';
import { PresetChoice } from './FeaturesSettings';
import { featuresApi, holdStableUntilAsked, keepEarlierInstall, useFeatures, type Channel } from '../utils/features';
import { useAgents, type AgentInfo } from '../utils/agents';

/** An agent's install guide, opened in the browser on the person's click only */
export function GuideLink({ docs }: { docs: string | null }) {
  if (!docs) return null;
  return <a href={docs} onClick={e => { e.preventDefault(); void openExternal(docs).catch(() => {}); }}>install guide</a>;
}

const err = (e: unknown) => e instanceof Error ? e.message : String(e);

/** The person's background decision as Live knows it: still unknown (null), or the service's own record */
export type Consent = 'new' | 'stopped' | 'allowed' | null;
type Progress = LiveListPrefs['welcome'];

/** The vendors' own install commands (17705 [C1, C2]), to copy when the check gave none (MCR-281: the table is in Rust) */
export const INSTALL = {
  claude: 'curl -fsSL https://claude.ai/install.sh | bash',
  claudeBrew: 'brew install --cask claude-code',
  codex: 'brew install --cask codex',
  qwen: 'brew install qwen-code',
} as const;

/** The vendors' commands above, by agent, for an agent the check gave no command for */
const FALLBACK: Record<string, string> = { claude: INSTALL.claude, codex: INSTALL.codex, qwen: INSTALL.qwen };

/** Names in a sentence: "A, B and C", or with `or` */
export const nameList = (names: string[], join: 'and' | 'or' = 'and') => names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} ${join} ${names[names.length - 1]}`;
/** What an answer the page cannot read counts as: not checked */
const UNCHECKED: AgentCheck = { checked: 'no_answer', shell: '', posix: true, agents: [] };

/**
 * The progress to keep after what Live saw, or undefined to leave it
 * (design: Jira MCR-251 comment 17744 section 2). This build never showed
 * the card: the background question unanswered makes it `shown`, answered
 * before this build makes it `done`, for good. Shown: the first list with
 * any hosted session makes it `done`.
 */
export function nextWelcome(progress: Progress, consent: Consent, sessions: boolean | null): Progress {
  if (progress === undefined) {
    if (consent === 'new') return 'shown';
    if (consent === 'allowed' || consent === 'stopped') return 'done';
    return undefined;
  }
  if (progress === 'shown' && sessions === true) return 'done';
  return undefined;
}

/**
 * What the card shows: the background question while it is unanswered
 * (`consent`), the stopped gate after the person's own stop, and step 2
 * (`start`) after the question was answered from the card, until a first
 * session runs. An install that is not new gets the question only. Between
 * the two, a new install that has not chosen which features to offer
 * (`chosen` false) chooses them (`features`, features.rs).
 */
export function welcomeStep(consent: Consent, progress: Progress, sessions: boolean | null, chosen: boolean | null = true): 'consent' | 'features' | 'start' | 'stopped' | null {
  if (consent === 'stopped') return 'stopped';
  if (consent === 'new') return 'consent';
  if (consent === 'allowed' && progress === 'shown' && chosen === false) return 'features';
  if (consent === 'allowed' && progress === 'shown' && sessions === false) return 'start';
  return null;
}

/**
 * The card's agents found, by id: a program on PATH, or a zsh function. Every
 * agent is checked (MCR-406); a terminal program such as Pi is not the card's
 */
const foundIds = (check: AgentCheck, checked: AgentInfo[]) => check.agents.filter(a => checked.some(c => c.id === a.id) && (a.path || a.function)).map(a => a.id);

/** "On this Mac": what the check found, and only its version numbers */
function OnThisMac({ check, checked }: { check: AgentCheck | null; checked: AgentInfo[] }) {
  if (check?.checked === 'not_here') return null;
  const label = PLATFORM === 'macos' ? 'On this Mac:' : 'On this computer:';
  let line: ReactNode;
  if (!check) line = `looking for ${nameList(checked.map(a => a.label))}…`;
  else if (check.checked === 'timeout') line = 'could not check. Your shell did not answer within 4 seconds.';
  else if (check.checked === 'no_answer') line = 'could not check. Your shell ended without an answer.';
  else line = checked.map(({ id, label: name }, i) => {
    const found = check.agents.find(a => a.id === id);
    const sep = i > 0 ? ' · ' : '';
    // PATH reads the working folder: a miss here says nothing of a project's own (review r7, 3)
    if ((!found || !(found.path || found.function)) && check.byFolder) return <span key={id} className="hs-welcome-unknown" title="Your PATH looks in the project folder: it is checked when a session starts there">{sep}? {name}: per project</span>;
    if (!found || !(found.path || found.function)) return <span key={id} className="hs-welcome-missing">{sep}✗ {name} not found</span>;
    return <span key={id} className="hs-welcome-found" title={found.path ?? 'a zsh function'}>{sep}✓ {name}{found.version ? ` ${found.version}` : ''}</span>;
  });
  return <p className="hs-welcome-here" aria-live="polite"><b>{label}</b> {line}</p>;
}

/**
 * The welcome card (MCR-251 S2) at the top of the Live list, in place of the
 * background gate: what an agent session is, which agents are installed, the
 * background question (asked in a native dialog; this page only opens it),
 * then macOS's notification question, then a folder and a first session.
 * Install for me (MCR-281) runs a command of the fixed table in a terminal
 * pane on the person's click; the others are copied.
 */
export function Welcome({ consent, sessions, status, starting, onAllowed, onFolder, onStart, installing = false, installed = 0, onInstall, onChecked, offered: live }: {
  consent: Consent;
  /** Whether the last list read shows any hosted session; null before the first read */
  sessions: boolean | null;
  status: HarnessStatus | null;
  starting: boolean;
  onAllowed: () => void;
  /** A folder the person chose: it joins the list as with Add project */
  onFolder: (dir: string) => void;
  onStart: (profile: string, dir: string) => void;
  /** An install is being started */
  installing?: boolean;
  /** Counts installs that ended with their agent found: the card checks again */
  installed?: number;
  /** Install for me: an install command's id, run in a terminal of its own */
  onInstall?: (id: string) => void;
  /** A check of the card answered: the start menus ask again which agents are installed (MCR-406 review r2) */
  onChecked?: () => void;
  /** The installed agents Live's menus offer, when its check is sure (an array); otherwise the card's own check decides */
  offered?: string[] | 'any' | null;
}) {
  const progress = useStore(s => s.liveList.welcome);
  const setLiveList = useStore(s => s.setLiveList);
  useEffect(() => {
    const next = nextWelcome(progress, consent, sessions);
    if (next) setLiveList(prefs => ({ ...prefs, welcome: next }));
  }, [progress, consent, sessions, setLiveList]);
  const features = useFeatures(s => s.status);
  useEffect(() => { void useFeatures.getState().refresh(); }, []);
  // Only an install whose card was finished before this window opened can be an earlier one: a card finished
  // now (a first session started from the list) belongs to a new install
  const doneAtStart = useRef(progress === 'done');
  const newInstall = useStore(s => s.liveList.newInstall === true);
  // Kept with the card's own progress before anything else: a card shown while features are unchosen is a new install's
  useEffect(() => {
    if (progress === 'shown' && features && !features.chosen && !newInstall) setLiveList(prefs => ({ ...prefs, newInstall: true }));
  }, [progress, features, newInstall, setLiveList]);
  // An install that finished this card before channels existed keeps what it had (written once)
  useEffect(() => {
    if (features && doneAtStart.current && !newInstall) void keepEarlierInstall(features, 'done').catch(() => {});
  }, [features, newInstall]);
  // A new install holds Stable until the card asks; tried again, also after the card, should the write at Allow have failed
  useEffect(() => {
    if (consent === 'allowed' && (progress === 'shown' || newInstall) && features && !features.chosen && !features.pending) void holdStableUntilAsked(features).catch(() => {});
  }, [consent, progress, newInstall, features]);
  const step = welcomeStep(consent, progress, sessions, features ? features.chosen : null);
  const [preset, setPreset] = useState<Channel>('stable');
  /** The agents the card checks and offers: every agent, never a terminal (MCR-406) */
  const checked = useAgents().filter(a => a.kind === 'agent');
  const names = checked.map(a => a.label);

  const [check, setCheck] = useState<AgentCheck | null>(null);
  const mounted = useRef(true);
  const onCheckedRef = useRef(onChecked);
  onCheckedRef.current = onChecked;
  // Set again on each run: StrictMode's replay ran the cleanup first (review r24, 3)
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  // Check again keeps what the last check said on screen, busy, until the new answer (review 17763 P3.2)
  const [checking, setChecking] = useState(false);
  // Every answer, the card's own or Settings', carries the order of its question: the card keeps the latest asked,
  // whatever order they arrive in (review r21–r23). A failure changes only the answer held when its request began.
  // The highest order taken outlives a failure shown meanwhile, so an older answer never returns after it (review r24, 2)
  const held = useRef<AgentCheck | null>(null);
  const highest = useRef<AgentCheck | null>(null);
  const take = useCallback((next: AgentCheck) => {
    if (!laterAnswer(next, highest.current)) return;
    if (next !== UNCHECKED) highest.current = next;
    held.current = next; setCheck(next);
  }, []);
  const pending = useRef(0);
  const runCheck = useCallback((again = false) => {
    if (again) setChecking(true); else { setCheck(null); held.current = null; }
    const before = held.current;
    pending.current++;
    Promise.resolve().then(() => harnessApi.agentCheck())
      .then(c => { if (mounted.current) { take(c ?? UNCHECKED); onCheckedRef.current?.(); } })
      .catch(() => { if (mounted.current && held.current === before) { setCheck(UNCHECKED); held.current = UNCHECKED; } })
      .finally(() => { if (--pending.current === 0 && mounted.current) setChecking(false); });
  }, [take]);
  // Asked once while the card shows, and again on Check again; never later
  const asked = useRef(false);
  const showing = step === 'consent' || step === 'features' || step === 'start';
  useEffect(() => {
    if (showing && !asked.current) { asked.current = true; runCheck(); }
  }, [showing, runCheck]);
  // An install from here ended with its agent found: check again
  useEffect(() => { if (installed > 0 && asked.current) runCheck(true); }, [installed, runCheck]);
  // A check Settings → Agents completed is the card's answer too, so its starts match Live's menus (review r20, 2)
  useEffect(() => {
    const took = (e: Event) => { const c = (e as CustomEvent<AgentCheck>).detail; if (c?.checked === 'done' && asked.current) take(c); };
    window.addEventListener(AGENTS_CHECKED, took);
    return () => window.removeEventListener(AGENTS_CHECKED, took);
  }, [take]);

  const [error, setError] = useIncidentState('welcome.setup.failed', '');
  const [asking, setAsking] = useState(false);
  // The person allowed in this card just now: the notification line shows in step 2
  const [allowedNow, setAllowedNow] = useState(false);
  const [folder, setFolder] = useState('');
  const [copied, setCopied] = useState('');

  if (step === 'stopped') return <BackgroundGate onAllowed={onAllowed}/>;
  if (!step) return null;

  const allow = () => {
    setAsking(true); setError('');
    harnessApi.allowBackground().then(async ok => {
      if (!ok || !mounted.current) return;
      setAllowedNow(true);
      // Kept before the card moves on, so no first session can come before it; a failure is said, and tried again
      if (progress === 'shown') setLiveList(prefs => ({ ...prefs, newInstall: true }));
      if (progress === 'shown') await holdStableUntilAsked(useFeatures.getState().status).catch(e => setError(err(e)));
      // macOS asks once per app; a later call gets the stored answer
      if (PLATFORM === 'macos') Promise.resolve().then(() => harnessApi.askNotifications()).catch(() => {});
      onAllowed();
    }).catch(e => setError(err(e))).finally(() => { if (mounted.current) setAsking(false); });
  };
  const pick = async () => {
    try { const dir = await pickDirectory(); if (dir) { setFolder(dir); onFolder(dir); } return dir || ''; }
    catch (e) { setError(err(e)); return ''; }
  };
  const copy = (text: string) => {
    harnessApi.copyText(text).then(() => { if (mounted.current) setCopied(text); }).catch(e => setError(err(e)));
  };

  if (step === 'consent') {
    return <div className="hs-gate hs-welcome" role="region" aria-label="Welcome">
      <CellsLogo size={36}/>
      <strong>Run your coding agents here</strong>
      <p>Agent MCR runs {nameList(names)} in terminals of its own. They keep working when you close this window, and the list shows which one waits for you.</p>
      <OnThisMac check={check} checked={checked}/>
      <p>To keep them running, Agent MCR starts two helper processes of its own. They start only when you allow it and stop by themselves ten minutes after your last session ends.{PLATFORM === 'macos' ? ' macOS will show a "Background Items Added" notice for them.' : ''}</p>
      <div className="hs-welcome-go">
        <Button variant="primary" size="sm" className="hs-gate-go" disabled={asking} onClick={allow}>Allow and continue…</Button>
        <small>You can change this later in Settings → Harnesses → Background processes.</small>
      </div>
      {error && <div className="hs-error" role="alert">{error}</div>}
    </div>;
  }

  if (step === 'features') {
    const choose = () => {
      setAsking(true); setError('');
      featuresApi.set({ preset }).catch(e => setError(err(e))).finally(() => { if (mounted.current) setAsking(false); });
    };
    return <div className="hs-gate hs-welcome" role="region" aria-label="Welcome">
      {allowedNow && PLATFORM === 'macos' && <p className="hs-welcome-note" role="status">Next, macOS asks whether Agent MCR may send notifications. It sends one when a session needs you or reports that it finished.</p>}
      <strong>What should Agent MCR offer?</strong>
      <p>Some of Agent MCR is ready for everyone; some is still being checked. Choose how much you want to see. Every agent you have installed is offered either way.</p>
      <PresetChoice value={preset} disabled={asking} onChange={setPreset}/>
      <div className="hs-welcome-go">
        <Button variant="primary" size="sm" className="hs-gate-go" disabled={asking} onClick={choose}>Continue</Button>
        <small>You can change this, and each feature, in Settings → Features.</small>
      </div>
      {error && <div className="hs-error" role="alert">{error}</div>}
    </div>;
  }

  const agents = (status?.profiles ?? []).filter(p => checked.some(a => a.id === p.id));
  const terminal = status?.profiles.find(p => p.id === 'shell');
  // An answer that depends on the folder says nothing of a project's own agents: every one is offered, and the
  // start checks in its folder, as the menus do (review r6, 4)
  const result = check?.checked === 'done' && !check.byFolder ? check : null;
  const found = result ? foundIds(result, checked) : [];
  // Live's own list, when it has one, decides the starts, as it decides its menus: asked again on focus, after an
  // install and after a check in Settings, so the card never offers other agents than the + menu (review r21)
  // 'any': Live asked and could not tell (a PATH that depends on the folder), so its menus offer every agent; the
  // card does the same until its own check says more (review r26, 2)
  const offered = Array.isArray(live) ? live : null;
  const liveAnswered = offered !== null || live === 'any';
  const startable = offered ? agents.filter(p => offered.includes(p.id)) : result ? agents.filter(p => found.includes(p.id)) : agents;
  const unfinished = check?.checked === 'timeout' || check?.checked === 'no_answer';
  const notifications = allowedNow && PLATFORM === 'macos'
    ? <p className="hs-welcome-note" role="status">Next, macOS asks whether Agent MCR may send notifications. It sends one when a session needs you or reports that it finished.</p>
    : null;

  // Nothing found shows the install help. Live's list, when sure, decides it both ways, as it decides the starts: an
  // agent it found shows the starts, and none shows the help, whatever the card's own earlier check said (review r22, 1; r23, 1)
  const none = offered ? !offered.some(id => checked.some(a => a.id === id)) : !found.length;
  // Live's sure empty list shows the help even when the card's own check gave no details (it timed out): the
  // install lines then come from the table the card keeps for that case (review r24, 1)
  if ((result || offered) && none) {
    const shell = result?.shell || 'not POSIX';
    const terminalInstead = async () => { const dir = await pick(); if (dir && terminal) onStart(terminal.id, dir); };
    return <div className="hs-gate hs-welcome" role="region" aria-label="Welcome" aria-busy={checking}>
      {notifications}
      <strong>No {nameList(names, 'or')} found</strong>
      {result?.installs?.length
        ? <>
          <p>Agent MCR runs the coding agents you install. Install for me runs the command shown in a terminal here; or copy one into {PLATFORM === 'windows' ? 'PowerShell' : 'Terminal'}, then click Check again.</p>
          <ul className="hs-welcome-install">
            {checked.map(({ id, label, installDocs }) => {
              const primary = primaryInstall(result, id);
              const others = result.installs!.filter(o => o.agent === id && o.id !== primary?.id);
              if (!primary && !others.length) return <li key={id}>{label}: <GuideLink docs={installDocs}/></li>;
              return <li key={id}>{label}: {primary
                ? <><code>{primary.line}</code> {onInstall && <Button variant="secondary" size="xs" disabled={installing} onClick={() => onInstall(primary.id)}>Install for me</Button>} <Button variant="ghost" size="xs" onClick={() => copy(primary.line)}>{copied === primary.line ? 'Copied' : 'Copy'}</Button></>
                : null}
                {others.map(o => <span key={o.id}> {primary ? 'or ' : ''}<code>{o.line}</code> <Button variant="ghost" size="xs" onClick={() => copy(o.line)}>{copied === o.line ? 'Copied' : 'Copy'}</Button></span>)}
              </li>;
            })}
          </ul>
        </>
        // The commands below are macOS's: with no answer of the check to give another system's own, Windows and
        // Linux get each vendor's guide (review r25, 1; r26, 1)
        : PLATFORM !== 'macos' ? <>
          <p>Agent MCR runs the coding agents you install yourself. Install one with its guide, then click Check again:</p>
          <ul className="hs-welcome-install">
            {checked.map(a => <li key={a.id}>{a.label}: <GuideLink docs={a.installDocs}/></li>)}
          </ul>
        </>
        : <>
          <p>Agent MCR runs the coding agents you install yourself. Install one in Terminal, then click Check again:</p>
          <ul className="hs-welcome-install">
            <li>Claude Code: <code>{INSTALL.claude}</code> <Button variant="ghost" size="xs" onClick={() => copy(INSTALL.claude)}>{copied === INSTALL.claude ? 'Copied' : 'Copy'}</Button> (or <code>{INSTALL.claudeBrew}</code>)</li>
            <li>Codex: <code>{INSTALL.codex}</code> <Button variant="ghost" size="xs" onClick={() => copy(INSTALL.codex)}>{copied === INSTALL.codex ? 'Copied' : 'Copy'}</Button></li>
            <li>Qwen Code: <code>{INSTALL.qwen}</code> <Button variant="ghost" size="xs" onClick={() => copy(INSTALL.qwen)}>{copied === INSTALL.qwen ? 'Copied' : 'Copy'}</Button></li>
            {checked.filter(a => !FALLBACK[a.id]).map(a => <li key={a.id}>{a.label}: <GuideLink docs={a.installDocs}/></li>)}
          </ul>
        </>}
      <p>Using Claude Desktop? It does not add the <code>claude</code> command. Install Claude Code and sign in with the same Claude account.</p>
      {result && !result.posix && <p className="hs-welcome-shell">Your login shell is {shell}. Agent MCR starts agents through zsh, so a PATH set only in {shell}'s configuration is not seen. Add the folder to ~/.zprofile as well.</p>}
      <div className="hs-welcome-go">
        <Button variant="primary" size="sm" disabled={checking} onClick={() => runCheck(true)}>{checking ? 'Checking…' : 'Check again'}</Button>
        {terminal && <Button variant="secondary" size="sm" disabled={starting} onClick={() => void terminalInstead()}>Open a terminal instead…</Button>}
      </div>
      {error && <div className="hs-error" role="alert">{error}</div>}
    </div>;
  }

  return <div className="hs-gate hs-welcome" role="region" aria-label="Welcome">
    {notifications}
    <strong>Start your first session</strong>
    {!folder
      ? <>
        <p>Choose the project folder the agent should work in.</p>
        <Button variant="primary" size="sm" className="hs-gate-go" onClick={() => void pick()}>Choose folder…</Button>
      </>
      : <>
        <p className="hs-welcome-folder"><b title={folder}>{tildePath(folder, status?.home ?? '')}</b> <Button variant="ghost" size="xs" onClick={() => void pick()}>Change…</Button></p>
        {/* Either answer shows the starts: Live's list may come before the card's own check (review r25, 2) */}
        {!check && !liveAnswered && <p>Looking for {nameList(names)}…</p>}
        <div className="hs-welcome-go">
          {(check || liveAnswered) && startable.map((p, i) => <Button key={p.id} variant={i === 0 ? 'primary' : 'secondary'} size="sm" disabled={starting} onClick={() => onStart(p.id, folder)}>Start {p.label}<ChannelBadge channel={status?.agentChannels?.[p.id]}/></Button>)}
          {terminal && <Button variant="secondary" size="sm" disabled={starting} onClick={() => onStart(terminal.id, folder)}>Open a terminal</Button>}
        </div>
        {unfinished && <p>Agent MCR could not check which agents are installed. If the one you start is missing, its terminal says so.</p>}
        <p>The agent asks whether you trust this folder, and the first time asks you to sign in. Answer in its terminal, which opens on the right.</p>
      </>}
    {error && <div className="hs-error" role="alert">{error}</div>}
  </div>;
}

/**
 * Whether the row offering earlier sessions shows (MCR-251 S4, 17705 screen
 * 9): after the first session (the welcome card is done), while the earlier
 * sessions are refused for want of the Sessions grant, and never once this
 * window saw the grant on or the person said Not now.
 */
export function earlierOfferShown(welcome: Progress, offer: LiveListPrefs['earlierOffer'], refused: boolean, granted: boolean): boolean {
  return welcome === 'done' && offer === undefined && refused && !granted;
}

/**
 * The quiet row under the welcome area: the earlier sessions need the
 * Sessions grant, asked in its own native dialog (`enable_sessions`, kept
 * apart from the background consent, MCR-43). It also says when the earlier
 * sessions could not be read for any other reason, instead of an empty list.
 */
export function EarlierOffer({ refused, granted, error }: {
  /** The last read of the earlier sessions failed, and the Sessions grant was off when asked */
  refused: boolean;
  /** The Sessions grant is on, as the journal knows it */
  granted: boolean;
  /** The last read failed while the grant was on (never together with `refused`) */
  error: string;
}) {
  const welcome = useStore(s => s.liveList.welcome);
  const offer = useStore(s => s.liveList.earlierOffer);
  const setLiveList = useStore(s => s.setLiveList);
  // An install that has the grant is never offered it, also after a later revoke
  useEffect(() => {
    if (granted && offer === undefined) setLiveList(prefs => ({ ...prefs, earlierOffer: 'granted' }));
  }, [granted, offer, setLiveList]);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useIncidentState('welcome.earlier.failed', '');
  const grant = async () => {
    setBusy(true); setFailed('');
    try {
      // The same dialog and the same store as the Journal's own button, so every view learns of it; Live reads
      // the earlier sessions again on that change, once
      const on = await sessionApi.enable();
      journal.store.getState().setEnabled(on);
      if (on) setLiveList(prefs => ({ ...prefs, earlierOffer: 'granted' }));
    } catch (e) { setFailed(err(e)); }
    finally { setBusy(false); }
  };
  return <>
    {earlierOfferShown(welcome, offer, refused, granted) && <div className="hs-earlier-offer" role="region" aria-label="Earlier sessions">
      <p>See your earlier Claude Code, Codex and Qwen Code sessions and continue them here.</p>
      <div className="hs-welcome-go">
        <Button variant="secondary" size="xs" disabled={busy} onClick={() => void grant()}>Show earlier sessions…</Button>
        <Button variant="ghost" size="xs" disabled={busy} onClick={() => setLiveList(prefs => ({ ...prefs, earlierOffer: 'dismissed' }))}>Not now</Button>
      </div>
      {failed && <div className="hs-error" role="alert">{failed}</div>}
    </div>}
    {error && <div className="hs-error" role="alert">Earlier sessions could not be read: {error}</div>}
  </>;
}
