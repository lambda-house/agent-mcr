import { createContext, useCallback, useEffect, useMemo, useState } from 'react';
import { hostedState, type Hosted } from '@agent-mcr/host';
import { asksOperator } from './liveRow';

/** What is remembered of a session's last finished turn. */
export interface ResultRecord {
  /** The done report it handed in: the service drops the mark once it is seen, so it is kept here */
  report?: { at: number; text: string };
  /** The turn that report ended */
  turn?: number;
  /** The turn whose result the person has opened */
  seen?: number;
}

/** A finished agent: whether it said it is done, what came out, and whether that was opened. */
export interface Result {
  outcome: 'done' | 'stopped';
  /** Two or three lines for the card, plain */
  short: string;
  /** The whole of it, markdown: the report first, the last message under it */
  full: string;
  fresh: boolean;
}

export const Results = createContext<Record<string, Result>>({});

const KEY = 'spatial-grid.results';
const SHORT_MAX = 200;

const plain = (line: string) =>
  line
    .replace(/^\s*(>\s*)*([-*+]\s+(\[[ x]\]\s+)?|\d+[.)]\s+)?/i, '')
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/\*\*|__|\*|`/g, '')
    .trim();

/**
 * The first sentences that say something: no headings, code or tables, no leading "Done:", no line
 * that only leads in. Where nothing is left, the first line as it is.
 */
export function resultLines(text: string): string {
  const lines = text.replace(/^\s*(```|~~~)[\s\S]*?(^\s*\1|$(?![\s\S]))/gm, '').split('\n');
  const kept: string[] = [];
  let length = 0;
  for (const raw of lines) {
    const line = raw.trim();
    if (!line || /^(#{1,6}\s|\||[-=*_]{3,}$)/.test(line)) continue;
    const said = plain(line).replace(/^done\s*[:.!—–-]\s*/i, '').replace(/^done$/i, '');
    if (!said) continue;
    if (!kept.length && (said.endsWith(':') || (said.split(/\s+/).length <= 3 && !/\d/.test(said)))) continue;
    kept.push(said);
    length += said.length + 1;
    if (length >= SHORT_MAX) break;
  }
  const out = kept.join(' ') || plain(lines.find((l) => l.trim())?.trim().replace(/^#{1,6}\s+/, '') ?? '');
  return out.length > SHORT_MAX ? `${out.slice(0, SHORT_MAX - 1).trimEnd()}…` : out;
}

const turnOf = (h: Hosted) => h.harness?.lastMessageAt || h.harness?.since || 0;
const idle = (h: Hosted) => !h.exit && hostedState(h) === 'idle';

/** The records after what the sessions show now; the same object when nothing changed. */
export function advance(records: Record<string, ResultRecord>, sessions: Hosted[]): Record<string, ResultRecord> {
  let out = records;
  for (const h of sessions) {
    const before = records[h.id] ?? {};
    let next = before;
    const mark = h.harness?.attention;
    if (mark?.report === 'done') {
      if (next.report?.at !== mark.since) next = { ...next, report: { at: mark.since, text: mark.text.replace(/^Done: /, '') }, turn: undefined };
    } else if (hostedState(h) === 'working' && next.turn !== undefined) {
      // A new turn: the last report is not about it
      next = { seen: next.seen };
    }
    if (next.report && next.turn === undefined && idle(h)) next = { ...next, turn: turnOf(h) };
    if (next !== before) out = { ...out, [h.id]: next };
  }
  return out;
}

export function resultOf(h: Hosted, record: ResultRecord = {}): Result | null {
  if (!idle(h) || asksOperator(h)) return null;
  const turn = turnOf(h);
  const report = record.report && (record.turn === undefined || record.turn === turn) ? record.report.text.trim() : '';
  const last = h.harness?.lastMessage?.trim() ?? '';
  if (!report && !last) return null;
  return {
    outcome: report ? 'done' : 'stopped',
    short: resultLines(report || last),
    full: report && last && last !== report ? `${report}\n\n---\n\n**Last message**\n\n${last}` : report || last,
    fresh: record.seen !== turn,
  };
}

const number = (v: unknown) => v === undefined || typeof v === 'number';

/** What was kept, without the records of another shape: one of those would throw at every draw. */
export function readRecords(): Record<string, ResultRecord> {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? '{}');
    if (!value || typeof value !== 'object' || Array.isArray(value)) return {};
    return Object.fromEntries(
      Object.entries(value as Record<string, ResultRecord | null>).filter(
        (e): e is [string, ResultRecord] =>
          !!e[1] &&
          typeof e[1] === 'object' &&
          number(e[1].turn) &&
          number(e[1].seen) &&
          (e[1].report === undefined || (typeof e[1].report?.text === 'string' && typeof e[1].report.at === 'number')),
      ),
    );
  } catch {
    return {};
  }
}

/** `open`: the sessions whose terminal is in front of the person, whose results are seen as they come. */
export function useResults(sessions: Hosted[], open: string[]) {
  const [stored, setStored] = useState(readRecords);
  const records = useMemo(() => advance(stored, sessions), [stored, sessions]);
  useEffect(() => {
    if (records === stored) return;
    setStored(records);
  }, [records, stored]);
  const see = useCallback(
    (id: string) => {
      const h = sessions.find((s) => s.id === id);
      if (h && idle(h)) setStored((all) => (all[id]?.seen === turnOf(h) ? all : { ...all, [id]: { ...all[id], seen: turnOf(h) } }));
    },
    [sessions],
  );
  const watching = open.join('\n');
  useEffect(() => {
    watching.split('\n').forEach(see);
  }, [watching, see]);
  useEffect(() => {
    // Only what is listed is kept; nothing is dropped before the first list
    if (!sessions.length) return;
    try {
      localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(Object.entries(records).filter(([id]) => sessions.some((s) => s.id === id)))));
    } catch {
      /* storage full or blocked: kept for this run */
    }
  }, [records, sessions]);
  const results = useMemo(
    () =>
      Object.fromEntries(
        sessions.flatMap((h) => {
          const r = resultOf(h, records[h.id]);
          return r ? [[h.id, r] as const] : [];
        }),
      ),
    [sessions, records],
  );
  return { results, see };
}
