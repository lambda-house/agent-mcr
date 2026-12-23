import { useId, useState, type ReactNode } from 'react';
import { Puzzle } from 'lucide-react';
import { Badge, Button, DescList, SettingRow } from '@lambda-house/ui';
import { SettingsSection, SettingsToggle } from '@lambda-house/workbench';
import { pluginRegistry, usePluginVersion } from '../plugins';
import { SHIPPED_PLUGINS } from '../plugins/shipped';
import { useIncidentState } from '../utils/incidents';
import { runtimePluginApi, runtimePlugins, useRuntimePluginState, type RuntimePluginState } from '../plugins/runtime';
import { FEATURE, featureOn, useFeatures } from '../utils/features';
import { cardState, folderErrors, pluginCards, waitsForApproval, type CardState, type PluginCard } from '../utils/pluginCards';
import { pluginLinksApi, type LinkDefaults, type LinkSnapshot, type PluginLink, type PluginLinksApi } from '../utils/pluginLinks';
import { FeatureGate } from './FeaturesSettings';
import { toLinks, usePluginLinks } from './usePluginLinks';

// Settings → Plugins: one card per runtime plugin (MCR-685), then the
// built-in ones. Approving and trusting are native dialogs of ui_plugins.rs;
// nothing here can answer them.

const clock = (ts: number) => new Date(ts).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });

/** When the source was last built, and what its builds wait for */
function buildLine({ state, lastBuildAt, durationMs, watchPending, nextBuildAt }: LinkSnapshot['status']): string {
  const took = typeof durationMs === 'number' ? ` (${durationMs < 1000 ? `${durationMs} ms` : `${(durationMs / 1000).toFixed(1)} s`})` : '';
  const parts = [state === 'building' ? 'Building…' : lastBuildAt ? `Last build ${clock(lastBuildAt)}${took}` : 'Not built yet'];
  if (watchPending) parts.push('edits are not watched yet');
  if (nextBuildAt) parts.push(`the source changed during the build, next build at ${clock(nextBuildAt)}`);
  return `${parts.join('; ')}. ${watchPending ? '' : 'An edit builds it again.'}`.trim();
}

const Field = ({ label, name, description, value, placeholder, disabled, onChange }: {
  label: string; name: string; description?: string; value: string; placeholder?: string; disabled: boolean; onChange: (value: string) => void;
}) => (
  <SettingRow label={label} description={description} control={
    <input type="text" aria-label={name} className="hs-local-field hs-local-url" value={value} placeholder={placeholder} disabled={disabled} onChange={(e) => onChange(e.target.value)} />
  } />
);

/** The npm script's command names the plugin: it follows the ID until the person writes their own */
const SCRIPT = 'npm run plugin:build ';

function NewLink({ from, taken, busy, onError, onSave, onCancel }: {
  from: LinkDefaults; taken: (id: string) => boolean; busy: boolean; onError: (message: string) => void; onSave: (link: PluginLink) => void; onCancel: () => void;
}) {
  const [draft, setDraft] = useState(from);
  const save = () => {
    const link = { id: draft.id.trim(), sourceDir: draft.sourceDir, buildCommand: draft.buildCommand.trim(), buildCwd: draft.buildCwd.trim() };
    if (!link.id) onError('Enter a plugin ID (lowercase letters, digits, - or _).');
    else if (!link.buildCommand) onError('Enter a build command.');
    else if (!link.buildCwd) onError('Enter a working folder for the build command.');
    else if (taken(link.id)) onError(`Plugin "${link.id}" is already linked. Edit or unlink the existing entry first.`);
    else onSave(link);
  };
  return (
    <div className="settings-card settings-runtime-plugin" role="group" aria-label="New plugin source link">
      <Field label="Plugin ID" name="New plugin ID" description="Must match the id in manifest.json." value={draft.id} disabled={busy}
        onChange={(id) => setDraft((d) => ({ ...d, id, buildCommand: d.id && d.buildCommand === SCRIPT + d.id ? SCRIPT + id.trim() : d.buildCommand }))} />
      <SettingRow label="Source folder" description={<code>{draft.sourceDir}</code>} control={null} />
      <Field label="Build command" name="New build command" description="Runs in your login shell environment, now and after each edit." value={draft.buildCommand}
        placeholder={`${SCRIPT}my-plugin`} disabled={busy} onChange={(buildCommand) => setDraft((d) => ({ ...d, buildCommand }))} />
      <Field label="Working folder" name="New working folder" value={draft.buildCwd} disabled={busy} onChange={(buildCwd) => setDraft((d) => ({ ...d, buildCwd }))} />
      <div className="settings-plugin-link-actions">
        <Button variant="primary" size="sm" disabled={busy} onClick={save}>Link &amp; build</Button>
        <Button size="sm" disabled={busy} onClick={onCancel}>Cancel</Button>
      </div>
    </div>
  );
}

