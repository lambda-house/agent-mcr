import { incident } from '../utils/incidents';
import { useEffect, useState, type CSSProperties, type ReactNode } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { cacheState, compact, contextWindow, isIndexedAgent, sessionApi, usageSource, type Session, type Usage } from '../utils/sessions';
import { runningFor, type Hosted } from '../utils/harness';
import { attachCounts, attachLine, attachTitle, type AttachCount } from '../utils/attachCount';
import { estimatedCost } from '../utils/sessionCost';
import { averageContext, contextParts, LARGE_CONTEXT, startGroups, totalBytes, unusedServers, unusedSkills, type PartRow } from '../utils/contextParts';
import { keepSame } from '@lambda-house/ui';
import SessionsUsage, { type AllSessions } from './SessionsUsage';
import { explicitWork, workUrl } from '../utils/work';
import { useReferenceRules } from '../utils/referenceLinks';
import { ReferenceLink, TicketKeys } from './RowReferences';

const err = (e: unknown) => e instanceof Error ? e.message : String(e);
const size = (bytes: number) => bytes >= 1024 * 1024 ? `${(bytes / 1024 / 1024).toFixed(1)} MB` : bytes >= 1024 ? `${Math.round(bytes / 1024)} KB` : `${bytes} B`;
const clock = (at: number) => new Date(at).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
const percent = (part: number, whole: number) => whole > 0 ? `${Math.round(100 * part / whole)}%` : '';
const UNINDEXED_NAME: Record<string, string> = { antigravity: 'Antigravity', pi: 'Pi' };

function modelSummary(name: string, m: Usage): string {
  const cached = m.cacheWrite > 0 ? `${compact(m.cached)} cached, ${compact(m.cacheWrite)} written` : `${compact(m.cached)} cached`;
  const reasoning = m.reasoning > 0 ? ` (${compact(m.reasoning)} reasoning)` : '';
  return `${name}: ${compact(m.input)} in (${cached}) · ${compact(m.output)} out${reasoning}`;
}

/**
 * Tools by what their output cost: `carried` first (what they returned,
 * counted again for every response that read it), then by what they returned;
 * ties by calls. A session the index has no `carried` for is ranked by what
 * the tools returned, as before MCR-47.
 */
export function toolRows(s: Session): { name: string; calls: number; bytes: number; carried: number }[] {
  const bytes = s.context?.toolBytes ?? {};
  const { carried } = contextParts(s);
  return [...new Set([...Object.keys(s.tools), ...Object.keys(bytes)])]
    .map(name => ({ name, calls: s.tools[name] ?? 0, bytes: bytes[name] ?? 0, carried: carried[name] ?? 0 }))
    .sort((a, b) => b.carried - a.carried || b.bytes - a.bytes || b.calls - a.calls);
}

/** A section's heading with its main figure at the end of the same line (MCR-557) */
function Heading({ children, title, figure, figureTitle }: { children: ReactNode; title?: string; figure?: ReactNode; figureTitle?: string }) {
  return <h4 title={title}><span>{children}</span>{figure && <span className="hs-stats-figure" title={figureTitle}>{figure}</span>}</h4>;
}

/** A small figure, two to a line where the pane has the width; `whole` takes the line */
function Fact({ label, title, value, valueTitle, whole, className }: { label: ReactNode; title?: string; value: ReactNode; valueTitle?: string; whole?: boolean; className?: string }) {
  return <div className={whole ? 'hs-stats-whole' : undefined}><dt title={title}>{label}</dt><dd className={className} title={valueTitle}>{value}</dd></div>;
}

const Arrow = ({ open }: { open: boolean }) => open ? <ChevronDown size={12} aria-hidden/> : <ChevronRight size={12} aria-hidden/>;

/**
 * A row of a list: a name, then its figures in columns that line up with the
 * rows around it, and its share of the largest as a light fill behind them.
 * With `onToggle` the whole row is the button that opens `children`.
 */
function Line({ name, figures, title, share = 0, className, open = false, onToggle, children }: {
  name: string; figures: ReactNode[]; title?: string;
  /** 0 to 1, for the fill */
  share?: number;
  className?: string; open?: boolean; onToggle?: () => void; children?: ReactNode;
}) {
  const line = `hs-stats-line hs-stats-cols-${figures.length}`;
  const style = share > 0 ? { '--share': `${100 * share}%` } as CSSProperties : undefined;
  const cells = <><span className="hs-stats-name">{onToggle && <Arrow open={open}/>}{name}</span>{figures.map((f, i) => <span key={i}>{f}</span>)}</>;
  return <li className={className} title={title}>
    {onToggle
      ? <button type="button" className={`hs-stats-toggle ${line}`} aria-expanded={open} style={style} onClick={onToggle}>{cells}</button>
      : <div className={line} style={style}>{cells}</div>}
    {open && children}
  </li>;
}

