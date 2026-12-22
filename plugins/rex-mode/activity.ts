import type { SessionEvent } from '@lambda-house/journal';

/** How many of an agent's latest actions a grid card shows while it works. */
export const RECENT_ACTIONS = 4;

const base = (path: string) => path.replace(/\/+$/, '').split('/').pop() || path;
const oneLine = (text: string, max = 80) => {
  const line = text.replace(/\s+/g, ' ').trim();
  return line.length > max ? `${line.slice(0, max - 1)}…` : line;
};

function parse(text: string): Record<string, unknown> {
  try {
    let value: unknown = JSON.parse(text);
    // Codex passes its arguments as a JSON string inside the record
    if (typeof value === 'string') value = JSON.parse(value);
    return value && typeof value === 'object' ? (value as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

const str = (v: unknown) => (typeof v === 'string' ? v : Array.isArray(v) ? v.filter((x) => typeof x === 'string').join(' ') : '');

/**
 * One tool call from a transcript, as a short line of what the agent did: "Edit gridParts.tsx",
 * "Bash npm test", "Grep needsYou". Null for an event that is not a tool call.
 */
export function describeAction(e: Pick<SessionEvent, 'kind' | 'text' | 'tool'>): string | null {
  if (e.kind !== 'tool' || !e.tool) return null;
  const input = parse(e.text);
  const mcp = /^mcp__(.+?)__(.+)$/.exec(e.tool);
  const name = mcp ? `${mcp[1]} · ${mcp[2]}` : e.tool;
  const file = str(input.file_path) || str(input.notebook_path) || str(input.path);
  const command = str(input.command) || str(input.cmd);
  // A search names what it looks for before where; a file call names the file; a shell call its command
  const what =
    str(input.pattern) || (file ? base(file) : '') || command ||
    str(input.query) || str(input.description) || str(input.url) || str(input.prompt) || str(input.skill);
  return oneLine(what ? `${name} ${what}` : name);
}

/**
 * The latest actions of the turn that runs now, newest first: those since the newest user message. The
 * index can lag behind that message, so nothing up to `after`, when the last turn ended (ms), counts either.
 */
export function recentActions(
  events: Array<Pick<SessionEvent, 'kind' | 'text' | 'tool'> & { at?: string }>,
  count = RECENT_ACTIONS,
  after = 0,
): string[] {
  const out: string[] = [];
  for (let i = events.length - 1; i >= 0 && out.length < count; i -= 1) {
    if (events[i].kind === 'user' || Date.parse(events[i].at ?? '') <= after) break;
    const line = describeAction(events[i]);
    if (line) out.push(line);
  }
  return out;
}
