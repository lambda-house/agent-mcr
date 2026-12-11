import { describe, expect, it } from 'vitest';
import { averageContext, contextParts, skillSource, startGroups, toolServer, totalBytes, unusedServers, unusedSkills, usageRows, usageTotals, type StartParts } from './contextParts';
import type { Session } from './sessions';

const start: StartParts = {
  system: 19_000,
  tools: { Bash: 4_000, Read: 2_000, 'mcp__claude-artifacts__publish': 5_000, 'mcp__claude-artifacts__guide': 1_000 },
  toolsNow: 9, toolBytesNow: 20_000,
  deferred: { 'home-assistant': { count: 70, bytes: 3_200 }, mcr: { count: 34, bytes: 700 }, 'built-in': { count: 22, bytes: 300 }, claude_ai_Claude_Docs: { count: 8, bytes: 275 } },
  skillsListed: 5, skills: { 'close-out': 400, 'atlassian:catch-up': 700, 'atlassian:assess-release': 800, 'agent-mcr:role': 300 },
  skillListings: 3, skillBytesSent: 6_600,
  mcpInstructions: { mcr: 1_600, 'claude.ai Claude Docs': 1_800, atlassian: 2_600 },
  files: { 'agent-mcr/CLAUDE.md': 8_173, 'memory/MEMORY.md': 2_193 },
  agents: 5_000,
};

describe('what fills a context (MCR-47)', () => {
  it('reads the figures of an index entry, and zeros where there are none', () => {
    const none = contextParts({ context: { now: 1, first: 1, peak: 1, window: 0, compactions: 0, toolBytes: {}, skills: {} } });
    expect(none).toMatchObject({ responses: 0, carried: {}, held: {} });
    expect(startGroups(none.start)).toEqual([]);
    expect(averageContext(none)).toBe(0);
    const some = contextParts({ context: { responses: 4, contextSum: 850_000, start: { system: 5 } } } as unknown as Session);
    expect(averageContext(some)).toBe(212_500);
    // A part the entry does not name is empty, not missing
    expect(some.start).toMatchObject({ system: 5, tools: {}, skills: {}, agents: 0 });
  });

  it('names the server of a tool and the plugin of a skill', () => {
    expect([toolServer('Bash'), toolServer('mcp__mcr__whoami'), toolServer('mcp__home-assistant__light__HassLightSet'), toolServer('mcp__x')]).toEqual(['built-in', 'mcr', 'home-assistant', 'built-in']);
    expect([skillSource('close-out'), skillSource('atlassian:catch-up')]).toEqual(['own and built-in', 'atlassian']);
  });

  it('lists the start by part, largest first, each with what it consists of', () => {
    const groups = startGroups(start);
    expect(groups.map(g => [g.name, g.bytes, g.count])).toEqual([
      ['System prompt', 19_000, undefined],
      ['Tool definitions', 12_000, 4],
      ['Instruction files', 10_366, 2],
      ['MCP instructions', 6_000, 3],
      ['Agent listing', 5_000, undefined],
      ['Tool names', 4_475, 134],
      // The listing named five skills and held an entry for four
      ['Skill listing', 2_200, 5],
    ]);
    expect(totalBytes(groups)).toBe(59_041);
    expect(groups.find(g => g.key === 'tools')?.rows).toEqual([{ name: 'built-in', bytes: 6_000, count: 2 }, { name: 'claude-artifacts', bytes: 6_000, count: 2 }]);
    expect(groups.find(g => g.key === 'skills')?.rows.map(r => [r.name, r.bytes, r.count])).toEqual([['atlassian', 1_500, 2], ['own and built-in', 400, 1], ['agent-mcr', 300, 1]]);
    expect(groups.find(g => g.key === 'deferred')?.rows[0]).toEqual({ name: 'home-assistant', bytes: 3_200, count: 70 });
    // A part of no size is not a row
    expect(startGroups({ ...start, agents: 0, files: {} }).map(g => g.key)).not.toContain('agents');
  });

  it('finds the skills never invoked and the servers never called', () => {
    expect(unusedSkills(start, { 'agent-mcr:role': 2 })).toEqual([{ name: 'atlassian:assess-release', bytes: 800 }, { name: 'atlassian:catch-up', bytes: 700 }, { name: 'close-out', bytes: 400 }]);
    // A server counts with its definitions, its tool names and its instructions, whose name is the shown one
    expect(unusedServers(start, { Bash: 9, mcp__mcr__whoami: 1, mcp__atlassian__getJiraIssue: 0 })).toEqual([
      { name: 'claude-artifacts', bytes: 6_000 },
      { name: 'home-assistant', bytes: 3_200 },
      { name: 'atlassian', bytes: 2_600 },
      { name: 'claude_ai_Claude_Docs', bytes: 2_075 },
    ]);
    expect(unusedServers(start, { 'mcp__claude_ai_Claude_Docs__batch': 1, 'mcp__home-assistant__x': 2, 'mcp__claude-artifacts__guide': 1, mcp__atlassian__discover: 1 })).toEqual([{ name: 'mcr', bytes: 2_300 }]);
  });

  it('lists every session dearest first and adds them up', () => {
    const session = (first: number, now: number, more: object, input = 0) => ({ usage: { input }, context: { now, first, peak: now + 10_000, window: 0, compactions: 1, toolBytes: {}, skills: {}, ...more } }) as unknown as Session;
    const rows = usageRows([
      { id: 'a', name: 'lead', session: session(50_000, 280_000, { responses: 500, contextSum: 103_000_000, coldWakeups: 2, coldTokens: 400_000 }), cost: 80 },
      { id: 'b', name: 'validator', session: session(22_000, 160_000, { responses: 60, contextSum: 6_000_000 }), cost: null },
      { id: 'c', name: 'implementer', session: session(47_000, 100_000, { responses: 200, contextSum: 42_000_000 }), cost: 95.5 },
      // An entry of the index from before these figures: what its usage records stands in for the sum
      { id: 'd', name: 'old', session: session(40_000, 90_000, {}, 9_000_000), cost: null },
    ]);
    expect(rows.map(r => [r.id, r.average, r.read])).toEqual([['c', 210_000, 42_000_000], ['a', 206_000, 103_000_000], ['d', 0, 9_000_000], ['b', 100_000, 6_000_000]]);
    expect(usageTotals(rows)).toEqual({ sessions: 4, priced: 2, cost: 175.5, now: 630_000, first: 159_000, read: 160_000_000, compactions: 4, coldWakeups: 2, coldTokens: 400_000 });
    expect(usageTotals([])).toMatchObject({ sessions: 0, priced: 0, cost: 0 });
  });
});
