#!/usr/bin/env node
// A harness store at its caps for the perf demo (MCR-331): the tasks,
// messages and reports a long-running service holds, so that every store
// write and every scan in the bench costs what it costs on the owner's Mac
// (MCR-329: 500 tasks, 2,000 messages, 500 reports, 5.3 MB).
//
//   node seed-store.mjs <config folder> [--sessions 60] [--seed 1]
//
// The config folder is <demo home>/Library/Application Support/agent-mcr of a
// home run.sh made (it holds run.sh's marker), outside your home; anything
// else is refused. Writes <config folder>/harness-state.json, and only where none is: the
// service must read it before it writes its own. The caps and the layout
// number are read from src-tauri/src/harness.rs, so a seed stays at the caps
// when they change. If the layout changes so that the service cannot read the
// seed whole, the service keeps the file aside and records a store notice:
// run.sh then fails the run instead of measuring a smaller store.
//
// All text is made up here (word salad from a fixed list): nothing comes
// from a real store, transcript or person.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const source = path.join(here, '..', '..', 'src-tauri', 'src', 'harness.rs');

function usage(why) {
  process.stderr.write(`${why}\nusage: node seed-store.mjs <config folder> [--sessions N] [--seed N]\n`);
  process.exit(2);
}

const args = process.argv.slice(2);
const dir = args.shift();
if (!dir || dir.startsWith('--')) usage('The config folder is missing.');
const opts = { sessions: 60, seed: 1 };
while (args.length) {
  const key = args.shift().replace(/^--/, '');
  const value = Number(args.shift());
  if (!(key in opts) || !Number.isInteger(value) || value < 1) usage(`Unknown or bad option: ${key}`);
  opts[key] = value;
}
if (!path.isAbsolute(dir)) usage('The config folder must be an absolute path.');
// Only the config folder of a perf demo home run.sh made (its marker is there),
// given by its physical path, outside your home: never the live config
const suffix = path.join('Library', 'Application Support', 'agent-mcr');
const home = dir.endsWith(path.sep + suffix) ? dir.slice(0, -(suffix.length + 1)) : '';
const real = fs.realpathSync(os.userInfo().homedir);
const inside = (a, b) => a === b || a.startsWith(b + path.sep);
const marker = home && path.join(home, '.mcr-perf-demo-home');
const plain = (p) => { try { return fs.realpathSync(p) === p; } catch { return false; } };
if (!home || !plain(home) || !plain(dir) || inside(home, real) || inside(real, home)) usage(`Refused: ${dir} is not the config folder of a perf demo home outside your home folder.`);
if (!fs.lstatSync(marker, { throwIfNoEntry: false })?.isFile()) usage(`Refused: ${home} has no marker of scripts/perf-demo/run.sh.`);
const file = path.join(dir, 'harness-state.json');
if (fs.existsSync(file)) usage(`Refused: ${file} exists. The seed goes into a fresh demo home only.`);

// The caps and the layout number, as this checkout's service has them
const rust = fs.readFileSync(source, 'utf8');
const constant = (name) => {
  const m = rust.match(new RegExp(`const ${name}: (?:usize|u32) = ([0-9_]+);`));
  if (!m) usage(`${name} not found in ${source}: update seed-store.mjs`);
  return Number(m[1].replaceAll('_', ''));
};
const caps = { tasks: constant('MAX_TASKS'), messages: constant('MAX_MESSAGES'), reports: constant('MAX_REPORTS') };
const schema = constant('STORE_SCHEMA');

// A small fixed generator: the same seed gives the same store
let state = opts.seed >>> 0 || 1;
const rand = () => {
  state ^= state << 13; state >>>= 0;
  state ^= state >>> 17;
  state ^= state << 5; state >>>= 0;
  return state / 0x100000000;
};
const pick = (list) => list[Math.floor(rand() * list.length)];
const int = (lo, hi) => lo + Math.floor(rand() * (hi - lo + 1));
const hex = (n) => Array.from({ length: n }, () => Math.floor(rand() * 16).toString(16)).join('');
const words = ('store write session list harness service runner terminal screen hook task message report review branch commit ' +
  'gate build test lint clippy cargo vitest worktree track lane round counter sample footprint index scan transcript ' +
  'stamp poll tick lock mutex serialise bytes file rename queue inbox notice status peer supervisor executor validator ' +
  'owner word merge push plan design invariant guard demo bench seed agent cockpit board live pane window view').split(' ');
const prose = (chars) => {
  let out = '';
  while (out.length < chars) {
    const sentence = Array.from({ length: int(6, 16) }, () => pick(words)).join(' ');
    out += sentence[0].toUpperCase() + sentence.slice(1) + '. ';
  }
  return out.slice(0, chars).trimEnd();
};

