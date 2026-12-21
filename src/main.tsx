import { startIncidentLog } from './utils/incidents';
import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import { convertFileSrc } from '@tauri-apps/api/core';
import { setImageUrl } from '@lambda-house/reader';
import { useStore } from './store';
// Fonts are bundled, not fetched: the app must work offline
import '@fontsource/inter/400.css';
import '@fontsource/inter/500.css';
import '@fontsource/inter/600.css';
import '@fontsource/inter/700.css';
import '@fontsource/jetbrains-mono/400.css';
import '@fontsource/jetbrains-mono/500.css';
import '@fontsource/jetbrains-mono/600.css';
import '@lambda-house/tokens/tokens.css';
import '@lambda-house/ui/ui.css';
import '@lambda-house/workbench/workbench.css';
import '@lambda-house/reader/reader.css';
import '@lambda-house/agents/agents.css';
import './styles/index.css';
import { watchWindowActivity } from './utils/motion';
import { loadAgents } from './utils/agents';
import { initPluginHost } from './plugins/host';
import { startRuntimePlugins } from './plugins/runtime';
import { reportPluginStatus } from './plugins/report';
import { documentWindowPath } from './utils/documentWindow';

initPluginHost();
if ('__TAURI_INTERNALS__' in window) {
  void startRuntimePlugins();
  // Document windows run their own loader; the main window speaks for the app
  if (!documentWindowPath) reportPluginStatus();
}

if ('__TAURI_INTERNALS__' in window) startIncidentLog();

// Apply the persisted theme before the first paint (no dark flash in light
// mode), and follow later changes
const applyTheme = (theme: string) => {
  const root = document.documentElement;
  root.dataset.theme = theme;
  root.classList.toggle('dark', theme === 'dark');
};
applyTheme(useStore.getState().theme);
useStore.subscribe((state, prev) => {
  if (state.theme !== prev.theme) applyTheme(state.theme);
});
// Animations pause while the window is in the background (MCR-139)
watchWindowActivity();

// Every agent and terminal program, from the backend (MCR-406): the start
// menus, History and the install panel read this list, not names of their own
if ('__TAURI_INTERNALS__' in window) void loadAgents().catch(() => {});

// Local images in documents are served by the backend's localfile protocol
if ('__TAURI_INTERNALS__' in window) setImageUrl((path) => convertFileSrc(path, 'localfile'));

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);
