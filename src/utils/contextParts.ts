import type { Session } from './sessions';

// What fills a session's context (MCR-47), as the Sessions index records it
// beyond the journal's `ContextStats`: `sessions.rs` `Context` and
// `StartParts`. Sizes are bytes of what the transcript holds, never tokens:
// a transcript records tokens per response, not per part.

/** Tools listed by name only: how many, and the bytes of their names */
export interface Listed { count: number; bytes: number }

/** What a Claude Code session started with; all empty for an agent that records none of it */
export interface StartParts {
  system: number;
  tools: Record<string, number>;
  toolsNow: number; toolBytesNow: number;
  deferred: Record<string, Listed>;
  skillsListed: number; skills: Record<string, number>;
  skillListings: number; skillBytesSent: number;
  mcpInstructions: Record<string, number>;
  files: Record<string, number>;
  agents: number;
}

export interface ContextParts {
  /** Responses of the main conversation, and their input sides added up */
  responses: number; contextSum: number;
  /** Those that read more than `LARGE_CONTEXT`, and their input sides added up */
  largeResponses: number; largeSum: number;
  /** Bytes each tool returned since the latest compaction */
  held: Record<string, number>;
  /** Per tool, `held` added up at every response: what its output cost to read again */
  carried: Record<string, number>;
  start: StartParts;
}

/** A response that read more than this counts as large (`sessions.rs` `LARGE_CONTEXT`) */
export const LARGE_CONTEXT = 200_000;

const NO_START: StartParts = {
  system: 0, tools: {}, toolsNow: 0, toolBytesNow: 0, deferred: {}, skillsListed: 0, skills: {},
  skillListings: 0, skillBytesSent: 0, mcpInstructions: {}, files: {}, agents: 0,
};

/** The index's figures for a session; zeros where an older entry or another agent has none */
export function contextParts(s: Pick<Session, 'context'>): ContextParts {
  const c = (s.context ?? {}) as Partial<ContextParts>;
  return {
    responses: c.responses ?? 0, contextSum: c.contextSum ?? 0, largeResponses: c.largeResponses ?? 0, largeSum: c.largeSum ?? 0,
    held: c.held ?? {}, carried: c.carried ?? {}, start: { ...NO_START, ...c.start },
  };
}

const sum = (values: number[]) => values.reduce((a, b) => a + b, 0);
const bySize = <T extends { bytes: number; name: string }>(rows: T[]) => rows.sort((a, b) => b.bytes - a.bytes || a.name.localeCompare(b.name));

/** The server of a tool name: `mcp__<server>__<tool>`, else the agent's own */
export function toolServer(name: string): string {
  const rest = name.startsWith('mcp__') ? name.slice(5) : '';
  const end = rest.indexOf('__');
  return end > 0 ? rest.slice(0, end) : 'built-in';
}

/** The plugin a skill comes from: what stands before the colon of `plugin:skill` */
export function skillSource(name: string): string {
  const at = name.indexOf(':');
  return at > 0 ? name.slice(0, at) : 'own and built-in';
}

export interface PartRow { name: string; bytes: number; count?: number }
export interface StartGroup extends PartRow { key: string; rows: PartRow[] }

function grouped(sizes: Record<string, number>, group: (name: string) => string): PartRow[] {
  const rows = new Map<string, PartRow>();
  for (const [name, bytes] of Object.entries(sizes)) {
    const key = group(name);
    const row = rows.get(key) ?? { name: key, bytes: 0, count: 0 };
    row.bytes += bytes; row.count = (row.count ?? 0) + 1;
    rows.set(key, row);
  }
  return bySize([...rows.values()]);
}

/**
 * The start by part, largest first, each with what it consists of: tool
 * definitions and tool names by server, the skill listing by plugin, MCP
 * instructions by server, instruction files by file. A part of no size is
 * left out; an empty list means the transcript recorded none.
 */
export function startGroups(start: StartParts): StartGroup[] {
  const plain = (sizes: Record<string, number>): PartRow[] => bySize(Object.entries(sizes).map(([name, bytes]) => ({ name, bytes })));
  const groups: StartGroup[] = [
    { key: 'tools', name: 'Tool definitions', rows: grouped(start.tools, toolServer), bytes: 0 },
    { key: 'skills', name: 'Skill listing', rows: grouped(start.skills, skillSource), bytes: 0 },
    { key: 'system', name: 'System prompt', rows: [], bytes: start.system },
    { key: 'deferred', name: 'Tool names', rows: bySize(Object.entries(start.deferred).map(([name, l]) => ({ name, bytes: l.bytes, count: l.count }))), bytes: 0 },
    { key: 'mcp', name: 'MCP instructions', rows: plain(start.mcpInstructions), bytes: 0 },
    { key: 'files', name: 'Instruction files', rows: plain(start.files), bytes: 0 },
    { key: 'agents', name: 'Agent listing', rows: [], bytes: start.agents },
  ];
  for (const g of groups) {
    if (g.rows.length) { g.bytes = sum(g.rows.map(r => r.bytes)); g.count = sum(g.rows.map(r => r.count ?? 1)); }
  }
  // The listing names more skills than it has entries for when it was cut short
  const skills = groups[1];
  if (skills.rows.length && start.skillsListed) skills.count = start.skillsListed;
  return bySize(groups.filter(g => g.bytes > 0));
}

