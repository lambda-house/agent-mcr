import { incident } from '../utils/incidents';
import React, { useEffect, useState } from 'react';
import { Bot, FlaskConical, Info, Link2, Server, ShieldCheck, SquareTerminal, Terminal, Users } from 'lucide-react';
import { Button, SettingRow } from '@lambda-house/ui';
import { SettingsSection, pluginsTab, type SettingsTab } from '@lambda-house/workbench';
import { getAppVersion } from '../utils/tauri';
import { harnessApi, type UpdateCheck } from '../utils/harness';
import { UPDATE_FOUND, UPDATE_LAST, UPDATE_LOOK, notesFor, releaseUrl, startUpdate, updateCommand } from '../utils/update';
import { history } from '../utils/changelog';
import { UpdateHistory } from './UpdateHistory';
import { openExternal } from '../utils/tauri';
import { useStore } from '../store';
import { useSessionsView } from '../sessionsView';
import { pluginRegistry } from '../plugins';
import PluginsPage from './PluginsPage';
import { CellsLogo } from './CellsLogo';
import HarnessSettingsSection from './HarnessSettingsSection';
import InferenceSettingsPage from './InferenceSettings';
import RolesSettings from './RolesSettings';
import ReferenceLinksSettings from './ReferenceLinksSettings';
import AgentsSettings from './AgentsSettings';
import AutoModeSettings from './AutoModeSettings';
import FeaturesSettings, { FeatureGate } from './FeaturesSettings';
import TerminalSettings from './TerminalSettings';
import { FEATURE } from '../utils/features';
import { documentWindowPath } from '../utils/documentWindow';

// Agent MCR's own tabs in the workbench's Settings dialog: about, the
// terminal font, the harnesses, the roles, the local model server, the plugins to switch. The reader, the journal, the workbench
// and Agent MCR's plugins bring theirs.

