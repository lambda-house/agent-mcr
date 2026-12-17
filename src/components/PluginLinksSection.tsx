import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Badge, Button, SettingRow } from '@lambda-house/ui';
import { SettingsSection } from '@lambda-house/workbench';
import {
  pluginLinksApi,
  type LinkSnapshot,
  type PluginLink,
  type PluginLinksApi,
  type PluginLinksSnapshot,
} from '../utils/pluginLinks';

export const POLL_INTERVAL_MS = 1500;

interface DraftLink {
  id: string;
  sourceDir: string;
  buildCommand: string;
  buildCwd: string;
  autoCommandPrefix: string;
}

interface EditDraft {
  id: string;
  buildCommand: string;
  buildCwd: string;
}

function toLinks(items: LinkSnapshot[]): PluginLink[] {
  return items.map(({ id, sourceDir, buildCommand, buildCwd }) => ({
    id,
    sourceDir,
    buildCommand,
    buildCwd,
  }));
}

function statusBadge(state: LinkSnapshot['status']['state']): {
  tone: 'neutral' | 'ok' | 'warn' | 'danger';
  label: string;
} {
  switch (state) {
    case 'building':
      return { tone: 'warn', label: 'Building…' };
    case 'ok':
      return { tone: 'ok', label: 'OK' };
    case 'error':
      return { tone: 'danger', label: 'Error' };
    case 'idle':
    default:
      return { tone: 'neutral', label: 'Watching' };
  }
}

