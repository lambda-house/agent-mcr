import { Button } from '@lambda-house/ui';
import { useStore } from '../store';
import { connectMemory, disconnectMemory, useMemoryStatus } from '../memoryConnection';
import { ADDRESS_BAD, ADDRESS_HINT, NAME_HINT, useAddressField, useNameField } from './MemoryConnection';
import { MEMORY_ADDRESS_EXAMPLE, type MemoryStatus } from '../utils/harness';
import { ChannelBadge } from './ChannelBadge';

/**
 * Whether the card speaks: to a person who signed in before and whose sign-in
 * lapsed (`signed_out`), or who is signing in now (`connecting`, started in
 * Settings). A memory that is not connected is offered only while memory is
 * turned on (MCR-246: a preview, off on a fresh install, turned on in Settings).
 */
export function memoryCardShown(state: MemoryStatus['state'], memoryOn: boolean): boolean {
  return state === 'signed_out' || state === 'connecting' || (memoryOn && state === 'disconnected');
}

/**
 * "Connect memory" at the top of the Live list (MCR-196), while memory is
 * turned on and not connected and the person has not said "Not now". It
 * shares the status and the poll with Settings, and asks for the memory
 * service's address (MCR-246) and the name the client registers under, as
 * Settings does: only a service that suggests one takes a name. Signing in
 * asks in a native dialog first, as in Settings.
 */
export function MemoryCard() {
  const { status, busy, error } = useMemoryStatus();
  const dismissed = useStore(s => s.liveList.memoryCardDismissed);
  const setLiveList = useStore(s => s.setLiveList);
  const name = useNameField(status);
  const address = useAddressField(status);
  // Nothing while the service cannot be asked, memory is not offered (connected, or a preview not turned on), or after "Not now"
  if (!status || !memoryCardShown(status.state, status.on === true) || dismissed) return null;
  const connecting = status.state === 'connecting';
  const signedOut = status.state === 'signed_out';
  return <div className="hs-gate hs-memory-card" role="region" aria-label="Memory">
    <strong>{signedOut ? 'Sign in to memory again' : 'Connect memory'} <ChannelBadge channel="alpha"/></strong>
    <p>{signedOut
      ? 'The sign-in to the memory your agents share is no longer valid. Until you sign in again, sessions are told that memory is not available.'
      : 'Your agent sessions can share one memory kept by a memory service: what they learn, decide and claim. Enter the address it gave you and sign in in your browser.'}</p>
    {connecting
      ? <>
        <p role="status">Waiting for the sign-in in your browser. It is given up after five minutes.</p>
        <div className="hs-memory-card-actions">
          <Button size="sm" disabled={busy} onClick={() => void disconnectMemory()}>Cancel sign-in</Button>
        </div>
      </>
      : <>
        <label className="hs-memory-card-name">
          <span>Memory service address</span>
          <input type="url" className="hs-memory-address" placeholder={MEMORY_ADDRESS_EXAMPLE} spellCheck={false} autoComplete="off" value={address.value} disabled={busy} onChange={e => address.set(e.target.value)}/>
          <small role={address.wrong ? 'status' : undefined}>{address.wrong ? ADDRESS_BAD : ADDRESS_HINT}</small>
        </label>
        {name.asked && <label className="hs-memory-card-name">
          <span>Your name there</span>
          <input type="text" className="hs-memory-name" maxLength={40} value={name.value} disabled={busy} onChange={e => name.set(e.target.value)}/>
          <small>{NAME_HINT}</small>
        </label>}
        <div className="hs-memory-card-actions">
          <Button variant="primary" size="sm" disabled={busy || !address.ok} onClick={() => void connectMemory(name.chosen, address.chosen)}>{signedOut ? 'Sign in again…' : 'Sign in…'}</Button>
          <Button variant="secondary" size="sm" disabled={busy} onClick={() => setLiveList(prefs => ({ ...prefs, memoryCardDismissed: true }))}>Not now</Button>
        </div>
      </>}
    {error && <div className="hs-error" role="alert">{error}</div>}
  </div>;
}
