import { useIncidentState, useVisibleIncident } from '../utils/incidents';
import { useState } from 'react';
import { Notice, SettingRow } from '@lambda-house/ui';
import { canUnlockStore, MEMORY_ADDRESS_EXAMPLE, memoryAddressOk, memoryStateLine, secretStoreName, vaultApi, type MemoryStatus } from '../utils/harness';
import { PLATFORM } from '../utils/platform';
import { connectMemory, disconnectMemory, switchMemory, useMemoryStatus } from '../memoryConnection';
import '../styles/harness.css';
import { ChannelBadge } from './ChannelBadge';

/** What the name field says of the name: the memory service cleans it, so it is not repeated here. */
export const NAME_HINT = 'Registered as “Agent MCR (your name)”. The memory service records it as the author of what your agents write and the holder of the work they claim. It is a label you choose, not a proof of who you are.';

/** What the address field says of the address (MCR-246), and what it says of one it cannot take */
export const ADDRESS_HINT = 'The MCP address your memory service gives you. Agent MCR signs in there in your browser.';
export const ADDRESS_BAD = `Enter an https address, such as ${MEMORY_ADDRESS_EXAMPLE}.`;
/** A service of an earlier build has an address built in and takes none */
export const EARLIER_SERVICE = 'The background service is of an earlier build and does not take a memory address. It takes one after it restarts.';

/** The person's part of the client name, while it can be chosen: only a service that suggests one takes it (MCR-196). */
export function useNameField(status: MemoryStatus | null) {
  const [edited, setEdited] = useState<string | null>(null);
  const asked = status?.suggestedName !== undefined;
  const value = edited ?? status?.suggestedName ?? '';
  return { asked, value, set: setEdited, chosen: asked ? value : undefined };
}

/**
 * The memory service's address the person enters (MCR-246): it starts with the
 * one entered before, and none on a fresh install. `ok`: the service would take
 * it; `wrong`: there is text that it would not take.
 */
export function useAddressField(status: MemoryStatus | null) {
  const [edited, setEdited] = useState<string | null>(null);
  const value = edited ?? status?.address ?? '';
  const chosen = value.trim();
  const ok = memoryAddressOk(chosen);
  return { value, set: setEdited, chosen, ok, wrong: chosen !== '' && !ok };
}

