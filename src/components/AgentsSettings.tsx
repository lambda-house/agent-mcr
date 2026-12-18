import React, { useEffect, useState } from 'react';
import { useIncidentState } from '../utils/incidents';
import { SettingRow } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import { harnessApi, type AgentCheck, ANTIGRAVITY_PLUGIN_INSTALL, AGENTS_CHECKED } from '../utils/harness';
import { BEST_EFFORT_GUARD, useAgents, type AgentInfo } from '../utils/agents';
import { openExternal } from '../utils/tauri';
import { ChannelBadge } from './ChannelBadge';
import AgentMark from './AgentMark';

/** What each gap of the agent contract (`envelope::Gap`) means for the person */
export const GAP_TEXT: Record<string, string> = {
  turns: 'cannot tell a turn from an idle prompt, so it takes no tasks',
  prompt: 'its questions are seen only on its screen, by you',
  conversation: 'its conversation is not linked to the session',
  mcp: 'gets no Agent MCR tools as MCP',
  permissions: 'no permission mode a role can set',
  history: 'its conversations are not in History or Usage',
  resume: 'cannot continue a conversation',
};

const HISTORY: Record<AgentInfo['history'], string> = { jsonl: 'its transcripts', database: 'its own database', none: 'none Agent MCR reads' };

/** One agent's facts in a line: kind and level, modes, history, gaps */
export function agentFacts(a: AgentInfo): string {
  if (a.kind === 'terminal') return a.program ? `Terminal: Agent MCR hosts it, and gives it no tasks, roles or supervisor seat. Runs ${a.program}.` : 'Terminal: your login shell.';
  // The modes a role may name: never the Auto rung, which every role is refused until D18a (MCR-407)
  const settable = a.ladder ? a.ladder.filter(r => r.rung !== 'auto').map(r => r.word) : a.rungs;
  const parts = [
    `Agent, level ${a.level}${a.takesTasks ? ', takes tasks' : ''}${a.canSupervise ? ', can be the Supervisor' : ''}`,
    // The launch mode stands apart from the modes a role can set: Antigravity starts in accept-edits, and no role sets one (review r6, 5)
    settable.length ? `modes ${settable.join(', ')}${a.bareMode ? ` (starts in ${a.bareMode})` : ''}` : `${a.bareMode ? `starts in ${a.bareMode}, ` : ''}no modes a role can set`,
    `history: ${HISTORY[a.history]}${a.resume ? ', resumable' : ''}`,
  ];
  if (a.inference.length) parts.push(`inference: ${a.inference.join(', ')}`);
  const line = `${parts.join('; ')}.${a.guard === 'permissionBestEffort' ? ` ${BEST_EFFORT_GUARD}` : ''}`;
  return a.gaps.length ? `${line} Not yet: ${a.gaps.map(g => GAP_TEXT[g] ?? g).join('; ')}.` : line;
}

/**
 * Where a PATH goes that the check (a login shell without a terminal) reads, by the shell its line ran
 * (review r19, 2), which `profile` names: a fish or other account runs zsh or sh there, as sessions do
 * (review r20, 1). None on Windows: cmd.exe reads no profile, and the check reads PATH itself
 */
function pathWhere(profile: string | undefined): { shell: string; where: string } | null {
  switch (profile) {
    case '~/.zshrc': return { shell: 'zsh', where: '~/.zprofile or ~/.zshenv' };
    case '~/.bash_profile': return { shell: 'bash', where: '~/.bash_profile, outside any test for a terminal' };
    case '~/.profile': return { shell: 'sh', where: '~/.profile, outside any test for a terminal' };
    default: return null;
  }
}

/**
 * Settings → Agents (MCR-406): every agent and terminal program Agent MCR runs, read-only. There is
 * no switch: an installed agent is offered in every new-session menu. One that is not installed links
 * its maker's install guide, opened in the browser on a click only.
 */
