import { useIncidentState, useVisibleIncident } from '../utils/incidents';
import { useEffect, useState } from 'react';
import { PLATFORM } from '../utils/platform';
import { SESSIONS_MOVED, harnessApi, type Background, type BackgroundUnit, type ServiceUpdate } from '../utils/harness';
import { Button, keepSame } from '@lambda-house/ui';

const err = (e: unknown) => e instanceof Error ? e.message : String(e);

/**
 * Shown at the top of the Live list after the person stopped the background
 * processes: nothing runs until they allow them again. Allowing is asked in a
 * native dialog; this page only opens it. A first start shows the welcome
 * card instead (`Welcome.tsx`, MCR-251 S2).
 */
export function BackgroundGate({ onAllowed }: { onAllowed: () => void }) {
  const [error, setError] = useIncidentState('settings.background.failed', '');
  const [asking, setAsking] = useState(false);
  const allow = () => {
    setAsking(true);
    harnessApi.allowBackground().then(ok => { if (ok) onAllowed(); }).catch(e => setError(err(e))).finally(() => setAsking(false));
  };
  return <div className="hs-gate" role="region" aria-label="Background processes">
    <strong>Sessions and background processes are stopped</strong>
    <p>Two processes of its own keep your agents working when you close the app: the <b>runner</b> holds their terminals, the <b>harness service</b> tracks sessions and gives agents their tools.</p>
    <p>{PLATFORM === 'windows' ? <>They are ordinary processes of your user that Agent MCR starts itself; nothing is installed in Windows.</> : <>macOS starts them through two files in <code>~/Library/LaunchAgents</code>.</>} They never listen on the network, and exit ten minutes after the last session ends.</p>
    <p>Nothing runs now, and nothing starts until you allow it.</p>
    <Button variant="primary" size="sm" className="hs-gate-go" disabled={asking} onClick={allow}>Start again…</Button>
    {error && <div className="hs-error" role="alert">{error}</div>}
  </div>;
}

const unitLine = (u: BackgroundUnit) => u.running
  ? `pid ${u.pid ?? '?'}${u.version ? ` · ${u.version}` : ''}${u.since ? ` · since ${u.since}` : ''}`
  : 'not running';

const sessionsText = (n: number) => n === 0 ? 'no sessions' : n === 1 ? '1 session' : `${n} sessions`;

/**
 * What the panel says of a runner of another build than the app (MCR-251
 * S3, Jira 17780 section 1, owner's answers 17782): null when it is the
 * app's own. `sessions` is the runner's count of running sessions.
 */
export function runnerLine(runner: BackgroundUnit, sessions: number, appVersion: string | undefined): { text: string; button: string } | null {
  if (!runner.running || !(runner.differs || runner.tooOld)) return null;
  const version = runner.version ?? 'unknown';
  const button = sessions === 0 ? 'Restart now…' : `Restart now (restarts ${sessionsText(sessions)})…`;
  if (runner.tooOld) {
    return { text: `This app cannot show the runner's ${sessionsText(sessions)}: the runner is version ${version}, too old for it. They keep running. Restart it to use sessions here; that ends them.`, button };
  }
  const when = sessions === 0 ? 'it updates within ten minutes' : 'it updates when they end';
  const what = version === appVersion ? `The runner runs an earlier build of ${version}` : `The runner is version ${version}`;
  return { text: `${what} and holds ${sessionsText(sessions)}; ${when}.`, button };
}

/** What the panel says of the app's automatic restart of the harness service. */
export function serviceLine(update: ServiceUpdate | null | undefined): string | null {
  if (!update) return null;
  switch (update.kind) {
    case 'updated': return `Updated to ${update.to} at ${new Date(update.at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })} (it was ${update.from}).`;
    case 'unchanged': return `Agent MCR restarted the harness service once, and it came back as version ${update.version}. Its LaunchAgent file (below) may name another copy of the app.`;
    case 'failed': return `Agent MCR tried to restart the harness service of version ${update.from}: ${update.error}`;
    case 'other_copy': return `The harness service runs from another copy of Agent MCR (${(update.exe ?? 'unknown').replace(/^\/Users\/[^/]+/, '~')}). Quit that copy and stop its background processes first.`;
  }
}

/**
 * What runs in the background, since when and from which files, with the
 * person's off switch. Both actions are confirmed in a native dialog.
 */
export function BackgroundPanel({ onStopped }: { onStopped: () => void }) {
  const [background, setBackground] = useState<Background | null>(null);
  useVisibleIncident('service.restart.failed', background?.serviceUpdate?.kind === 'failed');
  const [error, setError] = useIncidentState('settings.runner.failed', '');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    const load = () => harnessApi.background().then(b => { if (live) setBackground(held => keepSame(held, b)); }).catch(e => { if (live) setError(err(e)); });
    void load();
    const timer = setInterval(() => { if (!document.hidden) void load(); }, 5000);
    return () => { live = false; clearInterval(timer); };
  }, []);
  const restart = () => {
    setBusy(true);
    harnessApi.restartRunner().then(done => {
      if (!done) return;
      // Live's panes follow the resumed sessions to their new ids (MCR-271)
      window.dispatchEvent(new CustomEvent(SESSIONS_MOVED, { detail: done.moved }));
      return harnessApi.background().then(setBackground);
    }).catch(e => setError(err(e))).finally(() => setBusy(false));
  };
  const stop = (uninstall: boolean) => {
    setBusy(true);
    harnessApi.stopBackground(uninstall).then(done => { if (done) onStopped(); }).catch(e => setError(err(e))).finally(() => setBusy(false));
  };
  return <section className="hs-background" aria-label="Background processes">
    <p>These keep sessions running while the app is closed. Quitting the app does not stop them.</p>
    <dl>
      {background?.units.map(u => <div key={u.label}>
        <dt><span className={`hs-dot ${u.running ? 'working' : 'exited'}`} aria-hidden="true"/>{u.name === 'runner' ? 'Runner' : 'Harness service'}</dt>
        <dd>{unitLine(u)}</dd>
        {u.name === 'runner' && background && (line => line && <dd className="hs-background-update">
          {line.text} <Button variant="secondary" size="sm" disabled={busy} onClick={restart}>{line.button}</Button>
        </dd>)(runnerLine(u, background.sessions, background.app?.version))}
        {u.name !== 'runner' && (line => line && <dd className="hs-background-update">{line}</dd>)(serviceLine(background?.serviceUpdate))}
        {u.plist && <dd className="hs-background-file" title={u.plist}>{u.installed ? u.plist.replace(/^\/Users\/[^/]+/, '~') : 'no LaunchAgent file'}</dd>}
      </div>)}
    </dl>
    {error && <div className="hs-error" role="alert">{error}</div>}
    <div className="hs-background-actions">
      <Button variant="secondary" size="sm" disabled={busy} title="End every session and stop both processes. Nothing starts them again until you allow it." onClick={() => stop(false)}>Stop everything…</Button>
      <Button variant="secondary" size="sm" disabled={busy} title={PLATFORM === 'windows' ? 'Stop everything and forget the permission. Session history and settings stay.' : 'Stop everything and remove the two LaunchAgent files. Session history and settings stay.'} onClick={() => stop(true)}>Remove background items…</Button>
    </div>
  </section>;
}