/** Skills the listing named that were never invoked, largest entry first */
export function unusedSkills(start: StartParts, invoked: Record<string, number>): PartRow[] {
  return bySize(Object.entries(start.skills).filter(([name]) => !invoked[name] && name !== '(other)').map(([name, bytes]) => ({ name, bytes })));
}

/**
 * MCP servers the session started with (definitions, names or instructions)
 * whose tools it never called, with what each put into the start.
 */
export function unusedServers(start: StartParts, calls: Record<string, number>): PartRow[] {
  const used = new Set(Object.entries(calls).filter(([, n]) => n > 0).map(([name]) => toolServer(name)));
  const servers = new Map<string, number>();
  const add = (server: string, bytes: number) => { if (server !== 'built-in' && server !== '(other)') servers.set(server, (servers.get(server) ?? 0) + bytes); };
  for (const [name, bytes] of Object.entries(start.tools)) add(toolServer(name), bytes);
  for (const [server, listed] of Object.entries(start.deferred)) add(server, listed.bytes);
  // A server's instructions are under the name it shows (`claude.ai Claude Docs`), its tools under
  // the name in `mcp__…__` (`claude_ai_Claude_Docs`): the same server when letters and digits agree
  const plain = (name: string) => name.toLowerCase().replace(/[^a-z0-9]/g, '');
  for (const [shown, bytes] of Object.entries(start.mcpInstructions)) {
    add([...servers.keys()].find(server => plain(server) === plain(shown)) ?? shown, bytes);
  }
  const usedPlain = new Set([...used].map(plain));
  return bySize([...servers].filter(([server]) => !usedPlain.has(plain(server))).map(([name, bytes]) => ({ name, bytes })));
}

/** The context an average response read; 0 before the first */
export const averageContext = (p: ContextParts) => p.responses > 0 ? Math.round(p.contextSum / p.responses) : 0;

/** Bytes of a list of rows */
export const totalBytes = (rows: PartRow[]) => sum(rows.map(r => r.bytes));

/** One running session in the table of all of them */
export interface UsageRow {
  id: string; name: string;
  /** Tokens: at the first response, now, an average response, the peak */
  first: number; now: number; average: number; peak: number;
  compactions: number; coldWakeups: number; coldTokens: number;
  /** All the input its responses read, added up: what its context cost follows */
  read: number;
  cost: number | null;
}

/**
 * The sessions the index has figures for, dearest first: by estimated cost
 * where there is one, then by the input their responses read. `cost` is the
 * caller's estimate (`estimatedCost`), null where none can be made.
 */
export function usageRows(sessions: { id: string; name: string; session: Session; cost: number | null }[]): UsageRow[] {
  return sessions.map(({ id, name, session, cost }) => {
    const c = session.context;
    const parts = contextParts(session);
    return {
      id, name, cost, first: c?.first ?? 0, now: c?.now ?? 0, average: averageContext(parts), peak: c?.peak ?? 0,
      compactions: c?.compactions ?? 0, coldWakeups: c?.coldWakeups ?? 0, coldTokens: c?.coldTokens ?? 0,
      // An entry from before MCR-47 has no sum: the input its usage records is the same figure
      read: parts.contextSum || session.usage?.input || 0,
    };
  }).sort((a, b) => (b.cost ?? -1) - (a.cost ?? -1) || b.read - a.read || a.name.localeCompare(b.name));
}

/** The rows added up; `cost` is of the sessions that have an estimate, `priced` says how many */
export function usageTotals(rows: UsageRow[]) {
  const priced = rows.filter(r => r.cost !== null);
  return {
    sessions: rows.length, priced: priced.length, cost: sum(priced.map(r => r.cost ?? 0)),
    now: sum(rows.map(r => r.now)), first: sum(rows.map(r => r.first)), read: sum(rows.map(r => r.read)),
    compactions: sum(rows.map(r => r.compactions)), coldWakeups: sum(rows.map(r => r.coldWakeups)), coldTokens: sum(rows.map(r => r.coldTokens)),
  };
}
