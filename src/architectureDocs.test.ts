import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { posix } from 'node:path';
import MarkdownIt from 'markdown-it';
import ts from 'typescript';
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
  'rules.md': 29_184,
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
    if (link.startsWith('/')) return true;
    const [file, ...rest] = link.split('#');
    const anchor = rest.length ? rest.join('#') : undefined;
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
      '[e](#twice-2) [f](architecture/Build.md) [g](architecture/none.md) [h](architecture/build.md#none) `[i](none.md)` [j](architecture/build.md#build-commands#none) [k](/architecture/build.md#build-commands)',
    ].join('\n\n');
    expect(broken(INDEX, text)).toEqual(['#twice-2', 'architecture/Build.md', 'architecture/none.md', 'architecture/build.md#none', 'architecture/build.md#build-commands#none', '/architecture/build.md#build-commands']);
  });
});

// docs/architecture/rules.md names the code that enforces each rule and the
// tests that prove it (MCR-861). This checks that what it names is there, not
// that a test still proves its rule. A form it does not know is an error: what
// it can't read, it would not check.
const RULES = `${DIR}/rules.md`;
const DECISIONS = 'docs/AGENT_HARNESS_DESIGN.md';
const PARTS = ['Source', 'Code', 'Tests'] as const;

const quoted = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const RUST_TOKEN = /\bb?r(#*)"[^]*?"\1|"(?:[^"\\]|\\[^])*"|'(?:[^'\\\n]|\\.[^'\n]*)'|\/\/.*|\/\*/g;

/** The code of a Rust file: without comments, and with every string empty */
function rust(text: string): string {
  let code = '';
  let at = 0;
  const next = (of: RegExp) => {
    of.lastIndex = at;
    const found = of.exec(text);
    const before = text.slice(at, found?.index);
    at = found ? of.lastIndex : text.length;
    return [before, found?.[0]];
  };
  while (at < text.length) {
    const [before, token] = next(RUST_TOKEN);
    code += before + (token && !token.startsWith('/') ? '""' : '');
    // A block comment can hold others: it ends where the outer one is closed
    for (let depth = token === '/*' ? 1 : 0; depth > 0 && at < text.length; ) depth += next(/\/\*|\*\//g)[1] === '/*' ? 1 : -1;
  }
  return code;
}

const RUST_ITEM = '(?:#\\[[^\\]\\n]*\\] *)*(?:pub(?:\\([^)]*\\))? +)?(?:(?:async|unsafe|const) +)*(?:fn|struct|enum|const|static|trait|type|mod) +';

/**
 * What is wrong with `name` as a symbol of this Rust code: it is defined at the top level, or as `Type::name` in a block
 * of that type or trait. A name that is both needs its type, or `self::name` for the one at the top level
 */
function undefinedIn(code: string, name: string): string | undefined {
  const parts = name.split('::');
  const item = quoted(parts[parts.length - 1]);
  const [type] = parts.length === 2 ? parts : [undefined];
  const member = (of: string) => {
    const block = new RegExp(`^(?:pub(?:\\([^)]*\\))? +)?(?:trait|impl(?:<[^{]*?>)?(?: +[^{]*? for)?) +${of}\\b[^{]*(?:\\{.*\\}$|[^]*?^\\})`, 'gm');
    const definition = new RegExp(`^ {4}${RUST_ITEM}${item}\\b`, 'm');
    return (code.match(block) ?? []).some((found) => definition.test(found));
  };
  if (parts.length > 2) return 'has more parts than Type::member';
  if (type && type !== 'self') return member(quoted(type)) ? undefined : 'is no symbol';
  if (!new RegExp(`^${RUST_ITEM}${item}\\b`, 'm').test(code)) return 'is no symbol';
  return !type && member('\\w+') ? `is a member too: name its type, or write self::${name}` : undefined;
}

/** Whether Rust code has the test `name` and runs it: an ignored one proves nothing */
function proves(code: string, name: string): boolean {
  const start = code.search(new RegExp(`^[ \\t]*(?:async +)?fn +${quoted(name)}\\b`, 'm'));
  const above = start < 0 ? '' : (/(?:[ \t]*(?:#\[.*)?\n)*$/.exec(code.slice(Math.max(0, start - 2_000), start))?.[0] ?? '');
  return /#\[(?:tokio::)?test\b/.test(above) && !above.includes('#[ignore');
}

/** What a TypeScript file declares at its top level, and the names of the tests it runs */
function typescript(path: string, text: string) {
  const file = ts.createSourceFile(path, text, ts.ScriptTarget.Latest);
  const found = { Code: new Set<string>(), Tests: new Set<string>() };
  for (const node of file.statements) {
    for (const { name } of ts.isVariableStatement(node) ? node.declarationList.declarations : [node as ts.DeclarationStatement]) {
      if (name && ts.isIdentifier(name)) found.Code.add(name.text);
    }
  }
  const visit = (node: ts.Node) => {
    if (ts.isCallExpression(node)) {
      // `it(…)` or `it.each(…)(…)`; what is in `it.skip(…)`, `describe.skip(…)` or a call with the option `skip` or `todo` does not run, unless that is `false`
      const by = node.expression.getText(file);
      const options = node.arguments.filter(ts.isObjectLiteralExpression).flatMap((arg) => [...arg.properties]);
      const on = options.filter((option) => !ts.isPropertyAssignment(option) || option.initializer.kind !== ts.SyntaxKind.FalseKeyword);
      if (/^\w+\.skip$/.test(by) || on.some(({ name }) => name && /^\W*(?:skip|todo)\W*$/.test(name.getText(file)))) return;
      // Without a function Vitest counts the test as todo
      const [name, ...rest] = node.arguments;
      const runs = rest.some((arg) => ts.isArrowFunction(arg) || ts.isFunctionExpression(arg));
      const each = ts.isCallExpression(node.expression) && /^(?:it|test)\.each$/.test(node.expression.expression.getText(file));
      if ((each || /^(?:it|test)$/.test(by)) && runs && ts.isStringLiteralLike(name)) found.Tests.add(name.text);
    }
    ts.forEachChild(node, visit);
  };
  visit(file);
  return found;
}

const kept = new Map<string, (part: 'Code' | 'Tests', name: string) => string | undefined>();
/** What is wrong with `name` as a symbol (Code) or a test (Tests) of the file at `path` */
function missing(path: string, part: 'Code' | 'Tests', name: string): string | undefined {
  if (!kept.has(path)) {
    if (path.endsWith('.rs')) {
      const code = rust(read(path));
      kept.set(path, (of, item) => (of === 'Code' ? undefinedIn(code, item) : proves(code, item) ? undefined : 'is no test'));
    } else {
      const found = typescript(path, read(path));
      kept.set(path, (of, item) => (found[of].has(item) ? undefined : of === 'Code' ? 'is no symbol' : 'is no test'));
    }
  }
  return kept.get(path)?.(part, name);
}

/** What is wrong with one item of a rule's sources: `[label](file#section)`, a decision with its status */
function unsourced(item: string): string[] {
  const [, label, target, status] = /^\[([^\]]+)\]\(([^)\s]+)\)(?: \((\w+)\))?$/.exec(item) ?? [];
  if (!label) return [`no link: ${item}`];
  const decision = /^D\d+a?$/.test(label);
  if (decision !== (target === '../AGENT_HARNESS_DESIGN.md#decisions')) return [`${label} links to ${target}`];
  if (!target.includes('#')) return [`${label} links to no section`];
  const row = decision ? read(DECISIONS).split('\n').find((line) => line.startsWith(`| ${label} |`)) : '';
  if (row === undefined) return [`no decision ${label}`];
  const is = !decision ? undefined : /\bProposed, awaits\b/.test(row) ? 'proposed' : 'signed';
  return status === is ? [] : [`${label} is ${is}, not ${status}`];
}

/** What is wrong with the references in a rule's `part` */
function unknown(part: 'Code' | 'Tests', text: string): string[] {
  if (part === 'Tests' && text === 'no test') return [];
  const tokens = inline(text);
  const refs = tokens.filter((token) => token.type === 'code_inline').map((token) => token.content);
  const loose = tokens.some((token) => token.type !== 'code_inline' && /::|\.(?:rs|tsx?)\b|`/.test(token.content));
  const found = loose ? ['a name that is not in code marks'] : refs.length ? [] : ['no reference'];
  for (const ref of refs) {
    const [, file, item] = /^([\w./-]+\.(?:rs|tsx?))::([^:].*)$/.exec(ref) ?? [];
    const path = file?.endsWith('.rs') ? `src-tauri/src/${file}` : file;
    if (!file || ref.split('::').some((name) => !name.trim())) found.push(`no reference: ${ref}`);
    else if (!exists(path)) found.push(`no file ${path}`);
    else {
      const what = missing(path, part, item);
      if (what) found.push(`${ref} ${what}`);
    }
  }
  return found;
}

/** What is wrong with the rules in `text`: the form, or a name that is not there */
function wrong(text: string): string[] {
  const sections = text.split(/^(?=##)/m).filter((section) => section.startsWith('##')).map((section) => section.trimEnd().split('\n'));
  if (!sections.some(([title]) => title.startsWith('### '))) return ['no rule found'];
  return sections.flatMap(([title, ...lines]) => {
    if (title.startsWith('## ') && !lines.length) return [];
    const parts = PARTS.map((name, i) => (lines[i + 1]?.startsWith(`- ${name}: `) ? lines[i + 1].slice(name.length + 4) : ''));
    if (!/^### +\S/.test(title) || lines.length !== 4 || !lines[0].trim() || parts.includes('')) return [`${title}: not one line of text, then one each for ${PARTS.join(', ')}`];
    const found = [
      ...parts[0].split('; ').flatMap(unsourced).map((what) => `Source: ${what}`),
      ...unknown('Code', parts[1]).map((what) => `Code: ${what}`),
      ...unknown('Tests', parts[2]).map((what) => `Tests: ${what}`),
    ];
    return found.map((what) => `${title.slice(4)}: ${what}`);
  });
}

describe('the rules that cross modules', () => {
  it('name code and tests that are there', () => {
    expect(wrong(read(RULES)), `correct ${RULES}: find what enforces or proves the rule now, or write "no test"`).toEqual([]);
  });

  const link = '[runner.md](runner.md#the-protocol)';
  const d1 = '[D1](../AGENT_HARNESS_DESIGN.md#decisions)';
  const code = '`runner.rs::may_manage`';
  const rule = (from: string, by: string, proof: string) => `### A\nA sentence.\n- Source: ${from}\n- Code: ${by}\n- Tests: ${proof}\n`;
  const form = 'not one line of text, then one each for Source, Code, Tests';

  it.each([
    ['a good rule', rule(`${d1} (signed); ${link}`, `${code}, \`harness.rs::Harness::pump\``, 'partial: `memory.rs::no_test_listens_or_connects_over_tcp` (TCP)'), []],
    ['TypeScript', rule(link, '`src/utils/commands.ts::buildMenu`', '`packages/reader/src/markdown.test.ts::escapes raw HTML`'), []],
    ['no test', rule('[D16](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)', code, 'no test'), []],
    ['no rule', '# Nothing', ['no rule found']],
    ['a missing part', '### A\nA sentence.\n- Source: x\n- Code: y\n', [`### A: ${form}`]],
    ['an empty sentence', rule(link, code, 'no test').replace('A sentence.', ' '), [`### A: ${form}`]],
    ['an empty heading', rule(link, code, 'no test').replace('### A', '### '), [`### : ${form}`]],
    ['a continued part', rule(link, `${code},\n  \`runner.rs::gone\``, 'no test'), [`### A: ${form}`]],
    ['text below a group', `## B\n- Code: ${code}\n\n${rule(link, code, 'no test')}`, [`## B: ${form}`]],
    ['an unknown decision', rule('[D99](../AGENT_HARNESS_DESIGN.md#decisions) (signed)', code, 'no test'), ['A: Source: no decision D99']],
    ['a wrong status', rule(`[D18](../AGENT_HARNESS_DESIGN.md#decisions) (signed); ${d1}`, code, 'no test'), ['A: Source: D18 is proposed, not signed', 'A: Source: D1 is signed, not undefined']],
    ['a decision linked elsewhere', rule('[D1](runner.md#the-protocol) (signed)', code, 'no test'), ['A: Source: D1 links to runner.md#the-protocol']],
    ['a source that is no section', rule('[runner.md](runner.md); D1 (signed)', code, 'no test'), ['A: Source: runner.md links to no section', 'A: Source: no link: D1 (signed)']],
    ['a malformed reference', rule(link, `${code}, \`runner.rs:gone\``, 'no test'), ['A: Code: no reference: runner.rs:gone']],
    ['a reference with too many colons', rule(link, '`runner.rs::::serve`', 'no test'), ['A: Code: no reference: runner.rs::::serve']],
    ['a reference with an empty part', rule(link, '`runner.rs::Runner::`, `runner.rs::::Runner`', '`runner.rs::tests::`'), ['A: Code: no reference: runner.rs::Runner::', 'A: Code: no reference: runner.rs::::Runner', 'A: Tests: no reference: runner.rs::tests::']],
    ['a reference without marks', rule(link, `${code}, runner.rs gone`, 'by hand'), ['A: Code: a name that is not in code marks', 'A: Tests: no reference']],
    ['a wrong file', rule(link, '`Runner.rs::may_manage`', '`src/none.ts::x`'), ['A: Code: no file src-tauri/src/Runner.rs', 'A: Tests: no file src/none.ts']],
    ['a wrong symbol', rule(link, '`runner.rs::may_manag`, `src/utils/commands.ts::buildMen`', 'no test'), ['A: Code: runner.rs::may_manag is no symbol', 'A: Code: src/utils/commands.ts::buildMen is no symbol']],
    ['a member without its type', rule(link, '`harness.rs::pump`, `harness.rs::Store::pump`', 'no test'), ['A: Code: harness.rs::pump is no symbol', 'A: Code: harness.rs::Store::pump is no symbol']],
    ['the function or the member of a name that is both', rule(link, '`cockpit.rs::self::guarded`, `cockpit.rs::Need::guarded`', 'no test'), []],
    ['a name that is both', rule(link, '`cockpit.rs::guarded`', 'no test'), ['A: Code: cockpit.rs::guarded is a member too: name its type, or write self::guarded']],
    ['a reference with too many parts', rule(link, '`harness.rs::Gone::Harness::pump`', 'no test'), ['A: Code: harness.rs::Gone::Harness::pump has more parts than Type::member']],
    ['a test with a table', rule(link, code, '`src/plugins/shipped.test.tsx::comes back, still on, when %s, and gives way again to a good approved copy`'), []],
    ['a wrong test', rule(link, code, '`runner.rs::may_manage`, `slack.rs::live_tls_reaches_slack`, `packages/reader/src/markdown.test.ts::escapes raw`'), ['A: Tests: runner.rs::may_manage is no test', 'A: Tests: slack.rs::live_tls_reaches_slack is no test', 'A: Tests: packages/reader/src/markdown.test.ts::escapes raw is no test']],
  ])('are checked by rules that see %s', (_, text, found) => {
    expect(wrong(text)).toEqual(found);
  });

  it('take no name from a comment, a string or another type', () => {
    const old = ['/* /* don"t */', 'fn gone() {}', '#[test]', 'fn gone_test() {}', '*/', 'const OLD: &[u8] = br#""', 'fn gone() {}', '"#;'];
    const now = ['impl Inventory {', '    #[inline] pub fn check() {}', '}', 'impl Marker for Inventory {}', "const QUOTE: char = '\"';", 'fn there() {}', '#[test]', '// why', 'fn a_test() {}'];
    const code = rust([...old, ...now].join('\n'));
    const names = ['gone', 'check', 'Other::check', 'there', 'Inventory::check'];
    expect(names.filter((name) => !undefinedIn(code, name))).toEqual(['there', 'Inventory::check']);
    expect(['gone_test', 'there', 'a_test'].filter((name) => proves(code, name))).toEqual(['a_test']);
    const found = typescript('a.tsx', "/*\nconst gone = 1;\nit('gone', () => {});\n*/\nexport const there = 1;\nit.skip('off', () => {});\ndescribe.skip('off', () => it('in it', () => {}));\nit('runs', () => {});\nit.each([1])('runs %i', function () {});\nit('has none');\nit.each([1])('has none %i');\nit.todo('later');\nit.todo('later', () => {});\nit('skipped', { skip: true }, () => {});\nit.each([1])('to do %i', { 'todo': true }, () => {});\ndescribe('off', { skip: true }, () => it('in it', () => {}));\ndescribe('later', { todo: true }, () => it('in it', () => {}));\nit('retried', { retry: 1 }, () => {});\nit('not skipped', { skip: false }, () => {});\nit('not to do', { todo: false }, () => {});\ndescribe('on', { skip: false }, () => it('in one not skipped', () => {}));\ndescribe('on', { todo: false }, () => it('in one not to do', () => {}));\nit('either', { skip: false, todo: true }, () => {});\nit('unknown', { skip: off }, () => {});");
    expect([[...found.Code], [...found.Tests]]).toEqual([['there'], ['runs', 'runs %i', 'retried', 'not skipped', 'not to do', 'in one not skipped', 'in one not to do']]);
  });
});
