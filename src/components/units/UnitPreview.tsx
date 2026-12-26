import { Badge, Button, DescList, Notice } from '@lambda-house/ui';
import { words, type DraftPreview, type UnitActivation, type UnitDefinition } from './unit';

const STARTS: Record<UnitActivation, string> = {
  'run-start': 'When the run starts',
  'on-demand': 'When the member directing it asks',
  harness: 'By the harness, never by a member',
  'run-end': 'When the run ends',
};

const Words = ({ of }: { of: string[] }) => of.length
  ? <ul className="units-words">{of.map(word => <li key={word}><Badge>{words(word)}</Badge></li>)}</ul>
  : <>None</>;

/** A checked unit: who is in it, how they relate, what they ask for. It only shows; nothing here grants or starts. */
export default function UnitPreview({ definition, gaps, onCheckAgain, draft }: {
  draft: Partial<DraftPreview>; definition: UnitDefinition; gaps: string[] | null; onCheckAgain: () => void;
}) {
  const { spec } = definition;
  const members = Object.entries(spec.members);
  const gapOf = (id: string, role: string) => {
    const at = `members.${id}.role: `;
    return gaps?.find(gap => gap.startsWith(at))?.slice(at.length).replace(`${role}: `, '');
  };
  const { max_rounds, ...terms } = spec.delivery;

  return <article className="units-preview" aria-label={spec.label}>
    <header className="units-head">
      <h2>{spec.label}</h2>
      <code>{definition.metadata.name}</code>
      <p>A lead directs engineers on one task. An independent validator reviews each submitted commit.</p>
      <p className="units-hint">The evaluator is inactive in this pilot. Runs skip deployment and automatic evaluation.</p>
    </header>

    {gaps === null && <Notice tone="warn" title="The roles were not checked">
      <p>The roles of this installation could not be read, so whether the members have theirs is not known. See Settings → Roles.</p>
      <Button size="sm" onClick={onCheckAgain}>Check again</Button>
    </Notice>}
    {!!gaps?.length && <Notice tone="warn" title="This installation lacks roles the unit needs">
      <ul className="units-gaps">{gaps.map(gap => <li key={gap}>{gap}</li>)}</ul>
      <p>Add or change the role in Settings → Roles, or name another role in the YAML. Then check again.</p>
      <Button size="sm" onClick={onCheckAgain}>Check again</Button>
    </Notice>}

    {draft.digest && <section aria-label="Draft charter">
      <h3>Draft charter</h3>
      <p className="units-hint">This preview checks the definition without a project or approval. Importing or saving grants no rights.</p>
      <details className="units-skill">
        <summary>Charter details and capability gaps ({draft.blockers?.length})</summary>
        <code>{draft.digest}</code>
        {draft.inference?.map(line => <p key={line}>{line}</p>)}
        <p>Checked fields — {draft.checked?.join(', ')}</p>
        <p>Guidance only — {draft.guidance?.join(', ')}</p>
        <ul>{draft.blockers?.map(line => <li key={line}>{line}</li>)}</ul>
      </details>
      <details className="units-skill"><summary>Skill snapshot by member</summary><pre>{draft.skills}</pre></details>
    </section>}

    <section aria-label="Members">
      <h3>Members</h3>
      <p className="units-hint">The rights are what each member asks for. Nothing here grants them.</p>
      <ul className="units-members">
        {members.map(([id, member]) => {
          const gap = gapOf(id, member.role);
          return <li key={id} className="units-member" data-member={id}>
            <h4>{id}{gap && <Badge tone="warn">Role gap</Badge>}</h4>
            <DescList items={[
              { label: 'Role', value: <><code>{member.role}</code>{gap && <span className="units-gap">{gap}</span>}</> },
              { label: 'Starts', value: id === 'evaluator' ? 'Inactive in this pilot' : STARTS[member.activation] },
              // Only one without a verdict: one that left its verdict may still run beside the next (MCR-742)
              member.activation === 'harness'
                ? { label: 'Sessions', value: 'One per review; the next waits for its verdict' }
                : { label: 'At once', value: `${member.max_sessions} session${member.max_sessions === 1 ? '' : 's'}` },
              { label: 'Skills', value: member.skills.length ? member.skills.join(', ') : 'None' },
              { label: 'Asks to', value: <Words of={member.requests}/> },
            ]}/>
          </li>;
        })}
      </ul>
    </section>

    <section aria-label="Relations">
      <h3>Relations</h3>
      <ul className="units-relations">
        {spec.relations.map(relation => <li key={relation.type}>
          <b>{relation.from}</b> <Badge tone="accent">{relation.type}</Badge> <b>{relation.to.join(', ')}</b>
        </li>)}
      </ul>
    </section>

    <section aria-label="Skills">
      <h3>Skills</h3>
      {Object.entries(spec.skills).map(([id, skill]) => <details key={id} className="units-skill">
        <summary><b>{id}</b> {skill.description}</summary>
        <p className="units-hint">Used by {members.filter(([, member]) => member.skills.includes(id)).map(([name]) => name).join(', ')}</p>
        <pre>{skill.text}</pre>
      </details>)}
    </section>

    <section aria-label="Delivery">
      <h3>Delivery</h3>
      <DescList items={[
        { label: 'Agent', value: words(spec.agent) },
        { label: 'Needs', value: <Words of={spec.inputs}/> },
        { label: 'Max rounds', value: max_rounds },
        ...Object.entries(terms).map(([term, value]) => ({ label: words(term.replace(/_/g, '-')), value: words(value) })),
      ]}/>
    </section>
  </article>;
}
