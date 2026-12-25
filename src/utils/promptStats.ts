import { liveSessionLabel, type Hosted, type PromptKind } from './harness';

/** The kinds in the order they are shown, in the person's words */
export const PROMPT_KINDS: [PromptKind, string][] = [
  ['tool', 'Tool or other'],
  ['plan', 'Plan'],
  ['trust', 'Trust at start'],
  ['sandbox', 'Leave the sandbox'],
  ['held', 'Held input box'],
];

export interface PromptSum {
  /** Prompts that ended, and how long they stood together: the sum of the sessions' waits, also where they overlap */
  count: number; ms: number;
  /** Prompts that stand now: in neither of the two above */
  open: number;
  kinds: { kind: PromptKind; label: string; count: number; ms: number }[];
}

export function sumPrompts(sessions: Hosted[]): PromptSum {
  const kinds = PROMPT_KINDS.map(([kind, label]) => {
    const sums = sessions.map(h => h.prompts?.ended[kind]);
    return { kind, label, count: sums.reduce((n, s) => n + (s?.count ?? 0), 0), ms: sums.reduce((n, s) => n + (s?.ms ?? 0), 0) };
  }).filter(k => k.count > 0);
  return {
    count: kinds.reduce((n, k) => n + k.count, 0),
    ms: kinds.reduce((n, k) => n + k.ms, 0),
    open: sessions.reduce((n, h) => n + (h.prompts?.open.length ?? 0), 0),
    kinds,
  };
}

/** One supervisor tree of the list: a round, as far as the list knows one */
export interface PromptTree { id: string; name: string; sessions: Hosted[] }

/**
 * The supervisor trees with more than one session, in the list's order, each named after its top session. A session whose
 * supervisor is no longer listed is a top itself
 */
export function promptTrees(sessions: Hosted[]): PromptTree[] {
  const byId = new Map(sessions.map(h => [h.id, h]));
  const top = (h: Hosted) => {
    const seen = new Set<string>();
    let at = h;
    for (;;) {
      seen.add(at.id);
      const above = byId.get(at.harness?.supervisor ?? '');
      if (!above || seen.has(above.id)) return at;
      at = above;
    }
  };
  const trees = new Map<string, PromptTree>();
  for (const h of sessions) {
    const t = top(h);
    const tree = trees.get(t.id) ?? { id: t.id, name: liveSessionLabel(t), sessions: [] };
    tree.sessions.push(h);
    trees.set(t.id, tree);
  }
  return [...trees.values()].filter(t => t.sessions.length > 1);
}
