import { useIncidentState } from '../utils/incidents';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Button } from '@lambda-house/ui';
import { SESSIONS_MOVED, harnessApi, type UpdateCheck } from '../utils/harness';
import { LAST_VERSION, RUNNER_ASKED, UPDATE_FOUND, UPDATE_LAST, UPDATE_LOOK, asksRunner, buildKey, dueForCheck, notesFor, releaseUrl, startUpdate, updateCommand, whatsNewSince } from '../utils/update';
import { runnerLine } from './Background';
import { getAppVersion, openExternal } from '../utils/tauri';
import { between, history } from '../utils/changelog';
import { useStore } from '../store';
import { UpdateHistory } from './UpdateHistory';

const err = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * The top of the Live list after and before an update (MCR-401; the owner's
 * decisions of 9 Dec 2026). A newer Agent MCR from Homebrew: Update… asks
 * once more, then runs the fixed update line in a terminal here and shows
 * it, so whatever Homebrew asks is answered there. The window stays open:
 * `UpdateRun` starts it again once Homebrew has replaced it (review of the
 * first end-to-end test: a window closed at once left nothing to watch). A runner of another build:
 * asked once per app build through the native restart dialog; Later leaves
 * its line here with the same button.
 */
export default function UpdateBar({ home, ready, onStarted }: { home: string | undefined; ready: boolean; /** The update's terminal, to show it */ onStarted?: (id: string) => void }) {
  const [found, setFound] = useState<UpdateCheck | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [later, setLater] = useState(false);
  const [runner, setRunner] = useState<{ text: string; button: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useIncidentState('updates.apply.failed', '');
  const began = useRef(false);
  // After an update: what changed since the version that last opened this window (`since`, '' for this version's own)
  const welcome = useStore(s => s.liveList.welcome);
  const [updated, setUpdated] = useState<{ running: string; since: string } | null>(null);
  const [notesOpen, setNotesOpen] = useState(false);
  const [offerNotesOpen, setOfferNotesOpen] = useState(false);
  const told = useRef(false);
  useEffect(() => {
    if (told.current) return;
    told.current = true;
    getAppVersion().then(running => {
      if (!running) return;
      const since = whatsNewSince(localStorage.getItem(LAST_VERSION), running, welcome);
      if (since === null) localStorage.setItem(LAST_VERSION, running);
      else setUpdated({ running, since });
    }).catch(() => {});
  }, [welcome]);
  const seen = () => { if (updated) localStorage.setItem(LAST_VERSION, updated.running); setUpdated(null); setNotesOpen(false); };
  const changed = updated ? (updated.since ? between(history, updated.since, updated.running) : history.filter(r => r.version === updated.running)) : [];

  const readRunner = useCallback(async () => {
    const bg = await harnessApi.background();
    const unit = bg.units.find(u => u.name === 'runner');
    setRunner(unit ? runnerLine(unit, bg.sessions, bg.app?.version) : null);
    return bg;
  }, []);

  const restart = useCallback(() => {
    setBusy(true); setError('');
    harnessApi.restartRunner().then(done => {
      if (!done) return;
      window.dispatchEvent(new CustomEvent(SESSIONS_MOVED, { detail: done.moved }));
      return readRunner();
    }).catch(e => setError(err(e))).finally(() => setBusy(false));
  }, [readRunner]);

  useEffect(() => {
    if (!ready || began.current) return;
    began.current = true;
    void Promise.resolve().then(readRunner).then(bg => {
      // Once per build: the native dialog says who continues and who ends
      if (asksRunner(bg, localStorage.getItem(RUNNER_ASKED))) {
        localStorage.setItem(RUNNER_ASKED, buildKey(bg) ?? '');
        restart();
      }
    }).catch(() => {});
    if (dueForCheck(Date.now(), localStorage.getItem(UPDATE_LAST), localStorage.getItem(UPDATE_LOOK))) {
      // Quiet when it fails: About's Check now says why. Only an answer with
      // nothing newer waits a day: a pending update is offered at each open
      Promise.resolve().then(() => harnessApi.updateCheck()).then(found => {
        if (!(found.via === 'brew' && found.newer)) localStorage.setItem(UPDATE_LAST, String(Date.now()));
        setFound(found);
      }).catch(() => {});
    }
  }, [ready, readRunner, restart]);

  useEffect(() => {
    const on = (e: Event) => { setFound((e as CustomEvent<UpdateCheck | null>).detail); setLater(false); setConfirming(false); };
    window.addEventListener(UPDATE_FOUND, on);
    return () => window.removeEventListener(UPDATE_FOUND, on);
  }, []);

  const offer = found?.via === 'brew' && found.newer && !later ? found : null;
  const update = async () => {
    if (!home) { setError('Agent MCR does not know your home folder, where the update runs.'); return; }
    setBusy(true); setError('');
    try {
      if (!offer) return;
      const id = await startUpdate(offer, home);
      setLater(true); setConfirming(false);
      onStarted?.(id);
    } catch (e) { setError(err(e)); }
    finally { setBusy(false); }
  };

  const offerNotes = offer ? notesFor(offer) : [];
  if (!offer && !runner && !error && !(updated && changed.length)) return null;
  return <div className="hs-update-bars">
    {updated && changed.length > 0 && <div className="hs-update" role="status" aria-label="Updated">
      <span>Agent MCR is now {updated.running}. <a href="#" aria-expanded={notesOpen} onClick={e => { e.preventDefault(); setNotesOpen(v => !v); }}>{notesOpen ? 'Hide what changed' : "What's new"}</a></span>
      <span className="hs-update-go"><Button size="sm" onClick={seen}>Dismiss</Button></span>
      {notesOpen && <UpdateHistory releases={changed} running={updated.running} label={`What changed in Agent MCR ${updated.running}`}/>}
    </div>}
    {offer && <div className="hs-update" role="status" aria-label="Update">
      {confirming
        ? <span>Homebrew runs <code>{updateCommand(offer)}</code> in a terminal here; answer it there if it asks. When it has installed the new version, Agent MCR starts again. Sessions keep running.</span>
        : <span>Agent MCR {offer.latest} is out; this is {offer.running}. {offerNotes.length
            ? <a href="#" aria-expanded={offerNotesOpen} onClick={e => { e.preventDefault(); setOfferNotesOpen(v => !v); }}>{offerNotesOpen ? 'Hide what is new' : "What's new"}</a>
            : <a href={releaseUrl(offer.latest)} onClick={e => { e.preventDefault(); void openExternal(releaseUrl(offer.latest)).catch(() => {}); }}>What's new</a>}</span>}
      <span className="hs-update-go">
        {confirming
          ? <><Button variant="primary" size="sm" disabled={busy} onClick={() => void update()}>{busy ? 'Starting…' : 'Update now'}</Button>
              <Button size="sm" disabled={busy} onClick={() => setConfirming(false)}>Cancel</Button></>
          : <><Button variant="primary" size="sm" onClick={() => setConfirming(true)}>Update…</Button>
              <Button size="sm" onClick={() => setLater(true)}>Later</Button></>}
      </span>
      {(offerNotesOpen || confirming) && offerNotes.length > 0 && <UpdateHistory releases={offerNotes} label={`What Agent MCR ${offer.latest} brings`}/>}
    </div>}
    {runner && <div className="hs-update" role="status" aria-label="Runner">
      <span>{runner.text}</span>
      <span className="hs-update-go"><Button size="sm" disabled={busy} onClick={restart}>{runner.button}</Button></span>
    </div>}
    {error && <div className="hs-error" role="alert">{error}</div>}
  </div>;
}
