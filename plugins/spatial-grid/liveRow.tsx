import type { ReactNode } from 'react';
import {
  Cable,
  Check,
  Coins,
  Flame,
  FolderLock,
  FolderPen,
  GitBranch,
  Hourglass,
  Network,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  ShieldQuestion,
  Terminal,
  Timer,
  UserRound,
  Users,
  type LucideIcon,
} from 'lucide-react';
import { formatAge } from '@lambda-house/ui';
import { cacheState, compact, contextWindow, type Session } from '@lambda-house/journal';
import { AgentMark, STATE_LABEL, hostedState, runningFor, subagentActive, type Hosted } from '@agent-mcr/host';

type HostedShell = NonNullable<Hosted['shells']>[number];
type HostedSubagent = NonNullable<Hosted['subagents']>[number];
type ProgramRecord = NonNullable<NonNullable<Hosted['program']>['records']>[number];
type StateMarkKind = 'working' | 'done' | 'idle' | 'waiting' | 'starting' | 'running' | 'exited' | 'failed';

const SHELL_QUIET_MS = 120_000;
const STALE_MS = 5 * 60_000;

const RATES: Record<string, [number, number, number]> = {
  'claude-opus-4-5': [5, 25, 0.5],
  'claude-opus-4-6': [5, 25, 0.5],
  'claude-opus-4-7': [5, 25, 0.5],
  'claude-opus-4-8': [5, 25, 0.5],
  'claude-opus-5': [5, 25, 0.5],
  'claude-opus-5-5': [4, 20, 0.2],
  'claude-sonnet-4-5': [3, 15, 0.3],
  'claude-sonnet-4-6': [3, 15, 0.3],
  'claude-sonnet-5': [2, 10, 0.2],
  'claude-sonnet-5-5': [2, 10, 0.1],
  'claude-haiku-4-5': [1, 5, 0.1],
};

function estimatedCost(s: Session): number | null {
  if (!s.usageKnown || s.provider !== 'claude' || !s.models || !Object.keys(s.models).length) return null;
  let total = 0;
  for (const [model, u] of Object.entries(s.models)) {
    const r = RATES[model.replace(/-\d{8}$/, '')];
    if (!r || [u.input, u.output, u.cached, u.cacheWrite].some((n) => !Number.isFinite(n) || n < 0) || u.cached + u.cacheWrite > u.input) {
      return null;
    }
    total += ((u.input - u.cached - u.cacheWrite) * r[0] + u.cached * r[2] + u.cacheWrite * r[0] * 1.25 + u.output * r[1]) / 1_000_000;
  }
  return total;
}

/**
 * The one "need you" predicate (the top-bar button, its count, the grid's find list and tile counts):
 * the operator must act on this session now. That is a prompt in its terminal (a permission or a
 * question, its own or a subagent's in the same terminal, marked `child`; the plan approval dialog,
 * marked `plan`), or an open needs_human report while the agent stays stopped for it.
 * Never a need: the harness's own mark (`own`: a task or message notice waits at its input box),
 * notices, done and status reports, unread messages or open tasks, a bare `waiting` state with no
 * prompt on record. A needs_human mark outlives prompts the harness types (a message or task notice
 * is not the operator's answer), so a session that is working again has moved on and is left out;
 * it comes back if it stops with the report still open. An ended session counts only with an open
 * needs_human report. The host's `needsYou` is true for any mark, so Spatial Grid Mode decides here.
 */
export function asksOperator(h: Hosted): boolean {
  const mark = h.harness?.attention as (NonNullable<Hosted['harness']>['attention'] & { own?: boolean }) | undefined;
  if (!mark) return false;
  if (h.exit) return mark.report === 'needs_human';
  if (mark.kind === 'permission') return !mark.own;
  return mark.report === 'needs_human' && h.harness?.state !== 'working';
}

/**
 * Whether "Mark seen" can take this need's mark away. The service's `ack` clears a notification, or
 * the report mark of a session that has ended (its prompt can no longer be answered); it never
 * answers a prompt or a live session's needs_human or plan ask. So the button is offered only for an
 * ended session's open ask, where it does what it says.
 */
export const canMarkSeen = (h: Hosted): boolean => !!h.exit && asksOperator(h) && !!h.harness?.attention?.report;

