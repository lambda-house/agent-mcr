import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { posix } from 'node:path';
import MarkdownIt from 'markdown-it';
import { describe, expect, it } from 'vitest';

// docs/ARCHITECTURE.md is the index; each module's decisions, rules and limits
// are in its file in docs/architecture. As one file they had grown to 600 KB
// because every fix added a paragraph (MCR-509).
const INDEX = 'docs/ARCHITECTURE.md';
const INDEX_LIMIT = 12_288;
const DIR = 'docs/architecture';

// Bytes per file. A limit only goes down: lower it when you cut a file.
const LIMITS: Record<string, number> = {
  'agent-contract.md': 13_312,
  'antigravity.md': 9_984,
  'auto-mode.md': 13_056,
  'auto-roots.md': 3_328,
  'backend.md': 3_328,
  'banner-hold.md': 5_120,
  'build.md': 7_936,
  'cockpit.md': 12_800,
  'consent.md': 10_496,
  'context.md': 3_328,
  'delivery.md': 2_816,
  'features.md': 5_632,
  'frontend.md': 12_032,
  'harness-service.md': 8_960,
  'inference.md': 11_776,
  'memory-guide.md': 2_560,
  'memory.md': 12_032,
  'opencode.md': 3_840,
  'plan-first.md': 7_424,
  'profiles.md': 9_728,
  'qwen.md': 10_240,
  'reference-links.md': 7_936,
  'runner.md': 10_496,
  'runtime-plugins.md': 5_120,
  'sequence-numbers.md': 13_568,
  'session-analysis.md': 3_840,
  'sessions-workspace.md': 9_472,
  'shipped-plugins.md': 1_792,
  'slack.md': 2_560,
  'supervisors.md': 12_544,
  'terminal-font.md': 2_816,
  'tools.md': 15_872,
  'tracker.md': 5_632,
  'typing-holds.md': 8_192,
  'units.md': 2_560,
  'watchdog.md': 2_816,
  'work.md': 8_448,
};

const CUT = 'cut the text to decisions, rules and limits, do not raise the limit (MCR-509)';

const read = (path: string) => readFileSync(`${process.cwd()}/${path}`, 'utf8').replace(/\r\n/g, '\n');
const names = (dir: string) => readdirSync(`${process.cwd()}/${dir}`).filter((name) => !name.startsWith('.'));
const size = (path: string) => Buffer.byteLength(read(path), 'utf8');

const md = new MarkdownIt();
const inline = (text: string) => md.parse(text, {}).flatMap((token) => token.children ?? []);

/** The targets of the links in `text`; code is no link */
const links = (text: string) =>
  inline(text).flatMap((token) => (token.type === 'link_open' ? [decodeURI(token.attrGet('href') ?? '')] : []));

/** The anchors GitHub gives the headings of `text` */
function anchors(text: string): Set<string> {
  const found = new Set<string>();
  const tokens = md.parse(text, {});
  tokens.forEach((token, i) => {
    if (token.type !== 'heading_open') return;
    const words = (tokens[i + 1].children ?? []).map((child) => child.content).join('');
    const slug = words.toLowerCase().replace(/[^\p{L}\p{N}_\- ]/gu, '').replace(/ /g, '-');
    let anchor = slug;
    for (let n = 1; found.has(anchor); n++) anchor = `${slug}-${n}`;
    found.add(anchor);
  });
  return found;
}

/** Whether `path` is there under exactly this name: macOS ignores case, Linux does not */
const exists = (path: string): boolean =>
  path === '.' ||
  (existsSync(`${process.cwd()}/${path}`) &&
    readdirSync(`${process.cwd()}/${posix.dirname(path)}`).includes(posix.basename(path)) &&
    exists(posix.dirname(path)));

/** The relative links of the file at `path` whose file or anchor is not there */
const broken = (path: string, text: string) =>
  links(text).filter((link) => {
    if (/^[a-z][a-z\d+.-]*:/i.test(link)) return false;
    const [file, anchor] = link.split('#');
    const target = file ? posix.join(posix.dirname(path), file) : path;
    if (target.startsWith('..') || !exists(target)) return true;
    return anchor !== undefined && !anchors(target === path ? text : read(target)).has(anchor);
  });

describe('the architecture documents', () => {
  const files = names(DIR);

  it('have a size limit each, and each limit has a file', () => {
    const without = files.filter((name) => !(name in LIMITS));
    expect(without, `no limit in LIMITS for these files in ${DIR}: add a line with the size rounded up to 256 bytes`).toEqual([]);
    const gone = Object.keys(LIMITS).filter((name) => !files.includes(name));
    expect(gone, `a limit in LIMITS without a file in ${DIR}: remove the line`).toEqual([]);
  });

  it.each([[INDEX, INDEX_LIMIT], ...Object.entries(LIMITS).map(([name, limit]) => [`${DIR}/${name}`, limit] as const)] as const)(
    '%s stays at or under %i bytes',
    (path, limit) => {
      const bytes = size(path);
      expect(bytes, `${path} is ${bytes} bytes, its limit is ${limit}: ${CUT}`).toBeLessThanOrEqual(limit);
    },
  );

  it('are all linked from the index', () => {
    const linked = links(read(INDEX)).map((link) => posix.join('docs', link.split('#')[0]));
    const missing = files.filter((name) => !linked.includes(`${DIR}/${name}`));
    expect(missing, `add a line with a link to ${INDEX} for these files`).toEqual([]);
  });

  it('have no broken relative link or anchor', () => {
    const found = [INDEX, ...files.map((name) => `${DIR}/${name}`)].flatMap((path) =>
      broken(path, read(path)).map((link) => `${path}: ${link}`),
    );
    expect(found, 'these links lead nowhere: correct the file name or the anchor').toEqual([]);
  });

  it('are checked by rules that see a broken link', () => {
    const text = [
      '# A `b.rs` title (MCR-1, C)',
      '## Twice',
      '## Twice',
      '[a](#a-brs-title-mcr-1-c) [b](#twice-1) [c](architecture/build.md#build-commands) [d](https://example.com/x#y)',
      '[e](#twice-2) [f](architecture/Build.md) [g](architecture/none.md) [h](architecture/build.md#none) `[i](none.md)`',
    ].join('\n\n');
    expect(broken(INDEX, text)).toEqual(['#twice-2', 'architecture/Build.md', 'architecture/none.md', 'architecture/build.md#none']);
  });
});
