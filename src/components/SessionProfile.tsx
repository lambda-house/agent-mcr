import { ChevronDown, ChevronRight } from 'lucide-react';
import { launchProfile, type AgentProfileChoice, type Hosted } from '../utils/harness';
import { agentLabel } from '../utils/agents';
import SessionStats from './SessionStats';
import type { AllSessions } from './SessionsUsage';

/**
 * The Profile pane beside a terminal (MCR-495): the profile the session was
 * launched with, read-only and known before the first reply, then its Usage
 * (`SessionStats`), which folds. Only the focused session's pane shows it,
 * so in a split it follows the focus.
 */
export default function SessionProfile({ session, active, profiles, usageOpen, onUsageOpen, all }: {
  session: Hosted; active: boolean;
  /** The profiles `roles.yaml` holds now (`HarnessStatus.agentProfiles`): the model and effort come from there */
  profiles: AgentProfileChoice[] | undefined;
  usageOpen: boolean; onUsageOpen: (open: boolean) => void;
  all?: AllSessions;
}) {
  const p = launchProfile(session, profiles);
  const bare = !session.harness?.agentProfile?.id;
  const agent = p.agent ? agentLabel(p.agent) : '';
  const name = bare ? agent || 'Unknown agent' : agent && agent !== p.name ? `${agent} · ${p.name}` : p.name;
  return <aside className="hs-stats hs-profile" aria-label="Session profile">
    <section>
      <h4>Profile</h4>
      <p className="hs-profile-name" title={bare ? undefined : `Profile ${p.id}`}>{name}</p>
      {!bare && p.name !== p.id && <p className="hs-profile-agent">{p.id}</p>}
      {(p.model || p.effort) && <dl>
        {p.model && <><dt>Model</dt><dd title={p.model}>{p.model}</dd></>}
        {p.effort && <><dt>Effort</dt><dd>{p.effort}</dd></>}
      </dl>}
      {bare && <p className="hs-stats-note">Started without an agent profile.</p>}
      {p.changed && <p className="hs-stats-note">The profile has changed since this session started: its model and effort at launch are not known.</p>}
      {p.lowered && <p className="hs-stats-note" title="The profile asked for allowed more than the session that started it, so it runs with that session's limits">Lowered to the limits of the session that started it.</p>}
    </section>
    <button type="button" className="hs-stats-toggle hs-profile-usage" aria-expanded={usageOpen} onClick={() => onUsageOpen(!usageOpen)}>
      {usageOpen ? <ChevronDown size={12} aria-hidden/> : <ChevronRight size={12} aria-hidden/>}Usage
    </button>
    {usageOpen && <SessionStats session={session} active={active} all={all}/>}
  </aside>;
}