/** A mark that is not a need: shown as information, in no attention colour */
export function noticeText(h: Hosted): string {
  const mark = h.harness?.attention;
  return mark && !asksOperator(h) && !h.exit ? mark.text : '';
}

/** Rows that are dimmed: idle or ended, unless something asks for the person. */
export const rowIdle = (h: Hosted): boolean =>
  !asksOperator(h) && (hostedState(h) === 'idle' || !!h.exit) && !(!h.exit && h.shells?.length);

/** Alive, quiet or suspended shell command state. */
export function shellHealth(sh: HostedShell, now: number): 'active' | 'quiet' | 'stopped' {
  if (sh.stopped) return 'stopped';
  return sh.quietSince !== undefined && now - sh.quietSince >= SHELL_QUIET_MS ? 'quiet' : 'active';
}

const SHELL_ORDER = { stopped: 0, active: 1, quiet: 2 } as const;

/**
 * What a session has running beside its own turn, the ones that matter first: a suspended shell goes
 * nowhere until someone acts, an active one is the work, a quiet one may only be a server.
 * An ended session runs nothing, whatever its last record says.
 */
export function runningOf(h: Hosted, now: number): { shells: HostedShell[]; subs: HostedSubagent[] } {
  if (h.exit) return { shells: [], subs: [] };
  return {
    shells: [...(h.shells ?? [])].sort((a, b) => SHELL_ORDER[shellHealth(a, now)] - SHELL_ORDER[shellHealth(b, now)]),
    subs: (h.subagents ?? [])
      .filter((a) => !a.finished)
      .sort((a, b) => Number(subagentActive(b, now)) - Number(subagentActive(a, now))),
  };
}

/** "2 active, 1 quiet" */
function countStates(states: string[]): string {
  return ['stopped', 'active', 'quiet']
    .map((state) => [state, states.filter((s) => s === state).length] as const)
    .filter(([, n]) => n > 0)
    .map(([state, n]) => `${n} ${state}`)
    .join(', ');
}

const shellStates = (shells: HostedShell[], now: number) => countStates(shells.map((sh) => shellHealth(sh, now)));
const subStates = (subs: HostedSubagent[], now: number) => countStates(subs.map((a) => (subagentActive(a, now) ? 'active' : 'quiet')));

/** The first `limit` of a list and the rest; a rest of one is shown too, as its count would take the same line. */
function firstFew<T>(all: T[], limit: number): [T[], T[]] {
  return all.length <= limit + 1 ? [all, []] : [all.slice(0, limit), all.slice(limit)];
}

/**
 * Running shells and subagents under a full card, as `LiveSessionRow` (`src/components/LiveWorkspace.tsx`)
 * lists them under a Live row, with at most `limit` of each and a count of the others by state.
 */
