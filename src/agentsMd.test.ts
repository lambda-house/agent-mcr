import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

// Every agent loads the whole file into every session in this folder.
// It had grown to 195 KB (about 45k tokens a session) because every pull
// request added its design there (MCR-268). Decisions, rules and known limits
// of a module go into its file in docs/architecture (index: docs/ARCHITECTURE.md,
// sizes: architectureDocs.test.ts), other detail into neither (MCR-509).
const LIMIT = 8192;

// Every file is read with line endings as LF: a Windows checkout has CRLF (one
// byte more per line), and no check may depend on the platform that checks out.
const lf = (text: string) => text.replace(/\r\n/g, '\n');
const lfBytes = (text: string) => Buffer.byteLength(lf(text), 'utf8');

const read = (path: string) => lf(readFileSync(`${process.cwd()}/${path}`, 'utf8'));
const crlf = (text: string) => text.replace(/\n/g, '\r\n');

describe('AGENTS.md', () => {
  it(`stays at or under ${LIMIT} bytes`, () => {
    const size = lfBytes(read('AGENTS.md'));
    expect(size, `AGENTS.md is ${size} bytes: cut it; only decisions, rules and known limits go to the module's file in docs/architecture`).toBeLessThanOrEqual(LIMIT);
  });

  it('measures a CRLF copy the same as the LF file', () => {
    const text = read('AGENTS.md');
    expect(Buffer.byteLength(crlf(text), 'utf8')).toBeGreaterThan(Buffer.byteLength(text, 'utf8'));
    expect(lfBytes(crlf(text))).toBe(lfBytes(text));
    expect(lfBytes(text)).toBe(Buffer.byteLength(text, 'utf8'));
  });

  it('holds the rules, and points at docs/ARCHITECTURE.md, which exists', () => {
    const text = read('AGENTS.md');
    expect(text).toContain('\n## Never\n');
    // As a Windows checkout has it
    expect(crlf(text)).not.toContain('\n## Never\n');
    expect(lf(crlf(text))).toContain('\n## Never\n');
    expect(text).toContain('docs/ARCHITECTURE.md');
    expect(read('docs/ARCHITECTURE.md').length).toBeGreaterThan(0);
  });
});

// Codex and Qwen Code read AGENTS.md, Claude Code reads CLAUDE.md and follows
// its import: one text, so the two cannot differ (MCR-717). An import and not a
// symbolic link: Windows checks a link out as a file that holds only its target.
describe('CLAUDE.md', () => {
  it('is the import of AGENTS.md and nothing else', () => {
    expect(read('CLAUDE.md'), 'write the rule in AGENTS.md: other agents do not read CLAUDE.md').toBe('@AGENTS.md\n');
  });
});