export const AgentsSettings: React.FC = () => {
  const agents = useAgents();
  const [check, setCheck] = useState<AgentCheck | null>(null);
  const [checking, setChecking] = useState(true);
  const [pluginBusy, setPluginBusy] = useState(false);
  const [pluginError, setPluginError] = useIncidentState('agents.install.failed', '');
  const refreshCheck = (active = () => true) =>
    Promise.resolve()
      .then(() => harnessApi.agentCheck())
      .then(c => {
        if (active()) setCheck(c ?? null);
        if (c?.checked === 'done' && active()) window.dispatchEvent(new CustomEvent(AGENTS_CHECKED, { detail: c }));
      })
      .catch(() => {});
  useEffect(() => {
    // Only this effect's own run speaks: a tab closed meanwhile, or StrictMode's first run, says nothing (review r22, 4; r23, 3)
    let live = true;
    refreshCheck(() => live).finally(() => { if (live) setChecking(false); });
    return () => { live = false; };
  }, []);
  const installPlugin = async () => {
    if (pluginBusy) return;
    setPluginBusy(true);
    setPluginError('');
    try {
      await harnessApi.install(ANTIGRAVITY_PLUGIN_INSTALL, '', 100, 24);
      setTimeout(() => { void refreshCheck(); }, 1500);
    } catch (e) {
      setPluginError(e instanceof Error ? e.message : String(e));
    } finally {
      setPluginBusy(false);
    }
  };
  const done = check?.checked === 'done';
  const plugin = check?.antigravityPlugin ?? null;
  const pluginControl = () => {
    if (!plugin) return null;
    if (plugin.state === 'current') {
      return <span title={`Installed at ${plugin.installedPath}. Remove before downgrading with: ${plugin.uninstallCommand}`}> · Plugin active</span>;
    }
    if (plugin.state === 'foreign') {
      return <span title={`Existing folder at ${plugin.installedPath} is not managed by Agent MCR`}> · Custom agent-mcr plugin present</span>;
    }
    const label = plugin.state === 'stale' ? 'Update plugin' : 'Install plugin';
    const note = plugin.state === 'stale' ? 'Plugin update available' : 'Plugin not installed';
    return (
      <>
        {' · '}
        <span>{note}</span>{' '}
        <button type="button" className="btn-secondary" disabled={pluginBusy} onClick={() => void installPlugin()} title={plugin.installCommand}>
          {pluginBusy ? 'Installing…' : label}
        </button>
        {pluginError && <span className="settings-error"> {pluginError}</span>}
      </>
    );
  };
  const state = (a: AgentInfo) => {
    if (!a.program) return <span>Always there</span>;
    const found = check?.agents.find(f => f.id === a.id);
    if (found && (found.path || found.function)) {
      return (
        <>
          <span title={found.path ?? 'a zsh function'}>Installed{found.version ? ` ${found.version}` : ''}</span>
          {a.id === 'antigravity' && pluginControl()}
        </>
      );
    }
    // PATH reads the working folder, or is longer than the check reads: a miss here may be found where the
    // session starts (review r7, 3), so this comes before any copy off PATH, kept as detail (review r8)
    const offPath = found?.elsewhere ? (check?.profile ? `Add this line to ${check.profile}: ${found.elsewhere.line}` : `Run this once in PowerShell: ${found.elsewhere.line}`) : '';
    if (done && check?.byFolder) return <span title={`Your PATH looks in the project folder, or is too long to read whole: each start checks in its folder.${found?.elsewhere ? ` Another copy is at ${found.elsewhere.path}, not on PATH. ${offPath}` : ''}`}>Per project</span>;
    // Installed, but where no session's line looks (review r4): the fix is a PATH line, not an install.
    // On Windows (no profile) the line is a one-time PowerShell command that sets the user PATH (review r5)
    if (found?.elsewhere) return <span title={offPath}>Not on PATH: {found.elsewhere.path}</span>;
    if (checking) return <span role="status">Checking…</span>;
    if (!done) return <span>Could not check</span>;
    return <span>Not installed{a.installDocs && <> · <a href={a.installDocs} onClick={e => { e.preventDefault(); void openExternal(a.installDocs!).catch(() => {}); }}>Install guide</a></>}</span>;
  };
  return (
    <SettingsSection title="Agents">
      <p className="settings-section-description">
        Every agent Agent MCR runs, and what it can rely on from each. There is nothing to turn on: an agent you have installed is offered in every new-session menu. The Supervisor's agent is its role's, in Settings → Roles.
      </p>
      {!agents.length && <p role="status">Loading agents…</p>}
      {agents.length > 0 && <div className="settings-card">
        {agents.map(a => <SettingRow key={a.id}
          label={<span className="hs-agent-name"><AgentMark profile={a.id} size={13}/> {a.label} <ChannelBadge channel={a.channel}/></span>}
          description={agentFacts(a)}
          control={state(a)}/>)}
      </div>}
      {/* The check asks your login shell as a session's line does, but with no terminal attached: PATH set only for
          a terminal (`[[ -t 0 ]]`) is not seen, and the agent is hidden from the menus (review r18) */}
      {done && check && (where => where && agents.some(a => a.program && !check.agents.some(f => f.id === a.id && (f.path || f.function || f.elsewhere))) && <p className="settings-section-description">
        Installed, but shown as not installed? Agent MCR looks for agents with a login shell ({where.shell}, as sessions start), without a terminal attached. A PATH that a profile sets only inside a terminal is not seen: set it in {where.where} instead, then open this tab again.
      </p>)(pathWhere(check.profile))}
    </SettingsSection>
  );
};

export default AgentsSettings;