export function RunningLists({ hosted, label, limit, now }: { hosted: Hosted; label: string; limit: number; now: number }) {
  const { shells, subs } = runningOf(hosted, now);
  const [someShells, moreShells] = firstFew(shells, limit);
  const [someSubs, moreSubs] = firstFew(subs, limit);
  return (
    <>
      {shells.length > 0 && (
        <ul className="hs-subs hs-shells" aria-label={`Running shells of ${label}`}>
          {someShells.map((sh) => {
            const health = shellHealth(sh, now);
            const quiet = health === 'quiet' ? runningFor(sh.quietSince ?? now, now) : '';
            const why =
              health === 'stopped'
                ? 'Suspended: it is not running until it is continued.'
                : health === 'quiet'
                  ? `No processor use for ${quiet}: it may be waiting (the network, a lock, a sleep) or stuck.`
                  : 'Using the processor: alive.';
            const cpu = sh.cpu !== undefined ? ` · ${sh.cpu < 10 ? sh.cpu.toFixed(1) : Math.round(sh.cpu)}s of processor time` : '';
            return (
              <li
                key={sh.pid}
                className={health}
                title={`${sh.command}\npid ${sh.pid} · running for ${runningFor(sh.started, now)}${cpu}\n${why}`}
              >
                <Terminal size={11} aria-label={`${health} shell`} />
                <span className="hs-item-text">
                  <strong>{sh.command}</strong>
                </span>
                <small>
                  {health === 'stopped' ? 'stopped · ' : quiet ? `quiet ${quiet} · ` : ''}
                  {runningFor(sh.started, now)}
                </small>
              </li>
            );
          })}
          {moreShells.length > 0 && (
            <li className="sg-more" title={moreShells.map((sh) => sh.command).join('\n')}>
              +{moreShells.length} more: {shellStates(moreShells, now)}
            </li>
          )}
        </ul>
      )}
      {subs.length > 0 && (
        <ul className="hs-subs" aria-label={`Subagents of ${label}`}>
          {someSubs.map((a) => {
            const active = subagentActive(a, now);
            const name = a.description || `Subagent ${a.id.slice(0, 8)}`;
            return (
              <li
                key={a.id}
                className={active ? 'active' : ''}
                title={[
                  name,
                  [a.agentType, a.model, active ? 'active' : `quiet, last activity ${formatAge(a.lastActivity)}`, `started ${formatAge(a.started)}`]
                    .filter(Boolean)
                    .join(' · '),
                ].join('\n')}
              >
                <span className={`hs-dot ${active ? 'working' : ''}`} aria-label={active ? 'active' : 'quiet'} />
                <span className="hs-item-text">
                  <strong>{name}</strong>
                </span>
                <small>
                  {active ? '' : `quiet ${runningFor(a.lastActivity, now)} · `}
                  {runningFor(a.started, now)}
                </small>
              </li>
            );
          })}
          {moreSubs.length > 0 && (
            <li className="sg-more" title={moreSubs.map((a) => a.description || a.id.slice(0, 8)).join('\n')}>
              +{moreSubs.length} more: {subStates(moreSubs, now)}
            </li>
          )}
        </ul>
      )}
    </>
  );
}

/** The small count of running shells and subagents, where a card has no room for the lists; their states are in the tooltip. */
export function RunningCounts({ hosted, now }: { hosted: Hosted; now: number }) {
  const { shells, subs } = runningOf(hosted, now);
  const shellWords = `${shells.length} running shell${shells.length === 1 ? '' : 's'}: ${shellStates(shells, now)}`;
  const subWords = `${subs.length} subagent${subs.length === 1 ? '' : 's'}: ${subStates(subs, now)}`;
  return (
    <>
      {shells.length > 0 && (
        <span className="sg-figure" role="img" aria-label={shellWords} title={`${shellWords}\n${shells.map((sh) => sh.command).join('\n')}`}>
          <Terminal size={10} aria-hidden="true" />
          {shells.length}
        </span>
      )}
      {subs.length > 0 && (
        <span className="sg-figure" role="img" aria-label={subWords} title={`${subWords}\n${subs.map((a) => a.description || a.id.slice(0, 8)).join('\n')}`}>
          <Users size={10} aria-hidden="true" />
          {subs.length}
        </span>
      )}
    </>
  );
}

function formatUntil(ms: number, now: number): string {
  const minutes = Math.round((ms - now) / 60_000);
  if (minutes < 1) return 'now';
  if (minutes < 60) return `in ${minutes} min`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `in ${hours} h`;
  return `in ${Math.round(hours / 24)} days`;
}

function formatAgo(at: number, now: number): string {
  const s = Math.max(0, Math.round((now - at) / 1000));
  return s < 60 ? `${s}s ago` : s < 3600 ? `${Math.floor(s / 60)}m ago` : `${Math.floor(s / 3600)}h ago`;
}

function hungUp(exit: NonNullable<Hosted['exit']>): boolean {
  return exit.signal ? /^(SIG)?HUP\b|^Hangup\b/i.test(exit.signal) : exit.code === 129;
}

function heldNote(h: Hosted): string {
  if (h.harness?.unsent && !h.exit) {
    return 'held: text was typed here but not sent, a prompt opened or a key was pressed here; look at the input box';
  }
  return h.harness?.draft && !h.exit && (h.unread || h.openTasks) ? 'held: you have an unsent line here' : '';
}

function hostedDetail(h: Hosted): string {
  if (h.exit) {
    const how = hungUp(h.exit) ? 'ended' : h.exit.signal ? `exited by ${h.exit.signal}` : `exited with ${h.exit.code}`;
    return `${how} · ${formatAge(h.exit.at)}`;
  }
  return [
    h.openTasks ? `${h.openTasks} task${h.openTasks > 1 ? 's' : ''}` : '',
    h.unread ? `${h.unread} message${h.unread > 1 ? 's' : ''}` : '',
    heldNote(h),
  ]
    .filter(Boolean)
    .join(' · ');
}

