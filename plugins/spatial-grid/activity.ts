import type { SessionEvent } from '@lambda-house/journal';

/** How many of an agent's latest actions a grid card shows while it works. */
export const RECENT_ACTIONS = 4;

const base = (path: string) => path.replace(/\/+$/, '').split('/').pop() || path;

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

const SHELL = /^(bash|shell|exec_command|local_shell|shell_command|unified_exec)$/i;
const TESTS = /\b(vitest|jest|pytest|playwright test|(npm|pnpm|yarn|bun)( run)? test|(cargo|go|make)( \S+)* test)\b/;
const BUILD = /\b(tsc|vite build|xcodebuild|(npm|pnpm|yarn|bun)( run)? build\S*|cargo( \S+)* (build|clippy|check)|go build|make)\b/;
/** The tools of Agent MCR by which one agent works with others */
const AGENTS = /^(mcr|supervisor|agent-mcr(-supervisor)?)$/;
const MEMORY = /^(mcr|teob)-memory$/;

/** "claude_ai_Atlassian_MCP" is Atlassian, "plugin_design_figma" is Figma */
function serverName(server: string): string {
  const name = server.replace(/^claude_ai_/, '').replace(/^plugin_[^_]+_/, '').replace(/_MCP$/i, '').replace(/[_-]+/g, ' ');
  return name.charAt(0).toUpperCase() + name.slice(1);
}

/**
 * One tool call from a transcript in plain words: "Running tests", "Editing gridParts.tsx". Never a
 * tool's name, its arguments or a command line. Null for what is not a tool call or has no plain words.
 */
export function describeAction(e: Pick<SessionEvent, 'kind' | 'text' | 'tool'>): string | null {
  if (e.kind !== 'tool' || !e.tool) return null;
  const tool = e.tool;
  const mcp = /^mcp__(.+?)__(.+)$/.exec(tool);
  if (mcp) return AGENTS.test(mcp[1]) ? 'Working with an agent' : MEMORY.test(mcp[1]) ? 'Using its memory' : `Using ${serverName(mcp[1])}`;
  const input = parse(e.text);
  const path = str(input.file_path) || str(input.notebook_path) || str(input.path);
  const file = path ? base(path) : '';
  if (SHELL.test(tool)) {
    const command = str(input.command) || str(input.cmd);
    return TESTS.test(command) ? 'Running tests' : BUILD.test(command) ? 'Building' : 'Running a command';
  }
  if (/^(edit|write|multiedit|notebookedit|apply_patch)$/i.test(tool)) {
    const patched = /\*\*\* (?:Update|Add|Delete) File: ([^\n\\"]+)/.exec(e.text)?.[1];
    const name = file || (patched ? base(patched.trim()) : '');
    return name ? `Editing ${name}` : 'Editing files';
  }
  if (/^(read|notebookread|view_image)$/i.test(tool)) return file ? `Reading ${file}` : 'Reading a file';
  if (/^(grep|glob|ls)$/i.test(tool)) return 'Searching the code';
  if (/^web_?search$/i.test(tool)) return 'Searching the web';
  if (/^web_?fetch$/i.test(tool)) return 'Reading a web page';
  if (/^(agent|task|sendmessage|spawn_agent|send_input|wait_agent)$/i.test(tool)) return 'Working with an agent';
  return null;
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