/** Rows of a part of the start: a name, how many it stands for when that is known, and its size */
function PartRows({ rows }: { rows: PartRow[] }) {
  const most = Math.max(1, ...rows.map(r => r.bytes));
  return <ul>{rows.map(r => <Line key={r.name} className="hs-stats-sub" name={r.name} figures={[r.count ?? '', size(r.bytes)]} share={r.bytes / most}
    title={`${r.name}: ${r.count ? `${r.count} · ` : ''}${size(r.bytes)}`}/>)}</ul>;
}

const sameCount = (a: AttachCount | null, b: AttachCount | null) =>
  a === b || (!!a && !!b && (Object.keys(a) as (keyof AttachCount)[]).every(k => a[k] === b[k]));

/**
 * The debug line of MCR-155: what this session's last terminal attach got
 * (`utils/attachCount.ts`), read in this window. The app's own counts are in
 * the All session stats popover of the top bar since MCR-495.
 */
export function TerminalCounts({ id }: { id: string }) {
  const [count, setCount] = useState<AttachCount | null>(() => attachCounts.get(id));
  useEffect(() => {
    const read = () => { const next = attachCounts.get(id); setCount(held => sameCount(held, next) ? held : next); };
    read();
    return attachCounts.subscribe(read);
  }, [id]);
  return <section className="hs-stats-debug">
    <h4 title="What the terminal got when this pane last attached in this window: fresh (the whole scrollback), since (only what it missed) or fell back (the runner no longer held where it left off), and the replay bytes before live output">Terminal attach</h4>
    <p className="hs-stats-note" title={count ? attachTitle(count) : undefined}>{count ? `#${count.n} · ${attachLine(count)}` : 'Not attached in this window yet.'}</p>
  </section>;
}

/**
 * What the selected session spent and what fills its context, read from its
 * transcript (OpenCode's: its session database) by the Sessions index (so it needs the Sessions grant and is one
 * model response behind). Tool output is shown in bytes: transcripts record
 * no tokens per tool. The part of the Profile pane below the profile
 * (`SessionProfile`, MCR-495), compact since MCR-557.
 */
