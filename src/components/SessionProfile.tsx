import { incident } from '../utils/incidents';
import { useEffect, useState } from 'react';
import { harnessApi, launchProfile, type Hosted, type PinnedProfile } from '../utils/harness';
import { agentLabel } from '../utils/agents';
import SessionStats from './SessionStats';
import { SessionPromptStats } from './PromptStats';
import type { AllSessions } from './SessionsUsage';

/**
 * The Profile pane beside a terminal (MCR-495): the profile the session was
 * launched with, read-only and known before the first reply, then the prompts
 * it waited at (`SessionPromptStats`) and what it used (`SessionStats`), always shown since MCR-557. Only the focused session's pane shows it,
 * so in a split it follows the focus. The label, model and effort come from
 * the copy pinned at launch (`harnessApi.launchProfile`), read again when the
 * session's launch digest changes (a restart that takes the profile anew)
 */
export default function SessionProfile({ session, active, all }: {
  session: Hosted; active: boolean;
  all?: AllSessions;
}) {
  const saved = session.harness?.agentProfile;
  const key = saved?.id ? `${session.id}\n${saved.id}\n${saved.digest ?? ''}` : '';
  const [pin, setPin] = useState<{ key: string; value: PinnedProfile | null | Error }>();
  useEffect(() => {
    if (!key) return;
    let live = true;
    const id = session.id;
    Promise.resolve().then(() => harnessApi.launchProfile(id)).then(
      value => { if (live) setPin({ key, value: value ?? null }); },
      e => { if (live) setPin({ key, value: incident('profile.read.failed', e instanceof Error ? e : new Error(String(e)), id) }); });
    return () => { live = false; };
  }, [key, session.id]);
  const p = launchProfile(session, pin?.key === key ? pin.value : undefined);
  const bare = !saved?.id;
  const agent = p.agent ? agentLabel(p.agent) : '';
  const name = bare ? agent || 'Unknown agent' : agent && agent !== p.name ? `${agent} · ${p.name}` : p.name;
  return <aside className="hs-stats hs-profile" aria-label="Session profile">
    <header className="hs-profile-head">
      <p>
        <strong className="hs-profile-name" title={bare ? undefined : `Profile ${p.id}`}>{name}</strong>
        {bare && <span title="Started without an agent profile"> · no profile</span>}
        {!bare && p.name !== p.id && <span> {p.id}</span>}
      </p>
      {(p.model || p.effort) && <dl>
        {p.model && <div className="hs-stats-whole"><dt>Model</dt><dd title={p.model}>{p.model}</dd></div>}
        {p.effort && <div className="hs-stats-whole"><dt>Effort</dt><dd>{p.effort}</dd></div>}
      </dl>}
      {p.unknown && <p className="hs-stats-note">This profile may have changed since the session started: the copy it was launched with cannot be read, so its model and effort are not shown.</p>}
      {p.lowered && <p className="hs-stats-note" title="The profile asked for allowed more than the session that started it, so it runs with that session's limits">Lowered to the limits of the session that started it.</p>}
    </header>
    <SessionPromptStats session={session}/>
    <SessionStats session={session} active={active} all={all}/>
  </aside>;
}