export function stateMark(h: Hosted, now: number): { kind: StateMarkKind; label: string } {
  const state = hostedState(h);
  const t = h.harness;
  if (state === 'working' && t) return { kind: 'working', label: `Working ${runningFor(t.since, now)}` };
  if (state === 'idle' && t) {
    return t.lastMessage?.trim()
      ? { kind: 'done', label: `Stopped ${runningFor(t.lastMessageAt || t.since, now)} ago` }
      : { kind: 'idle', label: `Idle ${runningFor(t.since, now)}` };
  }
  if (state === 'waiting') return { kind: 'waiting', label: asksOperator(h) ? 'Waiting for you' : 'Waiting' };
  return { kind: state, label: state[0].toUpperCase() + state.slice(1) };
}

const PROGRAM_SOURCE =
  "Reported by the program in this terminal (OSC 7501, 133 or 9;4). Not checked: any output can print this, a file shown in the terminal too. It never answers a prompt and never changes the session's state.";

function recordWords(r: ProgramRecord): string {
  const state = r.state === 'blocked' ? `blocked${r.kind ? ` (${r.kind})` : ''}` : r.state;
  return [`${state}${r.progress !== undefined ? ` ${r.progress}%` : ''}`, r.title, r.msg].filter(Boolean).join(' · ');
}

function disagreement(program: ProgramRecord['state'], hooks: string): boolean {
  if (program === 'blocked') return hooks !== 'waiting';
  if (program === 'working') return hooks === 'idle' || hooks === 'waiting';
  if (program === 'idle') return hooks === 'working' || hooks === 'waiting';
  return false;
}

function programHint(h: Hosted, now: number) {
  const p = h.program;
  if (!p || h.exit) return null;
  const records = p.records ?? [];
  const fromHooks = !!(h.harness?.precise && h.harness?.hooked);
  const hooks = fromHooks ? `The agent's hooks say ${STATE_LABEL[hostedState(h)].toLowerCase()}, and the hooks rank first.` : '';
  const main = records.find((r) => !r.id) ?? records[records.length - 1];
  if (main) {
    const more = records.length - 1;
    const lines = records.slice().reverse().map((r) => `${r.id || '(root)'}: ${recordWords(r)} · ${formatAgo(r.at, now)}`);
    return {
      lead: ['program', main.app || records.find((r) => r.app)?.app].filter(Boolean).join(' '),
      text: `${recordWords(main)}${more > 0 ? ` · +${more} more` : ''}`,
      full: [PROGRAM_SOURCE, hooks, ...lines].filter(Boolean).join('\n'),
      progress: main.state === 'working' || main.state === 'blocked' ? main.progress : undefined,
      disagrees: fromHooks && disagreement(main.state, hostedState(h)),
    };
  }
  if (p.progress) {
    const g = p.progress;
    const text = g.state === 'indeterminate' ? 'busy' : `${g.state === 'normal' ? 'progress' : g.state}${g.value !== undefined ? ` ${g.value}%` : ''}`;
    return {
      lead: 'program',
      text,
      full: [PROGRAM_SOURCE, hooks, `OSC 9;4 · ${formatAgo(g.at, now)}`].filter(Boolean).join('\n'),
      progress: g.state === 'indeterminate' ? undefined : g.value,
      disagrees: false,
    };
  }
  if (p.prompt) {
    const m = p.prompt;
    const text = m.mark === 'C' ? 'a command runs' : m.mark === 'D' ? `command finished${m.exit !== undefined ? ` with ${m.exit}` : ''}` : 'at a prompt';
    return {
      lead: 'shell',
      text,
      full: [PROGRAM_SOURCE, hooks, `OSC 133 ${m.mark} · ${formatAgo(m.at, now)}`].filter(Boolean).join('\n'),
      progress: undefined,
      disagrees: false,
    };
  }
  return null;
}

