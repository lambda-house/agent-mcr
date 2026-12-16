import { pathBelow, sectionFolders, subfolderTag, type Hosted } from '../../utils/harness';

const WORKTREE_RE = /^(.+?)\/(?:\.worktrees|\.claude\/worktrees|\.codex\/worktrees|worktrees)\/([^/]+)(?:\/.*)?$/;

export interface GroupedSession {
  session: Hosted;
  /** Branch / worktree / subfolder tag when the session runs below the project root. */
  branchTag?: string;
}

export interface ProjectGroup {
  path: string;
  sessions: GroupedSession[];
  activeCount: number;
  waitingCount: number;
}

/**
 * Resolve a session's project root folder so sessions running in git worktrees
 * (`.worktrees/<branch>`, `.claude/worktrees/<branch>`, `.codex/worktrees/<branch>`,
 * `worktrees/<branch>`) or subfolders of a project are grouped under the same project.
 */
export function resolveProjectRoot(cwd: string, knownRoots: string[]): { root: string; branchTag?: string } {
  const wt = WORKTREE_RE.exec(cwd);
  if (wt) {
    return { root: wt[1], branchTag: wt[2] };
  }
  // Longest matching ancestor root wins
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
  if (h.exit) return 4;
  const isShell = (h.harness?.profile || h.meta.profile || 'shell') === 'shell';
  if (h.harness?.attention) return 0;
  if (h.harness?.state === 'waiting') return 0;
  if (h.harness?.state === 'working' || h.harness?.state === 'starting') return 1;
  if (!isShell) return 2;
  return 3;
}

/**
 * Group hosted sessions by project root (merging worktrees and subfolders into their
 * parent project) and sort sessions by urgency: waiting -> working -> idle -> shell -> exited.
 */
export function groupSessionsByProject(hosted: Hosted[], pinned: string[]): ProjectGroup[] {
  const visible = hosted.filter((h) => !h.meta.install && !h.exit);
  const supervisorFolders = sectionFolders(visible);

  // First pass: discover all candidate project roots (pinned + non-worktree session cwds + worktree parents)
  const rootSet = new Set<string>(pinned);
  for (const h of visible) {
    const base = supervisorFolders.get(h.id) ?? h.cwd;
    const wt = WORKTREE_RE.exec(base);
    rootSet.add(wt ? wt[1] : base);
  }
  const knownRoots = [...rootSet];

  const groups = new Map<string, GroupedSession[]>();
  for (const dir of pinned) groups.set(dir, []);

  for (const h of visible) {
    const base = supervisorFolders.get(h.id) ?? h.cwd;
    const { root, branchTag } = resolveProjectRoot(base, knownRoots);
    // If supervisorFolders mapped it to a parent root, still compute subfolder tag from h.cwd
    const finalTag = branchTag ?? (h.cwd !== root ? resolveProjectRoot(h.cwd, [root]).branchTag : undefined);
    const list = groups.get(root) ?? [];
    list.push({ session: h, branchTag: finalTag });
    groups.set(root, list);
  }

  return [...groups.entries()]
    .map(([path, items]) => {
      const sessions = [...items].sort(
        (a, b) => statePriority(a.session) - statePriority(b.session) || b.session.started - a.session.started,
      );
      const activeCount = sessions.filter((x) => !x.session.exit).length;
      const waitingCount = sessions.filter((x) => !x.session.exit && (!!x.session.harness?.attention || x.session.harness?.state === 'waiting')).length;
      return { path, sessions, activeCount, waitingCount };
    })
    .sort((a, b) => Number(b.activeCount > 0) - Number(a.activeCount > 0) || a.path.localeCompare(b.path));
}