const About: React.FC = () => {
  const [version, setVersion] = useState<string | null>(null);
  const [look, setLook] = useState(() => localStorage.getItem(UPDATE_LOOK) !== 'off');
  const [checking, setChecking] = useState(false);
  const [said, setSaid] = useState('');
  const [offer, setOffer] = useState<UpdateCheck | null>(null);
  const [starting, setStarting] = useState(false);
  const [historyShown, setHistoryShown] = useState(false);
  // Started here: the terminal is shown in Live, where the window starts again when Homebrew is done
  const update = () => {
    if (offer?.via !== 'brew') return;
    setStarting(true); setSaid('');
    harnessApi.status().then(s => startUpdate(offer, s.home)).then(id => {
      useStore.getState().setSettingsOpen(false);
      useSessionsView.getState().openLive(id);
    }).catch(e => { setSaid(incident('updates.start.failed', String(e))); setStarting(false); });
  };
  useEffect(() => { getAppVersion().then(setVersion).catch(() => {}); }, []);
  const check = () => {
    setChecking(true); setSaid(''); setOffer(null);
    harnessApi.updateCheck().then(found => {
      localStorage.setItem(UPDATE_LAST, String(Date.now()));
      if (found.via === null) setSaid('Homebrew did not install this copy of Agent MCR, so it is not updated from here: download a new version from the releases page.');
      else if (!found.newer) setSaid(`Agent MCR ${found.running} is the newest Homebrew has (${found.latest}).${found.updateFailed ? ` Homebrew could not update every tap: ${found.updateFailed}` : ''}`);
      else { setOffer(found); window.dispatchEvent(new CustomEvent(UPDATE_FOUND, { detail: found })); }
    }).catch(e => setSaid(incident('updates.check.failed', String(e)))).finally(() => setChecking(false));
  };
  return (
    <SettingsSection title="About">
      <div className="mcr-about"><CellsLogo size={40}/><span><strong>Agent MCR</strong><small>Agent Mission Control Room</small></span></div>
      <div className="settings-card">
        <SettingRow
          label="Version"
          description={version ? `Agent MCR ${version}.` : ''}
          control={null}
        />
        <SettingRow label="Credits" description="Developed by Lambda House. Published by Paystream B.V." control={null} />
        <SettingRow
          label="Look for updates"
          description={<>Once a day Agent MCR asks Homebrew whether a newer version is out, and offers it at the top of the Live list. Homebrew makes the request; the app sends nothing itself. Updating runs <code>brew upgrade --cask agent-mcr</code> on your click, and only for a copy Homebrew installed.{said ? <><br/>{said}</> : null}
            {offer?.via === 'brew' && <><br/><strong>Agent MCR {offer.latest} is out</strong>; this is {offer.running}. {notesFor(offer).length ? null : <a href={releaseUrl(offer.latest)} onClick={e => { e.preventDefault(); void openExternal(releaseUrl(offer.latest)).catch(() => {}); }}>What's new</a>}<br/>{notesFor(offer).length > 0 && <UpdateHistory releases={notesFor(offer)} label={`What Agent MCR ${offer.latest} brings`}/>}Update now runs <code>{updateCommand(offer)}</code> in a terminal in Live; answer it there if it asks. When the new version is installed, Agent MCR starts again. Sessions keep running.</>}</>}
          control={<span style={{ display: 'inline-flex', gap: 8, alignItems: 'center' }}>
            {offer?.via === 'brew' && <Button variant="primary" size="sm" disabled={starting} onClick={update}>{starting ? 'Starting…' : 'Update now'}</Button>}
            <Button size="sm" disabled={checking} onClick={check}>{checking ? 'Checking…' : 'Check now'}</Button>
            <input type="checkbox" aria-label="Look for updates" checked={look} onChange={e => { setLook(e.target.checked); localStorage.setItem(UPDATE_LOOK, e.target.checked ? 'on' : 'off'); }}/>
          </span>}
        />
        <SettingRow
          label="Update history"
          description="What changed in each version of Agent MCR, newest first, as this version knows it."
          control={<Button size="sm" aria-expanded={historyShown} onClick={() => setHistoryShown(v => !v)}>{historyShown ? 'Hide' : 'Show'}</Button>}
        />
        {historyShown && <UpdateHistory releases={history} running={version}/>}
      </div>
    </SettingsSection>
  );
};

export function appSettingsTabs(): SettingsTab[] {
  return [
    { id: 'about', label: 'About', icon: <Info size={15} />, group: 'Application', order: 90, render: () => <About /> },
    { id: 'agents', label: 'Agents', icon: <Bot size={15} />, group: 'Workspace & Agent', order: 69, render: () => <AgentsSettings /> },
    { id: 'harnesses', label: 'Harnesses', icon: <Terminal size={15} />, group: 'Workspace & Agent', order: 70, render: () => <HarnessSettingsSection /> },
    { id: 'roles', label: 'Roles', icon: <Users size={15} />, group: 'Workspace & Agent', order: 71, render: () => <FeatureGate id={FEATURE.supervision}><RolesSettings initialRole={useStore.getState().settingsTarget === 'supervisor' ? 'supervisor' : undefined} /></FeatureGate> },
    // The app's commands for it answer the main window only
    ...(documentWindowPath ? [] : [{ id: 'auto-mode', label: 'Auto mode', icon: <ShieldCheck size={15} />, group: 'Workspace & Agent', order: 71.5, render: () => <AutoModeSettings /> }]),
    { id: 'inference', label: 'Inference', icon: <Server size={15} />, group: 'Workspace & Agent', order: 72, render: () => <FeatureGate id={FEATURE.localModel}><InferenceSettingsPage /></FeatureGate> },
    { id: 'links', label: 'Links', icon: <Link2 size={15} />, group: 'Workspace & Agent', order: 73, render: () => <FeatureGate id={FEATURE.referenceLinks}><ReferenceLinksSettings /></FeatureGate> },
    // A memory window has no terminals, and the main window would not see a change made there
    ...(documentWindowPath ? [] : [{ id: 'terminal', label: 'Terminal', icon: <SquareTerminal size={15} />, group: 'Application', order: 15, render: () => <TerminalSettings /> }]),
    { id: 'features', label: 'Features', icon: <FlaskConical size={15} />, group: 'Application', order: 80, render: () => <FeaturesSettings /> },
    // The workbench's tab, with a page that also shows runtime plugins, their approval and their linked source
    { ...pluginsTab(pluginRegistry.workbench), render: () => <PluginsPage /> },
  ];
}
