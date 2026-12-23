import type { ReactNode } from 'react';

/**
 * A small markdown reader for an agent's result: headings, lists, quotes, fenced code, paragraphs,
 * and inline code, bold, italic and links (shown as text, never followed). It builds React elements
 * only, so nothing in the text is ever read as HTML. The host gives plugins no markdown renderer.
 */
export function Markdown({ text }: { text: string }) {
  return <div className="rex-md">{blocks(text)}</div>;
}

/** What ends a paragraph: the start of another block, by the same rules as `blocks` reads them */
const BLOCK_START = /^(?:\s*(?:```|~~~|>|(?:[-*+]|\d+[.)])\s)| {0,3}#{1,6}\s)/;

function blocks(text: string): ReactNode[] {
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  const out: ReactNode[] = [];
  let i = 0;
  const key = () => out.length;
  while (i < lines.length) {
    const line = lines[i];
    const fence = /^\s*(```|~~~)/.exec(line);
    if (fence) {
      const code: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trimStart().startsWith(fence[1])) code.push(lines[i++]);
      i += 1;
      out.push(
        <pre key={key()}>
          <code>{code.join('\n')}</code>
        </pre>,
      );
      continue;
    }
    const heading = /^ {0,3}(#{1,6})\s+(.*)$/.exec(line);
    if (heading) {
      const level = Math.min(heading[1].length + 2, 6);
      const Tag = `h${level}` as 'h3';
      out.push(<Tag key={key()}>{inline(heading[2])}</Tag>);
      i += 1;
      continue;
    }
    if (/^\s*([-*+]|\d+[.)])\s+/.test(line)) {
      const ordered = /^\s*\d/.test(line);
      const items: string[] = [];
      while (i < lines.length && /^\s*([-*+]|\d+[.)])\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*([-*+]|\d+[.)])\s+/, ''));
        i += 1;
      }
      const List = ordered ? 'ol' : 'ul';
      out.push(
        <List key={key()}>
          {items.map((it, n) => (
            <li key={n}>{inline(it)}</li>
          ))}
        </List>,
      );
      continue;
    }
    if (/^\s*>/.test(line)) {
      const quote: string[] = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) quote.push(lines[i++].replace(/^\s*>\s?/, ''));
      out.push(<blockquote key={key()}>{inline(quote.join(' '))}</blockquote>);
      continue;
    }
    if (!line.trim()) {
      i += 1;
      continue;
    }
    // Always takes the line it is on: a line no branch takes would hang the window
    const para = [lines[i++].trim()];
    while (i < lines.length && lines[i].trim() && !BLOCK_START.test(lines[i])) para.push(lines[i++].trim());
    out.push(<p key={key()}>{inline(para.join(' '))}</p>);
  }
  return out;
}

const INLINE =
  /(`[^`]+`)|(\*\*[^*\s](?:[^*]*[^*\s])?\*\*|__[^_\s](?:[^_]*[^_\s])?__)|(\*[^*\s](?:[^*]*[^*\s])?\*|_[^_\s](?:[^_]*[^_\s])?_)|(\[[^\]]+\]\([^)]*\))/g;

const wordAt = (text: string, i: number) => i >= 0 && i < text.length && /[\p{L}\p{N}_]/u.test(text[i]);

/** Whether the mark at `from` to `to` is part of a word or a sum (`MAX_RETRY_COUNT`, `2*3*4`), not emphasis */
function insideWord(text: string, from: number, to: number): boolean {
  const before = wordAt(text, from - 1);
  const after = wordAt(text, to);
  // Bold may be part of a word (`**Note**s`, `foo**bar**baz`), and scripts without spaces have no
  // other place for it: only a digit beside it makes it a power (`2**n**k`)
  const digitAt = (i: number) => /\p{N}/u.test(text.charAt(i));
  if (text.startsWith('**', from)) return before && after && (digitAt(from - 1) || digitAt(to));
  return before || after;
}

function inline(text: string): ReactNode[] {
  const out: ReactNode[] = [];
  // `at`: up to where the text is out; `look`: from where the next mark is looked for
  let at = 0;
  let look = 0;
  // Where a mark that was no emphasis ended after a word: it opens nothing (`2**n**k and x**n**2`),
  // while one elsewhere may (`x*y (*z*)`)
  const ended = new Set<number>();
  while (at < text.length) {
    INLINE.lastIndex = look;
    const m = INLINE.exec(text);
    if (!m) {
      out.push(text.slice(at));
      break;
    }
    const end = m.index + m[0].length;
    if (m[2] || m[3]) {
      const mark = m[2] ? 2 : 1;
      const closes = ended.has(m.index);
      if (closes || insideWord(text, m.index, end)) {
        if (!closes && wordAt(text, end - mark - 1)) for (let i = end - mark; i < end; i += 1) ended.add(i);
        // Right after the opening mark: the text up to the end may hold code, a link or bold
        look = m.index + mark;
        continue;
      }
    }
    if (m.index > at) out.push(text.slice(at, m.index));
    const t = m[0];
    const k = out.length;
    if (m[1]) out.push(<code key={k}>{t.slice(1, -1)}</code>);
    else if (m[2]) out.push(<strong key={k}>{inline(t.slice(2, -2))}</strong>);
    else if (m[3]) out.push(<em key={k}>{inline(t.slice(1, -1))}</em>);
    else {
      const label = t.slice(1, t.indexOf(']('));
      const href = t.slice(t.indexOf('](') + 2, -1);
      out.push(
        <span key={k} className="rex-md-link" title={href}>
          {inline(label)}
        </span>,
      );
    }
    at = look = end;
  }
  return out;
}