function formatBuildTime(ts?: number, durationMs?: number): string {
  if (!ts) return 'Not built yet';
  const time = new Date(ts).toLocaleTimeString([], {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
  return typeof durationMs === 'number' ? `Last built ${time} (${durationMs} ms)` : `Last built ${time}`;
}

export const PluginLinksSection: React.FC<{ api?: PluginLinksApi }> = ({ api = pluginLinksApi }) => {
  const [links, setLinks] = useState<LinkSnapshot[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [unread, setUnread] = useState(false);
  const [broken, setBroken] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [draft, setDraft] = useState<DraftLink | null>(null);
  const [editing, setEditing] = useState<EditDraft | null>(null);
  const [openLogs, setOpenLogs] = useState<Record<string, boolean>>({});
  const mounted = useRef(true);
  const unreadRef = useRef(false);

  const applySnapshot = useCallback((snap: PluginLinksSnapshot, clearActionError = true) => {
    setLinks(snap.links);
    setBroken(snap.error ?? '');
    if (unreadRef.current || clearActionError) {
      setError('');
    }
    unreadRef.current = false;
    setUnread(false);
  }, []);

  const refresh = useCallback(async () => {
    try {
      const snap = await api.read();
      if (!mounted.current) return;
      applySnapshot(snap, false);
      setLoaded(true);
    } catch (e) {
      if (!mounted.current) return;
      setError(e instanceof Error ? e.message : String(e));
      unreadRef.current = true;
      setUnread(true);
      setLoaded(true);
    }
  }, [api, applySnapshot]);

  useEffect(() => {
    mounted.current = true;
    void refresh();
    const timer = setInterval(() => {
      if (typeof document === 'undefined' || !document.hidden) {
        void refresh();
      }
    }, POLL_INTERVAL_MS);
    return () => {
      mounted.current = false;
      clearInterval(timer);
    };
  }, [refresh]);

  const handlePick = async () => {
    setError('');
    try {
      const defaults = await api.pickSource();
      if (!defaults || !mounted.current) return;
      setDraft({
        id: defaults.id,
        sourceDir: defaults.sourceDir,
        buildCommand: defaults.buildCommand,
        buildCwd: defaults.buildCwd,
        autoCommandPrefix: defaults.id && defaults.buildCommand === `npm run plugin:build ${defaults.id}`
          ? 'npm run plugin:build '
          : '',
      });
    } catch (e) {
      if (mounted.current) setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleDraftSave = async () => {
    if (!draft) return;
    const id = draft.id.trim();
    const buildCommand = draft.buildCommand.trim();
    const buildCwd = draft.buildCwd.trim();
    if (!id) {
      setError('Enter a plugin ID (lowercase letters, digits, - or _).');
      return;
    }
    if (!buildCommand) {
      setError('Enter a build command.');
      return;
    }
    if (!buildCwd) {
      setError('Enter a working folder for the build command.');
      return;
    }

    setBusy(true);
    setError('');
    try {
      const nextItem: PluginLink = {
        id,
        sourceDir: draft.sourceDir,
        buildCommand,
        buildCwd,
      };
      const existing = toLinks(links).filter((l) => l.id !== id);
      const snap = await api.save([...existing, nextItem], id);
      if (!mounted.current) return;
      applySnapshot(snap);
      setDraft(null);
    } catch (e) {
      if (mounted.current) setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  const handleEditSave = async () => {
    if (!editing) return;
    const buildCommand = editing.buildCommand.trim();
    const buildCwd = editing.buildCwd.trim();
    if (!buildCommand || !buildCwd) {
      setError('Build command and working folder must not be empty.');
      return;
    }
    setBusy(true);
    setError('');
    try {
      const next = toLinks(links).map((l) =>
        l.id === editing.id ? { ...l, buildCommand, buildCwd } : l,
      );
      const snap = await api.save(next);
      if (!mounted.current) return;
      applySnapshot(snap);
      setEditing(null);
    } catch (e) {
      if (mounted.current) setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  const handleUnlink = async (id: string) => {
    setBusy(true);
    setError('');
    try {
      const next = toLinks(links).filter((l) => l.id !== id);
      const snap = await api.save(next);
      if (!mounted.current) return;
      applySnapshot(snap);
      if (editing?.id === id) setEditing(null);
    } catch (e) {
      if (mounted.current) setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  const handleRebuild = async (id: string) => {
    setBusy(true);
    setError('');
    try {
      const snap = await api.rebuild(id);
      if (!mounted.current) return;
      applySnapshot(snap);
    } catch (e) {
      if (mounted.current) setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  return (
    <SettingsSection
      title="Linked plugin sources"
      description="Watch local plugin source folders in the background harness service. Edits rebuild automatically into the plugins folder and survive window and runner restarts."
    >
      <div className="settings-card">
        <SettingRow
          label="Link a plugin source folder"
          description="Pick a folder containing manifest.json. The default command uses the nearest package.json plugin:build script."
          control={
            <Button size="sm" disabled={busy || unread} onClick={() => void handlePick()}>
              Link plugin source…
            </Button>
          }
        />
      </div>

      {error && (
        <div role="alert" className="settings-plugin-errors">
          {unread
            ? `The saved plugin links could not be read, so nothing can be saved over them: ${error}`
            : error}
        </div>
      )}

      {broken && (
        <div role="alert" className="settings-plugin-errors">
          {broken}
        </div>
      )}

      {draft && (
        <div className="settings-card settings-plugin-link-card" aria-label="New plugin source link">
          <SettingRow
            label="Plugin ID"
            description="Must match manifest.json id."
            control={
              <input
                type="text"
                aria-label="New plugin ID"
                className="hs-local-field hs-local-url"
                value={draft.id}
                disabled={busy}
                onChange={(e) => {
                  const nextId = e.target.value;
                  setDraft((prev) => {
                    if (!prev) return null;
                    const updateCmd =
                      prev.autoCommandPrefix &&
                      prev.buildCommand === `${prev.autoCommandPrefix}${prev.id}`;
                    return {
                      ...prev,
                      id: nextId,
                      buildCommand: updateCmd
                        ? `${prev.autoCommandPrefix}${nextId.trim()}`
                        : prev.buildCommand,
                    };
                  });
                }}
              />
            }
          />
          <SettingRow
            label="Source folder"
            description={<code>{draft.sourceDir}</code>}
            control={null}
          />
          <SettingRow
            label="Build command"
            description="Runs in your login shell environment."
            control={
              <input
                type="text"
                aria-label="New build command"
                className="hs-local-field hs-local-url"
                value={draft.buildCommand}
                placeholder="npm run plugin:build my-plugin"
                disabled={busy}
                onChange={(e) =>
                  setDraft((prev) => (prev ? { ...prev, buildCommand: e.target.value } : null))
                }
              />
            }
          />
          <SettingRow
            label="Working folder"
            control={
              <input
                type="text"
                aria-label="New working folder"
                className="hs-local-field hs-local-url"
                value={draft.buildCwd}
                disabled={busy}
                onChange={(e) =>
                  setDraft((prev) => (prev ? { ...prev, buildCwd: e.target.value } : null))
                }
              />
            }
          />
          <div className="settings-plugin-link-actions">
            <Button variant="primary" size="sm" disabled={busy} onClick={() => void handleDraftSave()}>
              Link &amp; build
            </Button>
            <Button size="sm" disabled={busy} onClick={() => setDraft(null)}>
              Cancel
            </Button>
          </div>
        </div>
      )}

      {loaded && links.length === 0 && !draft && (
        <div className="settings-card settings-card--padded">
          <p className="settings-section-description">No linked plugin sources.</p>
        </div>
      )}

      {links.map((item) => {
        const badge = statusBadge(item.status.state);
        const isEditing = editing?.id === item.id;
        const showOkLog = !!openLogs[item.id] && item.status.state !== 'error' && !!item.status.output;
        return (
          <div key={item.id} className="settings-card settings-plugin-link-card" data-plugin-link={item.id}>
            <div className="settings-plugin-link-head">
              <div className="settings-plugin-link-title">
                <strong className="settings-plugin-name">{item.id}</strong>
                <Badge tone={badge.tone} dot>
                  {badge.label}
                </Badge>
                <span className="settings-plugin-link-time">
                  {formatBuildTime(item.status.lastBuildAt, item.status.durationMs)}
                </span>
              </div>
              <div className="hs-local-actions">
                <Button
                  size="sm"
                  disabled={busy || unread || item.status.state === 'building'}
                  onClick={() => void handleRebuild(item.id)}
                >
                  Rebuild now
                </Button>
                {!isEditing && (
                  <Button
                    size="sm"
                    disabled={busy || unread}
                    onClick={() =>
                      setEditing({
                        id: item.id,
                        buildCommand: item.buildCommand,
                        buildCwd: item.buildCwd,
                      })
                    }
                  >
                    Edit
                  </Button>
                )}
                <Button
                  size="sm"
                  disabled={busy || unread}
                  onClick={() => void handleUnlink(item.id)}
                >
                  Unlink
                </Button>
              </div>
            </div>

            <div className="settings-plugin-link-meta">
              <div>
                <span className="settings-plugin-link-label">Source:</span>{' '}
                <code>{item.sourceDir}</code>
              </div>
              {!isEditing && (
                <div>
                  <span className="settings-plugin-link-label">Command:</span>{' '}
                  <code>{item.buildCommand}</code>
                  {item.buildCwd !== item.sourceDir && (
                    <>
                      {' '}
                      <span className="settings-plugin-link-label">in</span>{' '}
                      <code>{item.buildCwd}</code>
                    </>
                  )}
                </div>
              )}
            </div>

            {isEditing && editing && (
              <div className="settings-plugin-link-edit">
                <SettingRow
                  label="Build command"
                  control={
                    <input
                      type="text"
                      aria-label={`Build command for ${item.id}`}
                      className="hs-local-field hs-local-url"
                      value={editing.buildCommand}
                      disabled={busy}
                      onChange={(e) =>
                        setEditing((prev) =>
                          prev ? { ...prev, buildCommand: e.target.value } : null,
                        )
                      }
                    />
                  }
                />
                <SettingRow
                  label="Working folder"
                  control={
                    <input
                      type="text"
                      aria-label={`Working folder for ${item.id}`}
                      className="hs-local-field hs-local-url"
                      value={editing.buildCwd}
                      disabled={busy}
                      onChange={(e) =>
                        setEditing((prev) =>
                          prev ? { ...prev, buildCwd: e.target.value } : null,
                        )
                      }
                    />
                  }
                />
                <div className="settings-plugin-link-actions">
                  <Button variant="primary" size="sm" disabled={busy} onClick={() => void handleEditSave()}>
                    Save
                  </Button>
                  <Button size="sm" disabled={busy} onClick={() => setEditing(null)}>
                    Cancel
                  </Button>
                </div>
              </div>
            )}

            {item.status.state === 'error' && (
              <div className="settings-plugin-errors" role="alert">
                <div>{item.status.error || 'Build failed'}</div>
                {item.status.output && (
                  <pre className="settings-plugin-link-output">{item.status.output}</pre>
                )}
              </div>
            )}

            {item.status.state !== 'error' && item.status.output && (
              <div className="settings-plugin-link-log-toggle">
                <Button
                  size="sm"
                  onClick={() =>
                    setOpenLogs((prev) => ({ ...prev, [item.id]: !prev[item.id] }))
                  }
                >
                  {showOkLog ? 'Hide output' : 'Show output'}
                </Button>
                {showOkLog && <pre className="settings-plugin-link-output">{item.status.output}</pre>}
              </div>
            )}
          </div>
        );
      })}
    </SettingsSection>
  );
};
