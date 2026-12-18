# Local incident log

The app writes `incidents-v1.json` in its configuration directory. The background service can be unavailable. The log stays on this device. It is separate from transcripts and does not capture errors seen only by the runner or service.

Record a failure at one boundary. Use `useIncidentState` for component errors, `incident` for a store or host operation, and `useVisibleIncident` for a transition in a displayed status. History records at the MCR host boundary, so its callers only display the original error. Page errors and unhandled rejections have separate categories.

Both sides check `src/utils/incidentSites.json`. A group contains the reviewed area, operation and kind in `site`, an optional 12-character lowercase hexadecimal session ID, app version, first and last Unix timestamps in seconds, and a repeat count. Never add error text, commands, paths, drafts, credentials or message contents. Session IDs can link to local activity. Keep the file private.

The writer keeps up to 256 groups with a 96 KiB file limit. Groups expire after seven days without a repeat. Active groups retain their cumulative counts. Maintenance runs at startup and after an hour of inactivity. A full queue can drop events. Failed writes leave the previous snapshot in place, so the file may be stale. Logging never waits for disk on the input path.

Run `npm test -- src/utils/incident` and `cargo test --manifest-path src-tauri/Cargo.toml incidents::` when changing the log. Add a failure test for each new boundary. The source scan catches common UI patterns and cannot prove coverage of every message.
