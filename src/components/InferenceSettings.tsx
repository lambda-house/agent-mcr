import { useIncidentState } from '../utils/incidents';
import { useEffect, useState } from 'react';
import { Button, SettingRow } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import { harnessApi, type InferenceApi, type InferenceEndpoint, type InferenceRead, type InferenceSettings } from '../utils/harness';
import { agentLabel } from '../utils/agents';

export const INFERENCE_DESCRIPTION = 'Model servers of your own (Ollama, LM Studio, llama.cpp, vLLM, a gateway), on this Mac or another, kept once and used by every agent that speaks their API. A role names one in Settings → Roles; an agent\'s default here is used when its role names neither a model nor an endpoint. No key is used: run a server that needs none. Agent MCR does not contact the servers; the agents do. A session on an endpoint runs apart from your own agent settings, logins and environment: in its own agent home, with only your PATH, home, locale and terminal. Qwen Code takes no endpoint yet. Its conversations are not in History yet, and Windows does not start one yet. Running sessions keep what they were started with.';

/** What each API is, which agents speak it, and the base URL it wants */
export const APIS: { api: InferenceApi; label: string; url: string }[] = [
  { api: 'openai-chat', label: 'OpenAI chat completions', url: 'http://127.0.0.1:11434/v1' },
  { api: 'openai-responses', label: 'OpenAI Responses', url: 'http://127.0.0.1:11434/v1' },
  { api: 'anthropic-messages', label: 'Anthropic messages', url: 'http://127.0.0.1:11434' },
];
const URL_HINT: Record<InferenceApi, string> = {
  'openai-chat': 'The address before /chat/completions. Ollama: http://127.0.0.1:11434/v1, LM Studio: http://127.0.0.1:1234/v1, llama.cpp: http://127.0.0.1:8080/v1.',
  'openai-responses': 'The address before /responses. Ollama: http://127.0.0.1:11434/v1, vLLM: http://127.0.0.1:8000/v1.',
  'anthropic-messages': 'The address before /v1/messages, without /v1. Ollama: http://127.0.0.1:11434.',
};

/** The ids typed one per line (or separated by spaces or commas), without blanks or repeats. */
export const parseModelIds = (text: string): string[] => [...new Set(text.split(/[\s,]+/).map(s => s.trim()).filter(Boolean))];

/** An id for a new endpoint that none has yet */
export function newEndpointId(endpoints: InferenceEndpoint[]): string {
  let id = 'local';
  for (let n = 2; endpoints.some(e => e.id === id); n++) id = `local-${n}`;
  return id;
}

/** The settings as text with every object's keys in order, so two of the same content compare equal whatever order the service sent */
export const canonical = (v: unknown): string => JSON.stringify(v, (_, x) => x && typeof x === 'object' && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)) : x);

/** What two settings are compared by: content, not key order, and `keyed: false` as absent */
const same = (s: InferenceSettings) => canonical({ endpoints: s.endpoints.map(({ keyed, ...e }) => keyed ? { ...e, keyed } : e), defaults: s.defaults ?? {} });

/**
 * Drafts keep the model ids as typed; this is what is saved. `key` stays with
 * an endpoint while its id is typed, so the defaults point at the endpoint, not
 * at the text of its id: a rename, even through another endpoint's id, keeps
 * them, and a removed endpoint takes them with it (review of 1bc7d42)
 */
export interface Draft { key: number; endpoint: InferenceEndpoint; ids: string }
const toDrafts = (s: InferenceSettings): Draft[] => s.endpoints.map((endpoint, key) => ({ key, endpoint, ids: endpoint.models.join('\n') }));
/** The saved defaults as draft keys: the first endpoint of that id */
const toKeys = (s: InferenceSettings, drafts: Draft[]): Record<string, number> =>
  Object.fromEntries(Object.entries(s.defaults ?? {}).flatMap(([agent, id]) => { const d = drafts.find(d => d.endpoint.id === id); return d ? [[agent, d.key]] : []; }));
export const fromDrafts = (drafts: Draft[], defaults: Record<string, number>, speaks: Record<string, InferenceApi[]>): InferenceSettings => ({
  endpoints: drafts.map(({ endpoint: e, ids }) => {
    const models = parseModelIds(ids);
    return { ...e, id: e.id.trim(), name: e.name.trim(), baseUrl: e.baseUrl.trim(), models, defaultModel: e.defaultModel && models.includes(e.defaultModel) ? e.defaultModel : null };
  }),
  // A default whose endpoint was removed, or no longer speaks the agent's API, is dropped with it
  defaults: Object.fromEntries(Object.entries(defaults).flatMap(([agent, key]) => {
    const d = drafts.find(d => d.key === key);
    return d && (speaks[agent] ?? []).includes(d.endpoint.api) ? [[agent, d.endpoint.id.trim()]] : [];
  })),
});

