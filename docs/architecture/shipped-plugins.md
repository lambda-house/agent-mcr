# Plugins Shipped with the App (`MCR-686`)

Spatial Grid Mode (`plugins/spatial-grid/`) is part of the app, off by default, and changes only with a release (`src/plugins/shipped.ts`).

- **A dynamic import, no second loader**: Vite puts it in chunks of its own, which the window reads when the person switches it on. Its styles come as text and go when it is off.
- **No approval, because of where it comes from, never because of its id.** It needs no feature either. A copy in the plugins folder passes every check of [runtime-plugins.md](runtime-plugins.md), whatever its id.
- **An approved copy replaces it**, under the one switch. However that copy goes (revoked, unlinked, feature off, failed, crashed), `RuntimePluginManager` puts the shipped one back. Unlinking a shipped id in Settings also revokes its approval, or the last build would run on. At start the shipped one waits until it is known whether a copy replaces it: the two never write the kept layout in turns.
- **Its styles are imported only by `index.tsx`**, the entry of a build of its own; the app imports `plugin.tsx`. A style import below that would stay in the window when it is off.
- **The former id `rex-mode`** (`FORMER_IDS`): a copy under it never runs. What the window kept under it moves once, before the registry reads what is on (`carryOver.ts`). A linked source moves only as the person confirms the new folder and command, for a link lets the service run them; trust is asked again.
- **A crash** leaves the full UI and is said at its switch; it runs again when switched off and on, or in a new window. A kept layout is checked as it is read, for a place far out would make a search without end, which nothing contains.