function EditLink({ link, busy, onError, onSave, onCancel }: {
  link: PluginLink; busy: boolean; onError: (message: string) => void; onSave: (link: PluginLink) => void; onCancel: () => void;
}) {
  const [buildCommand, setCommand] = useState(link.buildCommand);
  const [buildCwd, setCwd] = useState(link.buildCwd);
  const save = () => {
    if (!buildCommand.trim() || !buildCwd.trim()) onError('Build command and working folder must not be empty.');
    else onSave({ ...link, buildCommand: buildCommand.trim(), buildCwd: buildCwd.trim() });
  };
  return (
    <div>
      <Field label="Build command" name={`Build command for ${link.id}`} value={buildCommand} disabled={busy} onChange={setCommand} />
      <Field label="Working folder" name={`Working folder for ${link.id}`} value={buildCwd} disabled={busy} onChange={setCwd} />
      <div className="settings-plugin-link-actions">
        <Button variant="primary" size="sm" disabled={busy} onClick={save}>Save</Button>
        <Button size="sm" disabled={busy} onClick={onCancel}>Cancel</Button>
      </div>
    </div>
  );
}

const ACTION: Record<NonNullable<CardState['action']>, string> = { approve: 'Review and approve…', build: 'Build again', retry: 'Try again', move: 'Move link…' };

function Card({ card, state, dir, busy, linksBlocked, editing, children, on }: {
  card: PluginCard; state: CardState; dir: string; busy: boolean; /** Nothing can be done with the links now: an approval can */ linksBlocked: boolean; editing: boolean; children?: ReactNode;
  on: {
    main: (action: NonNullable<CardState['action']>) => void; approve: () => void; revoke: () => void;
    rebuild: () => void; edit: () => void; unlink: () => void; /** Absent: it cannot be switched now */ trust?: (on: boolean) => void;
  };
}) {
  const title = useId();
  const { id, name, known, link } = card;
  const { action } = state;
  const details = [
    { label: 'Plugin ID', value: id, mono: true },
    ...(link ? [
      { label: 'Source folder', value: link.sourceDir, mono: true },
      { label: 'Build command', value: link.buildCommand, mono: true },
      { label: 'Working folder', value: link.buildCwd, mono: true },
    ] : []),
    ...(known ? [
      { label: 'Files in', value: dir, mono: true },
      { label: 'SHA-256', value: known.digest, mono: true },
    ] : []),
    ...(known?.approvedDigest && known.approvedDigest !== known.digest ? [{ label: 'Approved SHA-256', value: known.approvedDigest, mono: true }] : []),
  ];
  return (
    <div className={`settings-card settings-runtime-plugin${action ? ` is-${state.tone}` : ''}`} role="group" aria-labelledby={title} data-plugin={id}>
      <div className="settings-runtime-plugin-head">
        <div className="settings-plugin-icon" aria-hidden="true"><Puzzle size={16} /></div>
        <div className="settings-plugin-body">
          <div className="settings-plugin-title">
            <span className="settings-plugin-name" id={title}>{name}</span>
            {known && <span className="settings-plugin-id">{known.manifest.version}</span>}
            <Badge tone={state.tone} dot>{state.label}</Badge>
            {link?.trusted && <Badge tone="accent" title="Its builds run without asking you">Trusted source</Badge>}
          </div>
          {state.text && <p className="settings-plugin-desc" role={state.tone === 'danger' ? 'alert' : undefined}>{state.text}</p>}
          {known?.manifest.description && <p className="settings-plugin-desc">{known.manifest.description}</p>}
        </div>
        <div className="settings-runtime-plugin-main">
          {action && <Button variant="primary" size="sm" disabled={action === 'build' || action === 'move' ? linksBlocked : busy} onClick={() => on.main(action)}>{ACTION[action]}</Button>}
          {card.enabled !== undefined && !card.shipped && <SettingsToggle label={`Toggle ${name}`} checked={card.enabled} onChange={(next) => pluginRegistry.setEnabled(id, next)} />}
        </div>
      </div>
      {link && !card.former && <div>
        <SettingRow label="Linked source" description={buildLine(link.status)} control={action !== 'build' &&
          <Button size="sm" disabled={linksBlocked || link.status.state === 'building'} onClick={on.rebuild}>{link.status.lastBuildAt ? 'Rebuild now' : 'Build now'}</Button>} />
        {(on.trust || link.trusted) && <SettingRow label="Trust this source"
          description={link.trusted
            ? 'On: whatever is written in its folder, by an agent too, is built and runs with full access without asking you.'
            : 'Off: each new build waits for your approval. On, builds run at once, also of code an agent wrote.'}
          control={<SettingsToggle label={`Trust the source of ${name}`} checked={!!link.trusted} onChange={(next) => { if (!(next ? linksBlocked : busy)) on.trust?.(next); }} />} />}
      </div>}
      {children}
      <div className="settings-runtime-plugin-foot">
        <details>
          <summary>Details</summary>
          <DescList className="settings-plugin-details" items={details} />
          {link?.status.output && <pre className="settings-plugin-link-output" tabIndex={0} aria-label={`Build log of ${name}`}>{link.status.output}</pre>}
        </details>
        <div className="settings-plugin-link-actions">
          {action !== 'approve' && waitsForApproval(card) && <Button variant="ghost" size="sm" disabled={busy} onClick={on.approve}>{ACTION.approve}</Button>}
          {link && !editing && !card.former && <Button variant="ghost" size="sm" disabled={linksBlocked} onClick={on.edit}>Edit link</Button>}
          {link && <Button variant="ghost" size="sm" disabled={linksBlocked} onClick={on.unlink}>Unlink</Button>}
          {known?.approvedDigest !== undefined && <Button variant="ghost" size="sm" disabled={busy} onClick={on.revoke}>Revoke approval</Button>}
        </div>
      </div>
    </div>
  );
}