/** Settings → Inference (MCR-408): the endpoints, and the endpoint each agent uses by default. One Save. */
export default function InferenceSettingsPage() {
  const [saved, setSaved] = useState<InferenceSettings | null>(null);
  const [speaks, setSpeaks] = useState<Record<string, InferenceApi[]>>({});
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [defaults, setDefaults] = useState<Record<string, number>>({});
  const [loaded, setLoaded] = useState(false);
  // Settings the page could not read are never written over
  const [unread, setUnread] = useState(false);
  // inference.json is there but not valid: shown until a save replaces it
  const [broken, setBroken] = useIncidentState('settings.inference.invalid', '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useIncidentState('settings.inference.failed', '');
  const [note, setNote] = useState('');

  const show = (r: InferenceRead) => {
    setBroken(r.error ?? '');
    setSaved(r.settings);
    setSpeaks(r.speaks ?? {});
    const ds = toDrafts(r.settings);
    setDrafts(ds);
    setDefaults(toKeys(r.settings, ds));
  };
  useEffect(() => {
    let active = true;
    harnessApi.inference().then(r => { if (active) { show(r); setLoaded(true); } })
      .catch(e => { if (active) { setError(String(e)); setUnread(true); setLoaded(true); } });
    return () => { active = false; };
  }, []);

  const next = fromDrafts(drafts, defaults, speaks);
  // A file that is not valid is replaced by any save, even of an empty list
  const changed = !!saved && (!!broken || same(next) !== same(saved));
  // What the service would refuse anyway, said before the click
  const missing = next.endpoints.map(e => !e.id ? 'Give every endpoint an id.' : !e.name ? `Give ${e.id} a name.` : /[{}]/.test(e.name) ? `${e.id}: a name without { or } (OpenCode would read {env:…} or {file:…} there).` : !e.baseUrl ? `Give ${e.id} a base URL.` : e.models.length === 0 ? `Add at least one model id to ${e.id}.` : '').find(Boolean) ?? '';
  // An edit makes the last refusal or note stale
  const touched = () => { if (!unread) setError(''); setNote(''); };
  const editAt = (i: number, patch: Partial<Draft>) => { setDrafts(ds => ds.map((d, j) => j === i ? { ...d, ...patch } : d)); touched(); };
  const editEndpoint = (i: number, patch: Partial<InferenceEndpoint>) => editAt(i, { endpoint: { ...drafts[i].endpoint, ...patch } });
  const add = () => {
    const first = APIS[0];
    setDrafts(ds => [...ds, { key: Math.max(-1, ...ds.map(d => d.key)) + 1, endpoint: { id: newEndpointId(ds.map(d => d.endpoint)), name: 'Local', baseUrl: first.url, api: first.api, models: [], defaultModel: null }, ids: '' }]);
    touched();
  };
  // Its defaults go with it, so an endpoint added later with the same id does not take them over
  const remove = (i: number) => {
    const key = drafts[i].key;
    setDefaults(d => Object.fromEntries(Object.entries(d).filter(([, k]) => k !== key)));
    setDrafts(drafts.filter((_, j) => j !== i));
    touched();
  };
  const setDefault = (agent: string, key: string) => {
    setDefaults(d => { const out = { ...d }; if (key) out[agent] = Number(key); else delete out[agent]; return out; });
    touched();
  };

  const save = async () => {
    setBusy(true); setError(''); setNote('');
    try {
      show(await harnessApi.saveInference(next));
      setNote('Saved. New sessions use it.');
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  if (!loaded) return null;
  const status = error
    ? <span role="alert" className="hs-local-error">{unread ? `The saved endpoints could not be read, so nothing can be saved over them: ${error}` : error}</span>
    : broken ? <span role="alert" className="hs-local-error">{`The saved endpoints are not valid, so no session uses them until they are fixed: ${broken} Set them here and save to replace the file.`}{missing && changed ? ` ${missing}` : ''}</span>
    : missing && changed ? <span role="status">{missing}</span>
    : note ? <span role="status">{note}</span>
    : changed ? 'Not saved yet.' : next.endpoints.length ? 'Saved.' : 'No endpoint is set.';
  const agentIds = Object.keys(speaks);
  return <SettingsSection title="Inference" description={INFERENCE_DESCRIPTION}>
    {drafts.map(({ key, endpoint: e, ids }, i) => {
      const models = parseModelIds(ids);
      const who = agentIds.filter(a => speaks[a].includes(e.api)).map(agentLabel);
      return <div className="settings-card" key={key} aria-label={`Endpoint ${e.id}`}>
        <SettingRow label="Id" description="What a role's endpoint names: lower-case letters, digits and -." control={
          <input type="text" className="hs-local-field hs-local-url" aria-label="Endpoint id" value={e.id} maxLength={32} spellCheck={false} disabled={busy} onChange={ev => editEndpoint(i, { id: ev.target.value.toLowerCase() })}/>
        }/>
        <SettingRow label="Name" description="As an agent's model list shows it." control={
          <input type="text" className="hs-local-field" aria-label="Endpoint name" value={e.name} maxLength={64} disabled={busy} onChange={ev => editEndpoint(i, { name: ev.target.value })}/>
        }/>
        <SettingRow label="API" description={who.length ? `Spoken by ${who.join(', ')}.` : 'No agent of this app speaks it.'} control={
          <select aria-label="Endpoint API" value={e.api} disabled={busy} onChange={ev => editEndpoint(i, { api: ev.target.value as InferenceApi })}>
            {APIS.map(a => <option key={a.api} value={a.api}>{a.label}</option>)}
          </select>
        }/>
        <SettingRow label="Base URL" description={`http or https, with no user name, password or query. ${URL_HINT[e.api]}`} control={
          <input type="url" className="hs-local-field hs-local-url" aria-label="Endpoint base URL" value={e.baseUrl} maxLength={512} spellCheck={false} disabled={busy} onChange={ev => editEndpoint(i, { baseUrl: ev.target.value })}/>
        }/>
        <SettingRow label="Model ids" description="The ids the server serves, one per line, as its model list names them. At least one." control={
          <textarea className="hs-local-field hs-local-ids" aria-label="Endpoint model ids" value={ids} placeholder="qwen3:8b" rows={Math.min(8, Math.max(2, ids.split('\n').length))} spellCheck={false} disabled={busy} onChange={ev => editAt(i, { ids: ev.target.value })}/>
        }/>
        <SettingRow label="Default model" description="What a session uses when its role names no model. None: the first above." control={
          <span className="hs-local-actions">
            <select aria-label="Endpoint default model" value={e.defaultModel && models.includes(e.defaultModel) ? e.defaultModel : ''} disabled={busy} onChange={ev => editEndpoint(i, { defaultModel: ev.target.value || null })}>
              <option value="">The first</option>
              {models.map(id => <option key={id} value={id}>{id}</option>)}
            </select>
            <Button size="sm" disabled={busy || unread} onClick={() => remove(i)}>Remove</Button>
          </span>
        }/>
      </div>;
    })}
    <div className="settings-card">
      <SettingRow label="Add an endpoint" description="Up to 16." control={
        <Button size="sm" disabled={busy || unread || drafts.length >= 16} onClick={add}>Add</Button>
      }/>
    </div>
    {agentIds.length > 0 && <div className="settings-card">
      {agentIds.map(agent => {
        const fits = drafts.filter(d => speaks[agent].includes(d.endpoint.api));
        return <SettingRow key={agent} label={agentLabel(agent)} description={`Used when ${agentLabel(agent)}'s role names neither a model nor an endpoint, and by a plain start.`} control={
          <select aria-label={`Default endpoint for ${agentLabel(agent)}`} value={fits.some(d => d.key === defaults[agent]) ? String(defaults[agent]) : ''} disabled={busy || unread} onChange={ev => setDefault(agent, ev.target.value)}>
            <option value="">Its own provider</option>
            {fits.map(d => <option key={d.key} value={String(d.key)}>{d.endpoint.name.trim()} ({d.endpoint.id.trim()})</option>)}
          </select>
        }/>;
      })}
    </div>}
    <div className="settings-card">
      <SettingRow label="Changes" description={status} control={
        <Button variant="primary" size="sm" disabled={busy || unread || !changed || !!missing} onClick={() => void save()}>Save</Button>
      }/>
    </div>
  </SettingsSection>;
}
