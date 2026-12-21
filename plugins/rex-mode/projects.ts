import { pathBelow, sectionFolders, subfolderTag, type Hosted } from '@agent-mcr/host';
import { asksOperator } from './liveRow';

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
export function flattenActiveSessions(hosted: Hosted[], pinned: string[]): FlatSession[] {
  const visible = hosted.filter((h) => !h.meta.install && !h.exit);
  const supervisorFolders = sectionFolders(visible);

  const rootSet = new Set<string>(pinned);
  for (const h of visible) {
    const base = supervisorFolders.get(h.id) ?? h.cwd;
    const wt = WORKTREE_RE.exec(base);
    rootSet.add(wt ? wt[1] : base);
  }
  const knownRoots = [...rootSet];

  return visible
    .map((h) => {
      const base = supervisorFolders.get(h.id) ?? h.cwd;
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
