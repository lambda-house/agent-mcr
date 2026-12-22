// The entry of a build of its own (`npm run plugin:build`), whose styles go to
// style.css. The copy that comes with Agent MCR is imported by
// src/plugins/shipped.ts, which takes the styles away with the plugin.
import './spatial-grid.css';
import '@ui-sdk/core/web.css';

export { plugin, plugin as default } from './plugin';