const now = Date.now();
const day = 86_400_000;
// Spread over the last two weeks, oldest first
const times = (n) => Array.from({ length: n }, () => now - Math.floor(rand() * 14 * day) - 60_000).sort((a, b) => a - b);

// Ended sessions that the tasks, messages and reports belong to
const roles = ['implementer', 'reviewer', 'validator', 'lead', 'writer'];
const sessions = {};
const ids = [];
for (let i = 1; i <= opts.sessions; i++) {
  const id = hex(12);
  ids.push(id);
  const launched = now - int(1, 14) * day;
  sessions[id] = {
    name: `seeded ${String(i).padStart(2, '0')}`,
    profile: 'claude',
    state: 'exited',
    since: launched + int(1, 8) * 3_600_000,
    precise: true,
    hooked: true,
    agentSession: `${hex(8)}-${hex(4)}-4${hex(3)}-a${hex(3)}-${hex(12)}`,
    transcript: null,
    launched,
    attention: null,
    lastMessage: prose(int(200, 900)),
    lastMessageAt: launched + int(1, 8) * 3_600_000,
    status: prose(int(40, 120)),
    statusSince: launched + 60_000,
    tools: false,
    title: '',
    role: `${pick(roles)} of MCR-${int(100, 400)}`,
    cwd: `/tmp/mcr-perf-demo-seeded/work-${i}`,
    injected: 0,
    turnEnded: launched + int(1, 8) * 3_600_000,
    draft: false,
    typed: 0,
    heldTold: false,
    operatorSent: 0,
    supervisor: null,
  };
}
const nameOf = (id) => sessions[id].name;

// Tasks: ended ones (a cap-sized history; open tasks would be typed into nobody).
// About 4.6 kB each as on the owner's Mac: 2.3 MB for 500
const tasks = {};
for (const created of times(caps.tasks)) {
  const id = `t${hex(10)}`;
  const started = created + int(1, 60) * 1000;
  const failed = rand() < 0.05;
  tasks[id] = {
    id, session: pick(ids), text: prose(int(1500, 3500)), state: failed ? 'failed' : 'completed',
    created, started, finished: started + int(60, 3600) * 1000, result: failed ? null : prose(int(800, 2500)),
    ...(rand() < 0.7 ? { by: pick(ids), told: true } : {}),
  };
}

// Messages: read ones, a fifth of them questions with their replies. About 1 kB each
const messages = {};
const questions = [];
for (const created of times(caps.messages)) {
  const id = `m${hex(10)}`;
  const from = pick(ids);
  let to = pick(ids);
  if (to === from) to = ids[(ids.indexOf(from) + 1) % ids.length];
  const reply = questions.length && rand() < 0.2 ? questions.shift() : null;
  const ask = !reply && rand() < 0.2;
  messages[id] = {
    id, from, fromName: nameOf(from), to, toName: nameOf(to), text: prose(int(300, 1500)), created,
    read: created + int(5, 600) * 1000, notified: true, expectsReply: ask, answered: ask && rand() < 0.9,
    inReplyTo: reply,
  };
  if (ask) questions.push(id);
}

// Reports: status, done and needs_human, about 800 bytes each
const reports = times(caps.reports).map((created) => {
  const session = pick(ids);
  const kind = rand() < 0.5 ? 'status' : rand() < 0.7 ? 'done' : 'needs_human';
  return { id: `r${hex(10)}`, session, name: nameOf(session), cwd: sessions[session].cwd, kind, text: prose(int(300, 1100)), created };
});

const store = {
  reports, notes: {}, sessions, tasks, messages,
  // The demo's driver starts sessions and assigns tasks from outside, as round 1 did
  outside_supervisors: true,
  codex_hooks: false, codex_hooks_seen: '', program_query: false, turn_wait_seconds: 0,
  waits: {}, schema, notice: null,
};
const bytes = Buffer.from(JSON.stringify(store));
fs.mkdirSync(dir, { recursive: true });
const tmp = `${file}.seed-tmp`;
fs.writeFileSync(tmp, bytes, { mode: 0o600, flag: 'wx' });
fs.renameSync(tmp, file);
const mb = (part) => (Buffer.byteLength(JSON.stringify(part)) / 1e6).toFixed(2);
process.stdout.write(`Seeded ${file}: ${(bytes.length / 1e6).toFixed(2)} MB, schema ${schema}; ` +
  `tasks ${Object.keys(tasks).length} (${mb(tasks)} MB), messages ${Object.keys(messages).length} (${mb(messages)} MB), ` +
  `reports ${reports.length} (${mb(reports)} MB), sessions ${ids.length} (${mb(sessions)} MB)\n`);
// The line run.sh checks the store against, before and after the service reads it
process.stdout.write(`SEEDED tasks=${Object.keys(tasks).length} messages=${Object.keys(messages).length} reports=${reports.length}\n`);
