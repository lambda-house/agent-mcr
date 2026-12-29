import { hostedState, pathBelow, sectionFolders, sessionTree, subfolderTag, type Hosted, type Resumable } from '@agent-mcr/host';
import { asksOperator } from './liveRow';

/** A past session to pick up (`Resumable` of the harness), newest first in every list here. */
export type PastSession = Pick<Resumable, 'agent' | 'id' | 'cwd' | 'modified' | 'title' | 'gone' | 'folderPending'>;

export const usablePast = (r: PastSession) => !r.gone && !r.folderPending;

const isIn = (cwd: string, folder: string) => cwd === folder || pathBelow(cwd, folder) !== '';

/**
 * Where the next agent most likely starts: the pinned folder of the newest past session that ran in
 * one, else the first pinned folder, else where the newest past session ran.
 */
export function usualFolder(pinned: string[], past: PastSession[], fallback: string): string {
  const innerFirst = [...pinned].sort((a, b) => b.length - a.length);
  const usable = past.filter(usablePast);
  for (const r of usable) {
    const pin = innerFirst.find((f) => isIn(r.cwd, f));
    if (pin) return pin;
  }
  return pinned[0] ?? usable[0]?.cwd ?? fallback;
}

/** The installed agent that ran last in `folder`, else the one that ran last anywhere, else the first. */
export function usualAgent<P extends { id: string }>(profiles: P[], past: PastSession[], folder: string): P {
  const agents = profiles.filter((p) => p.id !== 'shell');
  const of = (r?: PastSession) => agents.find((p) => p.id === r?.agent);
  const ran = past.filter(usablePast).filter(of);
  return of(ran.find((r) => isIn(r.cwd, folder)) ?? ran[0]) ?? agents[0] ?? profiles[0];
}

const WORKTREE_RE = /^(.+?)\/(?:\.worktrees|\.claude\/worktrees|\.codex\/worktrees|worktrees|wt)\/([^/]+)(?:\/.*)?$/;

function decodeBranchTag(raw: string): string {
  try {
    return decodeURIComponent(raw);
  } catch {
    return raw;
  }
}

export interface FlatSession {
  session: Hosted;
  /** Resolved project root path (worktrees & subfolders map to their parent project). */
  projectRoot: string;
  /** Branch / worktree / subfolder tag when the session runs below the project root. */
  branchTag?: string;
}

/**
 * Resolve a session's project root folder so sessions running in git worktrees
 * (`.worktrees/<branch>`, `.claude/worktrees/<branch>`, `.codex/worktrees/<branch>`,
 * `worktrees/<branch>`, `wt/<branch>`) or subfolders of a project map to the same project root.
 */
export function resolveProjectRoot(cwd: string, knownRoots: string[]): { root: string; branchTag?: string } {
  const wt = WORKTREE_RE.exec(cwd);
  if (wt) {
    return { root: wt[1], branchTag: decodeBranchTag(wt[2]) };
  }
  const sortedRoots = [...knownRoots].sort((a, b) => b.length - a.length);
  for (const root of sortedRoots) {
    if (cwd === root) return { root };
    if (pathBelow(cwd, root)) {
      return { root, branchTag: subfolderTag(root, cwd)?.tag };
    }
  }
  return { root: cwd };
}

function statePriority(h: Hosted): number {
  const isShell = (h.harness?.profile || h.meta.profile || 'shell') === 'shell';
  if (asksOperator(h)) return 0;
  if (h.harness?.state === 'working' || h.harness?.state === 'starting') return 1;
  if (!isShell) return 2;
  return 3;
}

/**
 * Flat priority-sorted list of strictly active (non-exited) sessions:
 * waiting -> working -> idle -> shell terminals.
 * Worktrees and subfolders resolve to their parent `projectRoot` with a `branchTag`.
 */
export function flattenActiveSessions(hosted: Hosted[], pinned: string[], keep?: ReadonlySet<string>): FlatSession[] {
  // `keep`: ended sessions whose close has not finished stay until it has
  // An agent that failed stays until it is closed, or it would vanish unnoticed. A terminal goes
  // whatever its code: a shell passes on its last command's, so `exit` after a failed grep is no failure
  const failed = (h: Hosted) => hostedState(h) === 'failed' && (h.harness?.profile || h.meta.profile || 'shell') !== 'shell';
  const visible = hosted.filter((h) => !h.meta.install && (!h.exit || !!keep?.has(h.id) || failed(h)));
  const supervisorFolders = sectionFolders(visible, pinned);

  const rootSet = new Set<string>(pinned);
  for (const h of visible) {
    const base = supervisorFolders.get(h.id) ?? h.cwd;
    const wt = sessionTree(h) || pinned.includes(base) ? null : WORKTREE_RE.exec(base);
    rootSet.add(wt ? wt[1] : base);
  }
  const knownRoots = [...rootSet];

  return visible
    .map((h) => {
      const base = supervisorFolders.get(h.id) ?? h.cwd;
      const tree = sessionTree(h);
      if (tree || pinned.includes(base)) {
        return { session: h, projectRoot: base, branchTag: subfolderTag(base, h.cwd, tree)?.tag };
      }
      const { root, branchTag } = resolveProjectRoot(base, knownRoots);
      let finalTag = branchTag ?? (h.cwd !== root ? resolveProjectRoot(h.cwd, [root]).branchTag : undefined);
      if (!finalTag && h.harness?.worktree?.path) {
        const parts = h.harness.worktree.path.replace(/\\/g, '/').split('/').filter(Boolean);
        const last = parts[parts.length - 1];
        if (last) finalTag = decodeBranchTag(last);
      }
      return { session: h, projectRoot: root, branchTag: finalTag };
    })
    .sort((a, b) => statePriority(a.session) - statePriority(b.session) || b.session.started - a.session.started);
}