/** A plugin that comes with the app: its one switch, whichever copy of it runs */
function ShippedRow({ id, state: { loaded, shippedErrors } }: { id: string; state: RuntimePluginState }) {
  const { name, description } = SHIPPED_PLUGINS.find((p) => p.id === id)!;
  const enabled = pluginRegistry.isEnabled(id);
  const own = loaded.get(id);
  const error = enabled && !own ? shippedErrors.get(id) : undefined;
  return (
    <SettingRow label={name} description={<>
      {description}
      {own && <> Your own copy, version {own.manifest.version}, is used instead of the one that comes with Agent MCR.</>}
      {error && <span role="alert" className="settings-plugin-row-error">It does not run: {error}. Switch it off and on to try again.</span>}
    </>} control={<SettingsToggle label={`Toggle ${name}`} checked={enabled} onChange={(on) => pluginRegistry.setEnabled(id, on)} />} />
  );
}

function BuiltInPlugins({ state }: { state: RuntimePluginState }) {
  const shipped = (id: string) => SHIPPED_PLUGINS.some((p) => p.id === id);
  // The app's own parts (required) are always on: not listed
  const plugins = pluginRegistry.workbench.listPlugins().filter((p) => !p.required && (shipped(p.id) || !state.loaded.has(p.id)));
  if (plugins.length === 0) return null;
  return (
    <div className="settings-plugins-built-in">
      <SettingsSection title="Built-in plugins" description="Parts of Agent MCR you can switch on and off. A change applies at once.">
        <div className="settings-card">
          {plugins.map((p) => shipped(p.id) ? <ShippedRow key={p.id} id={p.id} state={state} /> : (
            <SettingRow key={p.id} label={p.name} description={p.description} control={
              <SettingsToggle label={`Toggle ${p.name}`} checked={p.enabled} onChange={(on) => pluginRegistry.setEnabled(p.id, on)} />
            } />
          ))}
        </div>
      </SettingsSection>
    </div>
  );
}

