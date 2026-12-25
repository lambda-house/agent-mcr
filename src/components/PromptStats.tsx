import { runningFor, type Hosted } from '../utils/harness';
import { PROMPT_KINDS, promptTrees, sumPrompts } from '../utils/promptStats';
import { useHostedSessions } from '../plugins/hostedSessions';

const TITLE = 'Permission prompts';
/** "3 · 12m": how many ended, and how long they stood */
const figure = (count: number, ms: number) => `${count} · ${runningFor(0, ms)}`;
const label = (kind: string) => PROMPT_KINDS.find(([k]) => k === kind)?.[1] ?? kind;

/** The Profile pane's part (MCR-702): the prompts this session waited at. Nothing without one. */
export function SessionPromptStats({ session }: { session: Hosted }) {
  const all = sumPrompts([session]);
  if (!all.count && !all.open) return null;
  return <section aria-label={TITLE}>
    <h4 title="Prompts this session waited at for you, and how long they stood until they ended">{TITLE}</h4>
    <dl>
      {all.count > 0 && <div><dt title="Prompts that ended, and how long the session waited at them">Ended</dt><dd>{figure(all.count, all.ms)}</dd></div>}
      {all.kinds.map(k => <div key={k.kind}><dt>{k.label}</dt><dd>{figure(k.count, k.ms)}</dd></div>)}
      {session.prompts?.open.map((o, i) => <div key={`${i} ${o.start}`}>
        <dt title="Stands now, so it is not in the figures yet">Open: {label(o.kind)}</dt>
        <dd>since {new Date(o.start).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}</dd>
      </div>)}
    </dl>
  </section>;
}

/**
 * The part of All session stats (MCR-702): every session the service still lists together, then each supervisor tree, which
 * stands for a round. Mounted only while the popover is open, so the list is read only then.
 */
export function AllPromptStats() {
  const sessions = useHostedSessions();
  if (!sessions) return null;
  const all = sumPrompts(sessions);
  return <section aria-label={TITLE}>
    <h4 title="Prompts the sessions waited at for you. Only the sessions still listed count: one that was closed takes its figures with it">{TITLE}, sessions still listed</h4>
    {!all.count && !all.open ? <p className="hs-stats-note">None recorded.</p> : <>
      <dl>
        <dt title="Prompts that ended, and the sum of the sessions' waits">All</dt><dd>{figure(all.count, all.ms)}</dd>
        {all.kinds.map(k => <PromptRow key={k.kind} name={k.label} value={figure(k.count, k.ms)}/>)}
        {all.open > 0 && <><dt title="They stand now, so they are not in the figures yet">Open now</dt><dd>{all.open}</dd></>}
        {promptTrees(sessions).map(t => {
          const sum = sumPrompts(t.sessions);
          return <PromptRow key={t.id} name={`Under ${t.name}`} title={`${t.name} and the sessions below it: ${t.sessions.length} sessions`} value={`${figure(sum.count, sum.ms)}${sum.open ? ` · ${sum.open} open` : ''}`}/>;
        })}
      </dl>
      <p className="hs-stats-note">The time is the sum of the sessions' waits: two that waited at once count twice.</p>
    </>}
  </section>;
}

function PromptRow({ name, value, title }: { name: string; value: string; title?: string }) {
  return <><dt title={title}>{name}</dt><dd>{value}</dd></>;
}