function metricsTooltip(s: Session, cost: number | null, now: number): string {
  const c = s.context;
  const lines: string[] = [];
  if (c && c.now > 0) {
    const limit = contextWindow(s);
    lines.push(
      `Context: ${compact(c.now)}${
        limit
          ? ` of ${compact(limit.size)} tokens (${Math.round((100 * c.now) / limit.size)}%)${
              limit.assumed ? '; the limit is assumed, Claude Code does not record it (200K, or 1M once a session has held more)' : ''
            }`
          : ' tokens; the context limit is not reported'
      }`,
    );
    lines.push(
      `  input of the latest reply, not lifetime usage${c.first > 0 ? ` · at start ${compact(c.first)}` : ''}${
        c.peak > 0 ? ` · peak ${compact(c.peak)}` : ''
      }`,
    );
  } else {
    lines.push('Context: not recorded yet');
  }
  if (c) lines.push(`Compactions: ${c.compactions} (seen in the indexed transcript; missing or copied history can affect the count)`);
  const cache = cacheState(s, now);
  if (cache) {
    const life = cache.ttl >= 3600 ? `${cache.ttl / 3600} h` : `${cache.ttl / 60} min`;
    if (cache.assumed) {
      lines.push(
        cache.warm
          ? `Cache: probably warm for another ${runningFor(now, cache.until)}. Codex records no cache lifetime; a request within ${life} of the last one is usually still served from the cache`
          : `Cache: unknown. Codex records no cache lifetime, and the last request was over ${life} ago; after hours of pause the cache is often gone`,
      );
    } else {
      lines.push(
        cache.warm
          ? `Cache: warm for another ${runningFor(now, cache.until)} (${life} cache, refreshed by every request)`
          : `Cache: cold for ${runningFor(cache.until, now)}. Waking the session up writes about ${compact(c?.now ?? 0)} tokens to the cache again`,
      );
    }
    if (c?.coldWakeups) lines.push(`Cold wakeups so far: ${c.coldWakeups} · ${compact(c.coldTokens ?? 0)} tokens read uncached`);
  }
  if (s.usageKnown && s.usage) {
    lines.push(`Lifetime tokens: ${compact(s.usage.input)} in${s.usage.cached > 0 ? ` (${compact(s.usage.cached)} cached)` : ''} · ${compact(s.usage.output)} out`);
  }
  lines.push(
    cost === null
      ? 'Cost: no estimate (usage or model pricing is not supported)'
      : `Cost: ≈ $${cost.toFixed(2)} at standard API rates, across compactions; not a subscription bill`,
  );
  if (s.model) lines.push(`Model: ${s.model}`);
  if (now - s.modified > STALE_MS) lines.push('Transcript last changed over 5 minutes ago: the figures may be old');
  return lines.join('\n');
}

export function SessionFigures({ session: s, cache: withCache = true }: { session: Session; cache?: boolean }) {
  const c = s.context;
  const known = !!c && c.now > 0;
  const limit = known ? contextWindow(s) : null;
  const pct = known && limit ? Math.round((100 * c.now) / limit.size) : null;
  const cost = estimatedCost(s);
  const now = Date.now();
  const cache = withCache ? cacheState(s, now) : null;
  const shownCache = !!cache && (cache.warm || !cache.assumed);
  if (!known && cost === null && !c?.compactions && !cache) return null;
  return (
    <span className="hs-metrics" aria-label="Session metrics" title={metricsTooltip(s, cost, now)}>
      {known && (
        <span
          className={`hs-ctx${pct !== null && pct >= 80 ? ' high' : ''}`}
          style={{ ['--used' as string]: `${Math.min(100, pct ?? 0)}%` }}
        >
          {compact(c.now)}
        </span>
      )}
      {(shownCache || !!c?.compactions || cost !== null) && (
        <span className="hs-figures">
          {cache &&
            (cache.warm ? (
              <span className="hs-metric-cache">
                <Flame size={10} aria-label={cache.assumed ? 'cache probably warm for' : 'cache warm for'} />
                {cache.assumed ? '~' : ''}
                {runningFor(now, cache.until)}
              </span>
            ) : (
              !cache.assumed && <span className="hs-metric-cache cold">cold</span>
            ))}
          {!!c?.compactions && <span>↻ {c.compactions}</span>}
          {cost !== null && <span>${cost.toFixed(2)}</span>}
        </span>
      )}
    </span>
  );
}

