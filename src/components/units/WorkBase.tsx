import { useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { remoteBase, type Base, type Binding, type SavedUnit, type Status } from './runtime';

const WRITE = 'Write the base branch as the remote names it, such as main.';

/**
 * The base a Work unit starts from (MCR-794): the branch the remote calls its own, offered for a chosen checkout,
 * never over a name that is there. `gap` says why the field is empty; the person's own word fills it.
 */
export function useRemoteBase(binding: Binding, setBinding: Dispatch<SetStateAction<Binding>>) {
  const [read, setRead] = useState<{ repository: string; gap: string }>();
  const last = useRef(0);
  const offer = async (repository: string) => {
    // The mode or the folder can change and come back before an answer: only the last question's counts
    const me = ++last.current;
    setRead({ repository, gap: '' });
    let base: string | null = null;
    let gap = `This checkout does not say which branch its remote calls its own. ${WRITE}`;
    try { base = await remoteBase(repository); } catch (reason) { gap = `${String(reason)}. ${WRITE}`; }
    if (me !== last.current) return;
    // Another folder or mode may be chosen by now, or a name typed
    if (base) setBinding(b => !b.local && b.repository === repository && !b.base ? { ...b, base } : b);
    setRead({ repository, gap: base ? WRITE : gap });
  };
  const gap = binding.local || !binding.repository || binding.base.trim() ? '' : read?.repository === binding.repository ? read.gap : WRITE;
  return { offer, gap };
}

const behind = (n: number | null, name: string) => n === null ? `This checkout has no branch ${name} of its own.`
  : n === 0 ? `This checkout’s own ${name} has it.`
  : `This checkout’s own ${name} is ${n} ${n === 1 ? 'commit' : 'commits'} behind it. The unit does not start from that one.`;

/** The remote's commit, as the app fetched it at the last check */
export function BaseCommit({ base, name }: { base: Base; name: string }) {
  return <span className="units-wrap"><code title={base.commit}>{base.commit.slice(0, 12)}</code> of {base.date}: {base.subject}. {behind(base.behind, name)}
    {base.own && base.own !== name && <span role="status"> The remote calls {base.own} its own branch now, not {name}.</span>}</span>;
}

/** The charter the approval is held to, with its digest: the app's question names the digest and holds no long text */
export function Charter({ status, unit }: { status: Status; unit?: SavedUnit }) {
  return <div className="units-charter">
    <p className="units-hint">Charter <code>{status.digest.slice(0, 12)}</code>. Your approval holds for exactly this text. If the charter changes, you are asked again.{unit && <> The members’ roles come first, then the unit {unit.label} as saved in revision {unit.revision}.</>}</p>
    {status.roles && <pre>{status.roles}</pre>}
    {unit && <pre>{unit.text}</pre>}
  </div>;
}