export default function SessionStats({ session, active, all }: {
  session: Hosted; active: boolean;
  /** Every running session with the Live list's figures, for the table of all of them (MCR-47) */
  all?: AllSessions;
}) {
  const provider = session.harness?.profile || session.meta.profile || '';
  const id = session.harness?.agentSession || '';
  const [stats, setStats] = useState<Session | null>(null);
  const [note, setNote] = useState('');
  const [allTools, setAllTools] = useState(false);
  // Which lists of the start and of the skills are opened: this pane's own, gone with the session shown
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const toggle = (key: string) => setOpen(held => ({ ...held, [key]: !held[key] }));

  useEffect(() => {
    setStats(null); setNote(''); setAllTools(false); setOpen({});
    if (!active || !id || !isIndexedAgent(provider)) return;
    let live = true;
    const load = () => sessionApi.stats(provider, id)
      .then(s => { if (live) { setStats(held => keepSame(held, s)); setNote(''); } })
      .catch(e => { if (live) setNote(incident('usage.read.failed', err(e), session.id)); });
    void load();
    const timer = setInterval(() => { if (!document.hidden) void load(); }, 10_000);
    return () => { live = false; clearInterval(timer); };
  }, [active, provider, id]);

  const work = explicitWork(session);
  const rules = useReferenceRules(session.cwd);
  const body = () => {
    if (provider === 'shell' || !provider) return <p className="hs-stats-note">A shell has no usage to show.</p>;
    if (!isIndexedAgent(provider)) {
      return <p className="hs-stats-note">Usage is not read for {UNINDEXED_NAME[provider] ?? (session.meta.label || provider)} sessions yet.</p>;
    }
    if (!id) return <p className="hs-stats-note">No conversation yet: figures appear after the first reply.</p>;
    if (!stats) {
      if (note.includes('Enable session access')) return <p className="hs-stats-note">Usage is read from {usageSource(provider)}. Turn on session access in the History view to see it.</p>;
      return <p className="hs-stats-note">{note && !note.includes('Not indexed') ? note : `Reading ${usageSource(provider).replace("the session's ", 'the ')}…`}</p>;
    }
    const c = stats.context ?? { now: 0, first: 0, peak: 0, window: 0, compactions: 0, toolBytes: {}, skills: {} };
    const u = stats.usage;
    const tools = toolRows(stats);
    const visibleTools = allTools ? tools : tools.slice(0, 14);
    const most = Math.max(1, ...tools.map(t => t.bytes));
    const mostCarried = Math.max(1, ...tools.map(t => t.carried));
    const skills = Object.entries(c.skills).sort((a, b) => b[1] - a[1]);
    const parts = contextParts(stats);
    const start = startGroups(parts.start);
    const startBytes = totalBytes(start);
    const largest = Math.max(1, ...start.map(g => g.bytes));
    const idle = unusedServers(parts.start, stats.tools);
    const unused = unusedSkills(parts.start, c.skills);
    const listing = totalBytes(Object.entries(parts.start.skills).map(([name, bytes]) => ({ name, bytes })));
    const average = averageContext(parts);
    const withCarried = tools.some(t => t.carried > 0);
    const models = Object.entries(stats.models)
      .filter(([name]) => name)
      .sort((a, b) => (b[1].input + b[1].output) - (a[1].input + a[1].output));
    const cost = estimatedCost(stats);
    const limit = contextWindow(stats);
    const scale = limit?.size || c.peak;
    const now = Date.now();
    const cache = cacheState(stats, now);
    const effort = stats.effort || '';
    const events = stats.eventCount > 0 ? stats.eventCount.toLocaleString() : '';
    const started = stats.started ? new Date(stats.started).toLocaleString() : '';
    const updated = stats.updated ? new Date(stats.updated).toLocaleString() : '';
    const explicit = new Set(work.flatMap(r => [r.text, r.key]));
    const other = (values: string[] = []) => [...new Set(values)].filter(v => !explicit.has(v));
    const tickets = other(stats.tickets);
    const memoryRefs = other(stats.memoryRefs);
    const mentions = tickets.length + memoryRefs.length;
    const hasDetails = Boolean(effort || events || started || updated || mentions);
    // What the cache means for the next message: in the heading's tooltip, the figure itself is on its line
    const cacheMeans = !cache ? '' : cache.assumed
      ? 'Codex records no cache lifetime. A request within an hour of the last one is usually still served from the cache; after hours of pause it is often gone.'
      : cache.warm
        ? `A message before ${clock(cache.until)} reads the context from the cache.`
        : `Waking it up writes about ${compact(c.now)} tokens to the cache again.`;
    return <>
      <section>
        <Heading figureTitle={limit?.assumed ? 'Claude Code does not record the context limit: 200K is assumed, 1M once the session has held more than 200K' : undefined}
          figure={<><b>{compact(c.now)}</b>{limit ? ` of ${limit.assumed ? '~' : ''}${compact(limit.size)} · ${percent(c.now, limit.size)}` : ' tokens now'}</>}>Context</Heading>
        {scale > 0 && <div className="hs-stats-bar" role="img" aria-label={limit ? `${percent(c.now, limit.size)} of the context window` : `${percent(c.now, c.peak)} of this session's peak`}><span style={{ width: `${Math.min(100, 100 * c.now / scale)}%` }}/></div>}
        <dl>
          <Fact label="At start" title="Input of the first reply: instructions, tool definitions and skill listings, before any work" value={compact(c.first)}/>
          <Fact label="Peak" value={compact(c.peak)}/>
          {average > 0 && <Fact label="Average" title="The context an average response read. Every response reads the whole context again, so this, more than the size now, is what the session's input cost follows" value={compact(average)}/>}
          <Fact label="Compactions" value={c.compactions}/>
          {parts.largeResponses > 0 && <Fact whole label={`Above ${compact(LARGE_CONTEXT)}`} title={`Responses that read more than ${compact(LARGE_CONTEXT)}, and their share of all the input read`}
            value={`${percent(parts.largeResponses, parts.responses)} of responses · ${percent(parts.largeSum, parts.contextSum)} of input`}/>}
        </dl>
      </section>
      {start.length > 0 && <section className="hs-stats-start">
        <Heading title="What the session held before any work, as Claude Code recorded it: the first request's system prompt and tool definitions, and the listings and files added to the first prompt. Bytes, not tokens: the transcript records tokens per response, not per part. Every response reads all of it again."
          figure={size(startBytes)}>At start</Heading>
        <ul>
          {start.map(g => <Line key={g.key} name={g.name} figures={[g.count ?? '', size(g.bytes)]} title={`${g.name}: ${size(g.bytes)}`} share={g.bytes / largest}
            open={!!open[g.key]} onToggle={g.rows.length ? () => toggle(g.key) : undefined}><PartRows rows={g.rows}/></Line>)}
          {parts.start.toolsNow > Object.keys(parts.start.tools).length && <Line className="hs-stats-minor" name="Tool definitions now" figures={[parts.start.toolsNow, size(parts.start.toolBytesNow)]}
            title="Definitions loaded since the start, through tool search, are sent with every request from then on"/>}
          {idle.length > 0 && <Line className="hs-stats-minor" name="MCP servers not called" figures={[idle.length, size(totalBytes(idle))]}
            title={`${idle.length} MCP ${idle.length === 1 ? 'server' : 'servers'} not called yet, and what they put into the start`}
            open={!!open.idle} onToggle={() => toggle('idle')}><PartRows rows={idle}/></Line>}
        </ul>
      </section>}
      {cache && <section className={cache.warm ? 'hs-cache-warm' : cache.assumed ? undefined : 'hs-cache-cold'}>
        <Heading title={`The prompt cache keeps the context ready between requests. Read from it, input costs about a tenth; once it has expired, the next request writes the whole context again (1.25× the input price for a 5-minute cache, 2× for a 1-hour one).\n\n${cacheMeans}`}
          figure={cache.warm
            ? cache.assumed ? <><b>Probably warm</b> ~{runningFor(now, cache.until)} left</> : <><b>Warm</b> {runningFor(now, cache.until)} left, until {clock(cache.until)}</>
            : cache.assumed ? <><b>Unknown</b> last request {runningFor(c.cacheAt ?? cache.until, now)} ago</> : <><b>Cold</b> for {runningFor(cache.until, now)}, wakes with {compact(c.now)}</>}>Cache</Heading>
        <dl>
          <Fact label="Lifetime" value={`${cache.assumed ? '~' : ''}${cache.ttl >= 3600 ? `${cache.ttl / 3600} h` : `${cache.ttl / 60} min`}${cache.assumed ? ', assumed' : ''}`} whole={cache.assumed}/>
          <Fact label="Cold wakeups" title={cache.assumed
            ? 'Responses that came over 5 minutes after the one before and were mostly not served from the cache'
            : 'Requests sent after the cache had expired: a prompt after a long pause, or a tool that ran longer than the cache lives'} value={c.coldWakeups ?? 0}/>
          {(c.coldWakeups ?? 0) > 0 && <Fact whole className="hs-stats-quiet" label="Read uncached" title="Input of those requests that was not read from the cache"
            value={`${compact(c.coldTokens ?? 0)}${u.input ? ` · ${percent(c.coldTokens ?? 0, u.input)} of input` : ''}`}/>}
        </dl>
      </section>}
      <section>
        <Heading figure={cost !== null && <b>≈ ${cost.toFixed(2)}</b>} figureTitle="Estimated at standard API rates across compactions; not a subscription bill">Tokens{stats.usageKnown ? '' : ' (not recorded)'}</Heading>
        <dl>
          <Fact label="Input" value={compact(u.input)}/>
          <Fact label="Output" value={compact(u.output)}/>
          <Fact label="Cached" title="Part of the input served from the prompt cache" value={`${compact(u.cached)}${u.input ? ` · ${percent(u.cached, u.input)}` : ''}`}/>
          {u.cacheWrite > 0 && <Fact label="Written" title="Part of the input written to the prompt cache" value={compact(u.cacheWrite)}/>}
          {u.reasoning > 0 && <Fact label="Reasoning" title="Part of the output" value={compact(u.reasoning)}/>}
          {models.length > 0 ? models.map(([name, m]) => {
            const tip = modelSummary(name, m);
            return <Fact key={name} whole className="hs-stats-quiet hs-stats-model" label={name} title={tip} value={compact(m.input + m.output)} valueTitle={tip}/>;
          }) : stats.model ? <Fact whole label="Model" value={stats.model} valueTitle={stats.model}/> : null}
        </dl>
      </section>
      <section>
        <h4 className={tools.length ? `hs-stats-line hs-stats-cols-${withCarried ? 3 : 2}` : undefined} title={withCarried
          ? 'Calls, the size of what each tool returned into the context, and what was read again: the same output counted once for every response that followed while the context still held it (until a compaction). Bytes, not tokens: transcripts record no tokens per tool.'
          : 'Calls, and the size of what each tool returned into the context. Bytes, not tokens: transcripts record no tokens per tool.'}>
          <span>Tools</span>{tools.length > 0 && <><span>calls</span><span>returned</span>{withCarried && <span>read again</span>}</>}
        </h4>
        {tools.length === 0 ? <p className="hs-stats-note">No tool calls yet.</p> : <ul>
          {visibleTools.map(t => <Line key={t.name} name={t.name} figures={[t.calls, size(t.bytes), ...withCarried ? [size(t.carried)] : []]}
            title={`${t.name}: ${t.calls} calls, ${size(t.bytes)} returned${withCarried ? `, ${size(t.carried)} read again` : ''}`}
            share={withCarried ? t.carried / mostCarried : t.bytes / most}/>)}
          {tools.length > 14 && <Line className="hs-stats-minor" name={allTools ? 'Show fewer tools' : `Show all ${tools.length} tools (${tools.length - 14} more)`} figures={[]}
            open={allTools} onToggle={() => setAllTools(v => !v)}/>}
        </ul>}
      </section>
      {(skills.length > 0 || parts.start.skillsListed > 0) && <section>
        <Heading title="Skills the agent invoked; whether they did their job is not recorded" figure={skills.length === 0 && 'None yet'}>Skills invoked</Heading>
        <ul>
          {skills.map(([name, n]) => <Line key={name} name={name} figures={[n, '']} title={`${name}: ${n}`}/>)}
          {parts.start.skillsListed > 0 && <>
            <Line className="hs-stats-minor" name="Listed" figures={[parts.start.skillsListed, size(listing)]}
              title="Every listed skill has an entry (its name and description) in the context from the start, invoked or not. The listing is sent again after a compaction or a resume."/>
            {parts.start.skillListings > 1 && <Line className="hs-stats-minor" name="Listing sent" figures={[`${parts.start.skillListings} times`, size(parts.start.skillBytesSent)]}
              title="The listing is sent again after a compaction or a resume: how often it was sent, and the bytes of all of them"/>}
            {unused.length > 0 && <Line className="hs-stats-minor" name="Never invoked" figures={[unused.length, size(totalBytes(unused))]}
              open={!!open.unused} onToggle={() => toggle('unused')}><PartRows rows={unused}/></Line>}
          </>}
        </ul>
      </section>}
      {hasDetails && <section>
        <Heading>Session</Heading>
        <dl>
          {effort && <Fact label="Effort" value={effort}/>}
          {events && <Fact label="Events" value={events}/>}
          {started && <Fact whole label="Started" value={started} valueTitle={started}/>}
          {updated && <Fact whole label="Updated" value={updated} valueTitle={updated}/>}
        </dl>
        {mentions > 0 && <details key={session.id} className="hs-mentions">
          <summary>Other mentions ({mentions})</summary>
          <dl>
            {tickets.length > 0 && <Fact whole label="Tickets" className="hs-stats-tickets" value={<TicketKeys keys={tickets} cwd={session.cwd}/>}/>}
            {memoryRefs.length > 0 && <Fact label="Memory refs" value={memoryRefs.length} valueTitle={memoryRefs.join('\n')}/>}
          </dl>
        </details>}
      </section>}
      <p className="hs-stats-note">{provider === 'opencode' ? "From OpenCode's session database" : 'From the transcript'}, as of the last reply.</p>
    </>;
  };

  return <div className="hs-usage" role="region" aria-label="Session usage">
    {work.length > 0 && <section className="hs-explicit-work">
      {['Tickets', 'Changes', 'Work'].map(group => {
        const entries = work.filter(r => r.group === group);
        return entries.length > 0 && <div key={group}>
          <Heading>{group}</Heading>
          {entries.map(r => {
            const url = workUrl(r.key, rules);
            return <div key={r.key} className="hs-work-link">
              {url ? <ReferenceLink text={r.text} url={url}/> : <span>{r.text}</span>}
              <small>{r.source}</small>
            </div>;
          })}
        </div>;
      })}
    </section>}
    {all && <SessionsUsage all={all} current={session.id}/>}{body()}<TerminalCounts id={session.id}/></div>;
}