/** What a live session has used, for the grid card's strip and the window header's chip. */
export interface SessionMetrics {
  used: number | null;
  limit: number | null;
  pct: number | null;
  cost: number | null;
  cache: { warm: boolean; text: string } | null;
  compactions: number;
  model: string;
  tokensIn: number | null;
  tokensOut: number | null;
  time: string;
  tooltip: string;
}

export function sessionMetrics(h: Hosted, s: Session | undefined, now: number): SessionMetrics {
  const c = s?.context;
  const used = c && c.now > 0 ? c.now : null;
  const limit = s && used ? contextWindow(s)?.size ?? null : null;
  const cache = s && !h.exit ? cacheState(s, now) : null;
  const cost = s ? estimatedCost(s) : null;
  return {
    used,
    limit,
    pct: used && limit ? Math.min(100, Math.round((100 * used) / limit)) : null,
    cost,
    cache: cache && (cache.warm || !cache.assumed)
      ? { warm: cache.warm, text: cache.warm ? `${cache.assumed ? '~' : ''}${runningFor(now, cache.until)}` : 'cold' }
      : null,
    compactions: c?.compactions ?? 0,
    model: s?.model ? s.model.replace(/^claude-/, '').replace(/-\d{8}$/, '') : '',
    tokensIn: s?.usageKnown ? s.usage.input : null,
    tokensOut: s?.usageKnown ? s.usage.output : null,
    time: runningFor(h.started, now),
    tooltip: s ? metricsTooltip(s, cost, now) : '',
  };
}

/** The grid card's strip: context on one line, time, cost, cache and compactions on the next, model and tokens at its end. */
export function CardMetrics({ m }: { m: SessionMetrics }) {
  return (
    <span className="sg-metrics" title={m.tooltip || undefined}>
      {m.used !== null && (
        <span className="sg-metrics-context">
          <span className="sg-metrics-label">Context</span>
          <span className={`sg-metrics-bar${m.pct !== null && m.pct >= 80 ? ' high' : ''}`}>
            <span style={{ width: `${m.pct ?? 0}%` }} />
          </span>
          <span className={`sg-metrics-value${m.pct !== null && m.pct >= 80 ? ' high' : ''}`}>
            {compact(m.used)}
            {m.limit ? ` / ${compact(m.limit)}` : ''}
            {m.pct !== null ? ` · ${m.pct}%` : ''}
          </span>
        </span>
      )}
      <span className="sg-metrics-figures">
        <Figure icon={<Timer size={10} />} value={m.time} title="Running for" />
        {m.cost !== null && <Figure icon={<Coins size={10} />} value={`$${m.cost.toFixed(2)}`} title="Estimated cost" />}
        {m.cache && <Figure icon={<Flame size={10} />} value={m.cache.text} tone={m.cache.warm ? 'ember' : 'faint'} title="Prompt cache" />}
        {m.compactions > 0 && <Figure icon={<RefreshCw size={10} />} value={String(m.compactions)} title="Compactions" />}
        <span className="sg-metrics-spacer" />
        {(m.model || m.tokensIn !== null) && (
          <span className="sg-metrics-model">
            {[m.model, m.tokensIn !== null ? `${compact(m.tokensIn)} in` : '', m.tokensOut !== null ? `${compact(m.tokensOut)} out` : '']
              .filter(Boolean)
              .join(' · ')}
          </span>
        )}
      </span>
    </span>
  );
}

/** A short card's figures: a small context bar with its percent, cost and time. */
export function ShortFigures({ m, branch }: { m: SessionMetrics; branch?: string }) {
  const high = m.pct !== null && m.pct >= 80;
  return (
    <span className="sg-short-figures" title={m.tooltip || undefined}>
      {m.pct !== null && (
        <span className="sg-short-context" title="Context">
          <span className={`sg-metrics-bar${high ? ' high' : ''}`}>
            <span style={{ width: `${m.pct}%` }} />
          </span>
          <span className={`sg-metrics-value${high ? ' high' : ''}`}>{m.pct}%</span>
        </span>
      )}
      {m.cost !== null && <Figure icon={<Coins size={10} />} value={`$${m.cost.toFixed(2)}`} title="Estimated cost" />}
      <Figure icon={<Timer size={10} />} value={m.time} title="Running for" />
      {branch && (
        <span className="sg-short-branch" title={`Worktree / branch: ${branch}`}>
          <GitBranch size={10} aria-hidden="true" />
          {branch}
        </span>
      )}
    </span>
  );
}

