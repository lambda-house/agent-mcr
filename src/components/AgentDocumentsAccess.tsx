import { useIncidentState } from '../utils/incidents';
import { useEffect, type ReactNode } from 'react';
import { Button, SettingRow } from '@lambda-house/ui';
import { SettingsSection, type Plugin, type SettingsTab } from '@lambda-house/workbench';
import { disableAgents, enableAgents, refreshAgents, useAgents } from '@lambda-house/agents';
import { agents } from '../agents';
import { reader } from '../readerHost';
import { documentWindowPath } from '../utils/documentWindow';

// Reading the agents' documents (the agent workspace grant, src-tauri's
// `enable_agent_workspace`) in Settings, beside session access: the one place
// where it is turned off, and where it can be turned on too (behind the same
// native dialog as a session's Memory pane). The
// grant's off switch is one step away wherever it can be turned on.

/** Where the off switch is, for the text of the Memory pane. */
export const AGENT_DOCUMENTS_SETTING = 'Settings → Session access';
/** The Settings tab it is drawn in: the journal's, which holds session and agent access. */
export const AGENT_DOCUMENTS_TAB = 'session-access';

const errorText = (e: unknown) => e instanceof Error ? e.message : String(e);

export default function AgentDocumentsAccess() {
  const enabled = useAgents(agents, s => s.enabled);
  const [error, setError] = useIncidentState('documents.access.failed', '');
  const available = agents.host.available;
  // Not scanned yet in this window: ask the backend whether reading is on
  useEffect(() => {
    if (available && agents.store.getState().enabled === null) refreshAgents(agents, reader).catch(e => setError(errorText(e)));
  }, [available]);
  const act = (step: Promise<void>) => { setError(''); step.catch(e => setError(errorText(e))); };
  return (
    <SettingsSection title="Agent documents" description="The instructions, rules, memory, plans, skills and commands coding agents keep, shown in the Memory pane beside a session's terminal. Settings, keys and transcripts are never read.">
      <div className="settings-card">
        <SettingRow
          label={enabled ? 'Reading is on' : 'Reading is off'}
          description={error || (enabled
            ? 'Agent MCR reads the agents’ own folders (Claude Code, Codex, Gemini CLI) and the agent files of the folders your sessions work in. It never changes them.'
            : available ? 'Nothing is read until you turn it on.' : documentWindowPath ? 'Turned on and off in the main window.' : 'Open the desktop app to read agent documents.')}
          control={enabled
            ? <Button variant="secondary" size="sm" onClick={() => act(disableAgents(agents))}>Stop reading agent documents</Button>
            : <Button variant="primary" size="sm" disabled={!available || enabled === null} onClick={() => act(enableAgents(agents, reader))}>Read agent documents</Button>}
        />
      </div>
    </SettingsSection>
  );
}

/**
 * `plugin` with `extra` drawn under its Settings tab `tab`: Agent MCR's
 * section in a tab a shared package brings, without changing the package.
 */
export function withSettingsSection(plugin: Plugin, tab: string, extra: () => ReactNode): Plugin {
  return {
    ...plugin,
    setup: (api) => plugin.setup({
      ...api,
      contribute: (point, item) => {
        if (point === 'workbench:settings-tab' && (item as SettingsTab).id === tab) {
          const original = item as SettingsTab;
          api.contribute(point, { ...original, render: () => <>{original.render()}{extra()}</> } as typeof item);
        } else {
          api.contribute(point, item);
        }
      },
    }),
  };
}