/** Settings: the memory server's connection (D16), a preview the person turns on (MCR-246). Connecting, disconnecting and turning it off while signed in ask in a native dialog. */
export default function MemoryConnection() {
  const { status, busy, error } = useMemoryStatus({ look: true });
  const name = useNameField(status);
  const address = useAddressField(status);
  const [unlocking, setUnlocking] = useState(false);
  const [unlockError, setUnlockError] = useIncidentState('memory.unlock.failed', '');
  /** The problem the keyring was unlocked for: a later one offers the unlock again */
  const [unlockedFor, setUnlockedFor] = useState<number | null>(null);
  // The keyring asks for its password itself; the problem stays until a call reads the sign-in again
  const unlock = async (problemAt: number) => {
    setUnlocking(true); setUnlockError('');
    try { await vaultApi.unlock(); setUnlockedFor(problemAt); }
    catch (e) { setUnlockError(String(e)); }
    finally { setUnlocking(false); }
  };

  // A service of an earlier build says nothing of a switch: it has an address built in (MCR-246)
  const earlier = !!status && status.on === undefined;
  const on = status?.on === true;
  useVisibleIncident('memory.status.failed', (on || earlier) && !!status?.problem);
  const off = !status || status.state === 'disconnected' || status.state === 'signed_out';
  const connecting = status?.state === 'connecting';
  const connected = status?.state === 'connected';
  // The address is the sign-in's while there is one under way or kept; else the person's to change
  const fixed = connected || connecting;
  const locked = canUnlockStore(PLATFORM) && status?.problem?.kind === 'vault_unavailable' ? status.problem : null;
  const unlocked = !!locked && locked.at === unlockedFor;
  const waiting = busy || unlocking;
  const shownError = error || unlockError;
  return <div className="settings-section">
    <div className="settings-section-head">
      <h3>Memory for agents <ChannelBadge channel="alpha"/></h3>
      <p className="settings-section-description">One shared memory for every agent session Agent MCR starts, kept by a memory service you choose. While this is off, sessions get no memory server and Agent MCR connects to nothing. You sign in once; the sign-in stays in {secretStoreName(PLATFORM)} and Agent MCR gives it to no agent.</p>
      <p className="settings-section-description">While it is on, sessions that get the memory server use the shared memory, and the notes Claude Code, Codex and Qwen Code keep for themselves are paused in them. If you set Qwen Code’s own memory settings yourself, yours win.</p>
    </div>
    {shownError && <p role="alert">{shownError}</p>}
    {earlier && <Notice tone="warn" title="Earlier background service">{EARLIER_SERVICE}</Notice>}
    {status && <div className="settings-card">
      <SettingRow label="Use memory" description={on ? 'On: new and restarted sessions get the memory server.' : 'Off: sessions get no memory server.'} control={
        <label className="settings-toggle">
          <input type="checkbox" aria-label="Use memory" checked={on} disabled={earlier || waiting} onChange={e => void switchMemory(e.target.checked)}/>
          <span className="settings-toggle-slider"/>
        </label>
      }/>
      {(on || earlier) && <>
        {on && <SettingRow label="Memory service address" description={fixed
          ? `${status.endpoint || status.address || ''}. To use another address, disconnect first.`
          : address.wrong ? <span role="status">{ADDRESS_BAD}</span> : ADDRESS_HINT} control={
          <input type="url" className="hs-memory-address" aria-label="Memory service address" placeholder={MEMORY_ADDRESS_EXAMPLE} spellCheck={false} autoComplete="off"
            value={fixed ? status.endpoint || status.address || '' : address.value} readOnly={fixed} disabled={waiting} onChange={e => address.set(e.target.value)}/>
        }/>}
        <SettingRow label="Connection" description={unlocked ? <span role="status">{memoryStateLine(status, true)}</span> : memoryStateLine(status)} control={
          off
            ? <button type="button" disabled={waiting || earlier || !address.ok} onClick={() => void connectMemory(name.chosen, address.chosen)}>{status.state === 'signed_out' ? 'Sign in again…' : 'Connect…'}</button>
            : <button type="button" disabled={waiting} onClick={() => void disconnectMemory()}>{connecting ? 'Cancel sign-in' : 'Disconnect…'}</button>
        }/>
        {on && off && name.asked && <SettingRow label="Your name there" description={NAME_HINT} control={
          <input type="text" className="hs-memory-name" aria-label="Your name on the memory service" maxLength={40} value={name.value} disabled={waiting} onChange={e => name.set(e.target.value)}/>
        }/>}
        {connected && status.clientName && <SettingRow label="Name on the memory service" description={status.clientName === 'Agent MCR'
          ? 'Agent MCR, the name of a connection made before names were asked. Disconnect and connect again to register under a name of your own.'
          : `${status.clientName}: the author of what your agents write there. Disconnect and connect again to change it.`} control={null}/>}
        {status.problem && <SettingRow label="Last problem" description={`${status.problem.text} (${new Date(status.problem.at).toLocaleString()})`} control={
          locked && !unlocked ? <button type="button" disabled={waiting} onClick={() => void unlock(locked.at)}>Unlock keyring…</button> : null
        }/>}
      </>}
    </div>}
    {connected && status.defaultMemoryMissing && <Notice tone="warn" title="No default memory">
      The organisation has no memory class {status.defaultMemory} that this sign-in reaches. Agents&apos; calls that name no memory are refused; calls that name another memory work. Someone who manages the memory service can create {status.defaultMemory} there. Agent MCR looks again when this page is opened.
    </Notice>}
  </div>;
}
