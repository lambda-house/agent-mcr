import { Cable, FolderLock, FolderPen, Network, ShieldAlert, ShieldCheck, ShieldQuestion, UserRound, type LucideIcon } from 'lucide-react';

const access = new Map<string, [LucideIcon, string]>([
  ['workspace-write', [FolderPen, 'Workspace write access']],
  ['read-only', [FolderLock, 'Read-only access']],
  ['unix sockets', [Cable, 'Unix sockets enabled']],
  ['ports', [Network, 'Listening on TCP ports enabled at launch']],
]);

/** The reason can include paths, refused permissions and policy notes. Only the leading mode names grants. */
export default function LaunchPermissions({ mode }: { mode: string }) {
  const full = `Permissions at launch · ${mode}`;
  const [rights, review] = mode.split(' (', 1)[0].split(' · ');
  const icons: [LucideIcon, string][] = rights.split(' + ').map(part =>
    access.get(part) ?? [ShieldQuestion, part]);
  if (review === 'automatic approval review') icons.push([ShieldCheck, 'Automatic approval review']);
  else if (review === 'operator review requested') icons.push([UserRound, 'Operator review requested']);
  else if (review) icons.push([ShieldQuestion, review]);
  // Operator review is required by design on an implementer, even with no launch failure.
  const routine = mode.endsWith(", implementers always ask the operator). Codex's managed policy can override this");
  if ((review === 'operator review requested' && !routine) || mode.includes('unix sockets refused:') || mode.includes('auto-mode roots not used:')) {
    icons.push([ShieldAlert, 'Launch restriction']);
  }
  return <span className="hs-permissions" role="img" aria-label={full} title={full}>
    {icons.map(([Icon, hint], i) => <span key={i} className={Icon === ShieldAlert ? 'warning' : undefined}
      title={`${hint}\n${full}`}><Icon size={13} aria-hidden="true"/></span>)}
  </span>;
}