function Figure({ icon, value, title, tone }: { icon: ReactNode; value: string; title: string; tone?: 'ember' | 'faint' }) {
  return (
    <span className={`sg-figure${tone ? ` ${tone}` : ''}`} title={title}>
      {icon}
      {value}
    </span>
  );
}

/** The window header's chip: context with a small bar, then time, cost, cache and compactions, set apart by thin rules. */
export function HeaderFigures({ m }: { m: SessionMetrics }) {
  const parts: ReactNode[] = [];
  if (m.used !== null) {
    parts.push(
      <span key="ctx" className="sg-chip-part ctx">
        <span className="sg-chip-label">ctx</span>
        <span className={`sg-chip-bar${m.pct !== null && m.pct >= 80 ? ' high' : ''}`}>
          <span style={{ width: `${m.pct ?? 0}%` }} />
        </span>
        <strong>{compact(m.used)}</strong>
        {m.limit ? <span className="sg-chip-faint">/ {compact(m.limit)}</span> : null}
      </span>,
    );
  }
  parts.push(
    <span key="time" className="sg-chip-part time" title="Running for">
      <Timer size={11} />
      <strong>{m.time}</strong>
    </span>,
  );
  if (m.cost !== null) {
    parts.push(
      <span key="cost" className="sg-chip-part cost" title="Estimated cost">
        <Coins size={11} />
        <strong>${m.cost.toFixed(2)}</strong>
      </span>,
    );
  }
  if (m.cache) {
    parts.push(
      <span key="cache" className={`sg-chip-part cache${m.cache.warm ? ' ember' : ''}`} title="Prompt cache">
        <Flame size={11} />
        <strong>{m.cache.text}</strong>
        {m.cache.warm && <span className="sg-chip-faint">cache</span>}
      </span>,
    );
  }
  if (m.compactions > 0) {
    parts.push(
      <span key="compact" className="sg-chip-part compactions" title="Compactions">
        <RefreshCw size={11} />
        <strong>{m.compactions}</strong>
      </span>,
    );
  }
  const tip = [m.tooltip, [m.model, m.tokensIn !== null ? `${compact(m.tokensIn)} in · ${compact(m.tokensOut ?? 0)} out` : ''].filter(Boolean).join(' · ')]
    .filter(Boolean)
    .join('\n');
  return (
    <span className="sg-chip" title={tip || undefined}>
      {parts}
    </span>
  );
}

const LAUNCH_ACCESS = new Map<string, [LucideIcon, string]>([
  ['workspace-write', [FolderPen, 'Workspace write access']],
  ['read-only', [FolderLock, 'Read-only access']],
  ['unix sockets', [Cable, 'Unix sockets enabled']],
  ['ports', [Network, 'Listening on TCP ports enabled at launch']],
]);

/** The launch permissions badge, as `LaunchPermissions` draws it in a Live row's meter column. */
export function LaunchPermissionsBadge({ mode }: { mode: string }) {
  const full = `Permissions at launch · ${mode}`;
  const [rights, review] = mode.split(' (', 1)[0].split(' · ');
  const icons: [LucideIcon, string][] = rights
    .split(' + ')
    .map((part) => LAUNCH_ACCESS.get(part) ?? [ShieldQuestion, part]);
  if (review === 'automatic approval review') icons.push([ShieldCheck, 'Automatic approval review']);
  else if (review === 'operator review requested') icons.push([UserRound, 'Operator review requested']);
  else if (review) icons.push([ShieldQuestion, review]);
  const routine = mode.endsWith(
    ", implementers always ask the operator). Codex's managed policy can override this",
  );
  if (
    (review === 'operator review requested' && !routine) ||
    mode.includes('unix sockets refused:') ||
    mode.includes('auto-mode roots not used:')
  ) {
    icons.push([ShieldAlert, 'Launch restriction']);
  }
  return (
    <span className="hs-permissions" role="img" aria-label={full} title={full}>
      {icons.map(([Icon, hint], i) => (
        <span key={i} className={Icon === ShieldAlert ? 'warning' : undefined} title={`${hint}\n${full}`}>
          <Icon size={13} aria-hidden="true" />
        </span>
      ))}
    </span>
  );
}