export function PluginsPage({ api = pluginLinksApi }: { api?: PluginLinksApi }) {
  usePluginVersion();
  const on = featureOn(useFeatures((s) => s.status), FEATURE.runtimePlugins);
  const state = useRuntimePluginState();
  const [invalid, setInvalid] = useIncidentState('settings.plugins.invalid', '');
  const [failed, setFailed] = useIncidentState('settings.plugins.failed', '');
  const [unreadable, setUnreadable] = useIncidentState('settings.plugins.unread', '');
  const links = usePluginLinks(api, setInvalid, setUnreadable, setFailed);
  /** `replaces`: the link at a former id that goes when this one is saved */
  const [draft, setDraft] = useState<LinkDefaults & { replaces?: string } | null>(null);
  // Another source over an open form (a picked folder, a link to move) starts the form again
  const [picked, setPicked] = useState(0);
  const [editing, setEditing] = useState('');

  const cards = pluginCards(state, links.links, (id) => pluginRegistry.isEnabled(id), on);
  const waiting = cards.filter((card) => cardState(card, on).action).length;
  const blocked = links.busy || links.unread;
  const empty = links.read && cards.length === 0 && !draft;

  const open = (from: NonNullable<typeof draft>) => {
    setDraft(from);
    setPicked((n) => n + 1);
  };
  const pick = () => links.run(async () => {
    const found = await api.pickSource();
    if (found) open(found);
  });
  const trust = (id: string, next: boolean) => links.run(async () => {
    // What was built before it was trusted is not approved: a new build is
    try {
      if (await runtimePluginApi.trust(id, next)) await api.rebuild(id);
      else if (!next) links.untrusted(id);
    } finally { await links.refresh(); }
  });
  const approve = (id: string) => links.run(() => runtimePluginApi.approve(id));
  const linkButton = <Button size="sm" disabled={blocked || links.stopped} onClick={() => void pick()}>Link plugin source…</Button>;

  return (
    <>
      <SettingsSection
        title="Your plugins"
        badge={<>
          {waiting > 0 && <Badge tone="warn">{waiting === 1 ? '1 needs you' : `${waiting} need you`}</Badge>}
          {!empty && <span className="settings-plugins-link">{linkButton}</span>}
        </>}
        description={empty ? undefined : "A plugin is code with the app's full access: it can read your sessions, type into their terminals and run commands as you."}
      >
        <FeatureGate id={FEATURE.runtimePlugins}>{null}</FeatureGate>
        {failed && <div role="alert" className="settings-plugin-errors">{failed}</div>}
        {unreadable && <div role="alert" className="settings-plugin-errors">{unreadable}</div>}
        {invalid && <div role="alert" className="settings-plugin-errors">{invalid}</div>}
        {folderErrors(state).map((message) => <div key={message} role="alert" className="settings-plugin-errors">{message}</div>)}
        {links.stopped && <div role="status" className="settings-card settings-card--padded">
          <p className="settings-section-description">
            Background processes are stopped or not allowed, so linked sources are not shown or built. Allow them in <strong>Settings → Harnesses → Background processes</strong>.
          </p>
          <div className="settings-plugin-link-actions"><Button size="sm" onClick={() => void links.refresh()}>Retry</Button></div>
        </div>}
        {draft && <NewLink key={picked} from={draft} taken={(id) => links.links.some((l) => l.id === id)} busy={blocked} onError={setFailed} onCancel={() => setDraft(null)}
          onSave={(link) => void links.save([...toLinks(links.links).filter((l) => l.id !== draft.replaces), link], link.id).then((ok) => { if (ok) setDraft(null); })} />}
        {cards.map((card) => {
          const { id, link } = card;
          return (
            <Card key={id} card={card} state={cardState(card, on)} dir={state.dir} busy={links.busy} linksBlocked={blocked} editing={editing === id} on={{
              main: (action) => {
                if (action === 'move') open({ ...card.former!.moved!, replaces: id });
                else void (action === 'approve' ? approve(id) : action === 'build' ? links.rebuild(id) : links.run(() => runtimePlugins.retry(id)));
              },
              approve: () => void approve(id),
              revoke: () => void links.run(async () => { await runtimePluginApi.revoke(id); links.untrusted(id); await links.refresh(); }),
              rebuild: () => void links.rebuild(id),
              edit: () => setEditing(id),
              unlink: () => void links.save(toLinks(links.links).filter((l) => l.id !== id)).then((ok) => {
                // Without its source, the copy built from it gives way to the shipped one
                if (ok && card.shipped) return links.run(() => runtimePluginApi.revoke(id));
              }),
              // Off, the backend refuses to trust; what is trusted can always be ended
              trust: on || link?.trusted ? (next) => void trust(id, next) : undefined,
            }}>
              {link && editing === id && <EditLink link={toLinks([link])[0]} busy={blocked} onError={setFailed} onCancel={() => setEditing('')}
                onSave={(next) => void links.save(toLinks(links.links).map((l) => (l.id === id ? next : l))).then((ok) => { if (ok) setEditing(''); })} />}
            </Card>
          );
        })}
        {empty && <div className="settings-card settings-card--padded">
          <p className="settings-section-description">A plugin changes how Agent MCR looks or works; link the folder with its source, and Agent MCR builds it for you to approve.</p>
          <div className="settings-plugin-link-actions">{linkButton}</div>
        </div>}
      </SettingsSection>
      <BuiltInPlugins state={state} />
    </>
  );
}

export default PluginsPage;
