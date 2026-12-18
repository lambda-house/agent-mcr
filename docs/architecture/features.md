# Features and updates

## Feature channels

### What it does

- `features.rs` lists every feature that is not stable (`FEATURES`), each on the Beta or the Alpha channel. The person picks a preset, and may switch a feature by itself (owner, 10 Dec 2026). A stable feature has no entry and is always on.
- `docs/FEATURES.md` gives each feature's stage, channel and gate points: keep it in step.
- The choice is in `features.json` in the config dir. `features_status` and `features_set` run in the app process; the service never reads the file.

### Offers, not allows

- A flag decides what the app offers, never what the service allows. The service still checks every profile id it gets.
- A feature that changes the service keeps its native confirmation: memory, Slack, Codex hooks, program status and outside agents.
- Any program of the person can write `features.json`. That is acceptable only because the file shapes nothing but what is shown.
- Agents are not flags: every installed agent is offered (owner, 10 Dec 2026). An agent's channel is for its badge only (`agent_channel`, from its envelope).

### How a feature resolves

In this order (`on`, `resolve`):

1. A readable `{"supervision": false}` in `previews.json` (MCR-251) turns supervision off. Nothing writes that file; the gate then names it and offers no switch.
2. A feature in use is on, so that nothing the person uses disappears. `set` refuses to switch it off: that is done in its own settings.
3. The person's own switch wins.
4. The preset decides. An install that never chose counts as Beta with delivering leads on, which is what every install had before channels.

"In use" (`used`) comes from each feature's own state or the service's settings. `on` reads only the asked feature's state, so that supervision never parses Slack's history. Asking never starts the service (`settings_if_running`).

### The file

- The reader is lenient: what it can't read, and an unknown id, count as no choice. `set` is strict: it never writes over a file that can't be read, nor writes more than the reader's cap.
- `set` merges into what is there, so a later build's keys stay. One `set` runs at a time and answers the status before it lets the lock go; the page sends its writes one after another. So answers come in the order of the writes.
- Every read goes through `read_capped`: never through a link, the opened handle checked again, a bounded size. The cap for a feature's own state file is large because Slack keeps its history there.

### The first choice

- `onlyIfUnset` applies a change only while the kept file has no preset, checked under the lock, and never over a switch the person set. The welcome card's writes use it, so a page that read an older status can't undo a newer choice.
- A new install's Allow writes Stable as `pending` before the card moves on (`holdStableUntilAsked`), and the write is tried again if it failed. So a card left without an answer keeps Stable and isn't taken for an earlier install. `chosen` stays false while it is pending.
- `keepEarlierInstall` writes down once, in one write, what an install from before channels had: Beta with `delivering-lead` on. An install counts as earlier only when its welcome progress was already `done` as the window opened, the file had no preset, and the window never marked it `newInstall`.

### The page

- Before the first answer, `featureOn` counts supervision and plan-first as on, so that nothing flickers away, and the other features as off.
- The store drops a status read that started before a newer write answered, and reads again when its window is focused. Each reader of the status calls `watchFeatures` for that, or a reader window would go stale.
- Running sessions keep their surfaces when a feature is off: a Supervisor that runs keeps its tile and Cockpit, and **Detach from supervisor** stays. Settings → Harnesses keeps an experimental row while its setting is on.
- `FeatureGate` stands in place of a surface that is off. Slack's panes are gated wherever they are mounted (`SlackPane`). A pane that shows the note doesn't poll Slack, nor does the count of waiting posts.

### Agent Units

The Experimental switch offers one Claude Feature Delivery preset. The page requires an explicit on state even from an older backend. Rust checks the switch on every preset command and again after a file dialog. The switch grants no rights.

Only Rust reads and writes the portable YAML. Import and export use native pickers without adding a file grant. Import opens a draft, even for an identical file. Save replaces `feature-delivery.json` in the config directory atomically, pairing the checked YAML with a new revision. Only a missing file selects the shipped preset. The revision prevents an ordinary save from reusing a previous approval. It cannot authenticate a file against other programs running as the same user.

The draft charter uses expanded local roles, resolved inference routes, no project and no approval. Its digest cannot authorize a launch. Project controls require the runtime adapter and a saved revision. A project must opt in and the operator must approve its charter explicitly. No delivery rights follow from starting a session.

## Update history

`CHANGELOG.md` is bundled into the app (`utils/changelog.ts`). Settings → About shows it, and `UpdateBar` shows what changed after an update and what a newer version brings (owner, 10 Dec 2026).

- Only `## Agent MCR x.y.z (date)` headings make a release. A change waits under `## Unreleased`, which isn't shown, until the release renames it. `changelog.test.ts` fails when the newest section isn't the version in `VERSION`, and the release fails when the tag has no section (`changelog-section.sh`).
- The app makes no request of its own for a newer version's notes (MCR-401). The release copies the changelog into the Homebrew tap, `brew update` fetches it, and `update::read_notes` reads that copy; without one the page links to the GitHub release.
- The tap's copy is text that another may have written. `read_notes` opens `Notes` as a folder and the file inside that open folder, never through a link and with a size limit. `UpdateHistory.tsx` renders it through `renderMarkdown` and then removes everything that loads by itself (`withoutMedia`): the renderer holds back http(s) images only, and a scheme-relative one would load on Windows' http(s) app origin. A link opens the browser, never this window.
- `whatsNewSince` keeps the last version in localStorage. No stored version on an install whose welcome card is done means an update from 0.3.2 or earlier, so that version's own section is shown once. A new install shows nothing.