/**
 * Mirrors `HostedRow` (`src/components/SessionRow.tsx`) using only exports available
 * in `@agent-mcr/host` v0, so updated plugin bundles run in the installed app without a host rebuild.
 */
export function GridHostedRow({
  hosted: h,
  label,
  tooltip = label,
  session,
  summary,
  before,
  after,
  under,
  badge,
}: {
  hosted: Hosted;
  label: string;
  tooltip?: string;
  session?: Session;
  summary?: { lead: string; text: string; full: string } | null;
  before?: ReactNode;
  after?: ReactNode;
  under?: ReactNode;
  /** Stands where the state badge does (a card's badge and buttons) */
  badge?: ReactNode;
}) {
  const now = Date.now();
  const state = hostedState(h);
  const mark = stateMark(h, now);
  const detail = hostedDetail(h);
  const refs = h.harness?.refs ?? [];
  const hint = programHint(h, now);
  // Codex is the agent the host puts behind a sandbox launch guard; its row carries the permissions badge.
  const profile = h.harness?.profile || h.meta.profile || '';
  const mode = !h.exit && profile === 'codex' ? h.harness?.effectiveMode : undefined;
  return (
    <>
      <span className="hs-item-text">
        <strong title={tooltip}>
          {before}
          <AgentMark profile={h.harness?.profile || h.meta.profile || ''} /> {label}
          {after}
        </strong>
        {under}
        {mode && (
          <small className="hs-permission-detail" aria-hidden="true">
            Permissions at launch · {mode}
          </small>
        )}
        {detail && <small>{detail}</small>}
        {asksOperator(h) && h.harness?.attention && <small className="hs-needs">{h.harness.attention.text}</small>}
        {noticeText(h) && <small className="hs-notice">{noticeText(h)}</small>}
        {!h.exit &&
          (h.waits ?? []).map((w) => (
            <small
              key={w.id}
              className={`hs-wait${w.overdue ? ' overdue' : ''}`}
              title={`Registered by the session ${formatAge(w.since)}: ${w.kind}${w.ref ? ` · ${w.ref}` : ''}\n${
                w.overdue
                  ? `Expected to be over ${formatAge(w.expectBy)}${
                      w.escalated ? `; ${w.escalated === 'operator' ? 'you were' : 'its supervisor was'} told` : ''
                    }`
                  : `Expected to be over ${formatUntil(w.expectBy, now)}`
              }`}
            >
              <Hourglass size={10} /> waits for {w.on}
              {w.overdue ? ' · late' : ''}
            </small>
          ))}
        {!h.exit && refs.length > 0 && (
          <small className="hs-work-refs" title={`Work items of this session: ${refs.join(', ')}`}>
            on {refs.join(', ')}
          </small>
        )}
        {summary?.text && (
          <small className="hs-status" title={summary.full || undefined}>
            {summary.text}
          </small>
        )}
        {hint && (
          <small className={`hs-program${hint.disagrees ? ' disagrees' : ''}`} title={hint.full}>
            <span className="hs-program-lead">{hint.lead}</span>
            <span className="hs-program-says">reports</span>
            {hint.progress !== undefined && (
              <span
                className="hs-program-bar"
                role="progressbar"
                aria-label={`${hint.lead} reports ${hint.progress}%`}
                aria-valuenow={hint.progress}
                aria-valuemin={0}
                aria-valuemax={100}
              >
                <span style={{ width: `${hint.progress}%` }} />
              </span>
            )}
            <span className="hs-program-text">{hint.text}</span>
          </small>
        )}
      </span>
      <span className="hs-meters">
        {badge ?? (
          <span className={`hs-state ${mark.kind}`}>
            {mark.kind === 'done' ? (
              <Check size={10} strokeWidth={3} aria-label={STATE_LABEL[state]} />
            ) : (
              <span className={`hs-dot ${state}`} aria-label={STATE_LABEL[state]} />
            )}
            <span className="hs-state-text">{mark.label}</span>
          </span>
        )}
        {session && <SessionFigures session={session} cache={!h.exit} />}
        {mode && <LaunchPermissionsBadge mode={mode} />}
      </span>
    </>
  );
}
