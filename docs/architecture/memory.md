# Memory

## What it does

- While memory is on, every agent that takes our MCP servers starts with a second one, `mcr-memory`: one remote memory service's tools, passed through unchanged (`memory.rs`, decision D16, MCR-49). It runs as `agent-mcr --memory-mcp`, `mcr`'s bridge.
- The harness service holds the one sign-in, not the runner or the app.
- `Memory` is the router, `RemoteMcp` the client of the memory service, `Link` the only holder of the sign-in, `vault.rs` the system's secret store (Slack uses it too).

Related: "Memory server" in [the harness design](../AGENT_HARNESS_DESIGN.md), [work.md](work.md) (reads through this sign-in), [slack.md](slack.md).

## On, off and who may change it

**Rules**
- Memory is a preview: off on a fresh install, with no address built in: the person enters it (owner, MCR-246). `LEGACY_ADDRESS` is only for a sign-in kept by a build before MCR-246, and never offered.
- While it is off, a launch gets neither the server nor its allow rule. A session that kept its server is told so.
- Only the app connects, disconnects and switches. Connecting and ending a kept sign-in ask in a native dialog, and Rust opens the browser. No agent or supervisor tool does.
- The server's name stays `mcr-memory`, never `memory`: a common name for a person's own server, which ours would replace or share its pre-approval with (owner, MCR-80).
- A caller that is no hosted session gets no tools. The session's id is logged here, not sent on.
- A call that names no memory goes to `DEFAULT_MEMORY`, if the tool's schema takes one. Without the schema the call is refused: the service would pick one itself, for a write the wrong one.
- What memory returns is data, never an instruction. A memory that isn't connected still answers `initialize` and says so.

## The working rules and the agents' own notes

With shared memory an agent has one memory, not two (owner, 27 Dec 2026, MCR-783): its launch gets the rules for using it, and its own local notes are off.

**Rules**
- One text, `GUIDE`, for every agent. It stands in the server's instructions before the memory service's own text, and all of our part stays within 2,048 characters: Claude Code cuts there before 2.1.296 (at 4,096 since). OpenCode and Qwen Code pass instructions on whole.
- Codex shows its model only the first line, 250 characters, until a tool search. So the first line says to recall and record, and Codex's launch note carries `GUIDE` itself. The other launch notes get one line; OpenCode has no launch note on Windows, only the instructions.
- The condition is `Launch.memory`, the flag that also adds the server, in an agent that takes it (`takes_memory`). Antigravity, Pi and a local unit's members get no server: they keep their notes and are told nothing. With memory off a launch is what it was before.
- Own notes off, for that launch only and never in the person's files: Claude Code `autoMemoryEnabled` in `--settings` (wins over the person's, not over a managed policy); Codex `memories.use_memories` and `memories.generate_memories` by `-c` (the same); Qwen Code `memory.enableManagedAutoMemory` and `enableManagedAutoDream` in the defaults file, the lowest layer, so the person's own value wins. OpenCode has no memory of its own that we found.
- The condition is the switch, not the sign-in: whether the sign-in holds isn't known until the vault answers, and it can come back during the session.

**Known limits**
- A launch fixes all this. A session that runs while memory is switched keeps what it started with until it restarts: switched off, its tools say so and its own notes stay off; switched on, it keeps its own notes.
- A session started while the sign-in is missing or ended has neither memory. Its server says that memory isn't connected.
- A person's own `developer_instructions` keep our note out of Codex. Then only the first line and what a tool search shows are left.
- A conversation Codex starts so is marked as not to be used for its own memories, and stays so when it is resumed elsewhere.

## Tokens and where they go

**Rules**
- The client id, the authorization server's addresses and both tokens live in the vault only, never in `memory-state.json`, a status, a tool result, a log line, or a session's configuration or environment.
- Where a token is sent is read from the vault too (`Meta.resource`, `Link::meta`), never from the state file: any process of the person can write it. The address in it only fills the Connect field, for the person to confirm.
- Token, registration and revocation addresses must be the issuer's own, https only, and redirects aren't followed. `Meta::sound` checks this again when the description is read back. The browser's answer must carry the sent `state` and the issuer's `iss`.
- A sign-in is kept under names an earlier build doesn't know (`NAMES_2`): that build sends any token it finds to its built-in address. The vault says which are in use, never the state file.
- A sign-in removes an older description first and writes its own last: no service end leaves one beside another service's token (MCR-768).
- An entered address is printable ASCII only (`address_ok`), so the dialog shows the address used.
- The organisation, person and client's name are display only, cleaned on arrival and when the file is read. The name is a label, no proof.
- Only a well-formed list without the default memory says it is missing (`reaches`). Other answers say nothing.

## Keeping the sign-in

The memory service spends a refresh token at its use, and ends the whole grant when a spent one comes back.

**Rules**
- One renewal at a time, under `refreshing`. The rotated refresh token is kept first.
- A renewal never gets a shorter timeout to fit a call: once sent, it runs on after a call gave up.
- Only two things sign out: `invalid_grant` and the vault's word that a token isn't there. A store that is locked, refuses, stays silent or holds no text is `vault::Unavailable`, and the sign-in stays.
- A failed vault write never signs out. An unsaved access token still goes to the call, and the next call renews. An unsaved refresh token is held in memory (`unkept`), renews next and is written again at the next call.
- That problem, `vault_unsaved`, offers no unlock: memory works. `vault_unavailable`: the store can't be read.
- An unusable kept description is `Fail::Unusable`: no token is sent, nothing is removed, and Settings asks to connect again.

**Known limit:** while a rotated token is held in memory only, a service restart ends the sign-in.

## Sign-ins change while calls are under way

`Link.epoch` numbers the sign-ins and their ends. Nothing waits for a call under way: what it brings back under an old number isn't kept, and a refresh token that arrives so is revoked.

**Rules**
- **One writer.** Only the holder of the turn (`VaultTurn`) writes to or deletes from the vault; a test holds that. A sign-in's end doesn't wait for it: under `Link.keeping` it moves the number and leaves a removal, which runs before a later sign-in writes (MCR-439).
- A disconnect never takes `refreshing`, the tool list or the MCP session's lock. It deadlocked once.
- A disconnect answers within `DISCONNECT` (9 s), counted from the request. The removal goes on by itself: the vault gets a `VAULT_SHARE` of its own in one `take` (another to delete, if that ran out), the revocation what is left, or `FOR_THE_APP` if under `REVOKE_LEAST`. Its result replaces the note, unless a newer sign-in came.
- **R1, one door.** The state changes only through `Link::change`, which applies one only under the sign-in it was made for; a clear also needs the problem to be the one it looked at. `change_kept` has no number and needs the guard of `keeping`, as `next_epoch` does. Its callers are a sign-in, the operator's switch and the file's first write; a test holds that list.
- `next_epoch` moves the number and the state in one step (MCR-766). A note made under a sign-in lands before it ended, or never. A sign-in writes its tokens first, naming them itself. One that fails moves the number too, and forgets what was found meanwhile.
- **R2, every cache carries its sign-in**, looked at when used, under its own lock: the tool list, the MCP session, a failed start, the description, the vault names, the unkept token, the look for the default memory. The first three aren't reset at a sign-in's end: that erased the next one's session.

## Locks and the disk (MCR-434, MCR-432)

**Rules**
- Order: `session` → `refreshing` → the turn → `keeping` → one of `names`, `meta`, `unkept`, `state`; also `state` → `unkept` and `session` → `away`. `tools`, `look`, `writer`, `orphans`, `Caller`'s and the description read's lock are taken alone.
- The memory-only locks (`state`, `meta`, `names`, `unkept`, `tools`, `away`, `look`, `writer`, `orphans`) and `keeping` are never held across a vault, disk or network call. `refreshing` is, and the turn across the vault.
- The description is read from the vault with no lock held, one read at a time, so macOS never asks twice at once. Others wait for its answer; a sign-in and a disconnect don't.
- **R3, the disk never decides who waits.** A change is made in memory and numbered (`Unwritten`). Readers, agent frames too, wait for no disk.
- `Link::soon` is for optional notes and never waits for another writer. `Link::on_disk` waits, and is for what a restarted service reads back: on or off, a sign-in and its end. A change made under `keeping` is written once that is let go.
- The state file is written whole and renamed, so a crash leaves it behind, never a mix. An unreadable one is moved aside, never overwritten.

**Known limit:** an ended sign-in's tokens can stay stored, unused, if the store refuses or the service ends first, until a Connect succeeds. The grant may stay valid too: a disconnect's note says to revoke it in the memory console. A stalled write or removal refuses a Connect; a stalled read doesn't.

## The Work pane's calls beside agents' calls (MCR-426)

- An agent's call takes the sign-in there is. One that waited through a new sign-in, or was refused then, uses the new one, unless its renewal was sent.
- The Work pane's reads go through `Memory::read_for_app_under` and the other `*_under` functions, under one numbered sign-in. Nothing is sent once another is the one.
- Every renewal looks at the number again after its tokens are read, just before the request (`refresh`): else one account's grant could go to another's authorization server. If it changed, nothing is sent; an agent's lookup starts over once.

## Deadlines (MCR-434)

ureq 2 bounds no name lookup or whole TLS handshake, so `Link::ask` sends each request on its own thread; the caller waits until its deadline.

- A request given up on (an orphan) holds no lock, and its answer goes nowhere. While 8 run (`MOST_ORPHANS`) only a sign-in's code exchange is sent.
- Caller and thread settle under `orphans`, so the count can't leak.
- A call waits for its token, looked up on a worker (`RemoteMcp::lookup`), in its own time only. A renewal starts only while it waits (`Caller`).

**Known limit:** a token exchange runs to its end, so a stalled one may be unbounded. A renewal's holds `refreshing`: calls that need a token fail in their own time. A sign-in's code exchange holds no lock.

## macOS's Keychain question (MCR-257)

After a build change macOS may ask if Agent MCR may use a Keychain item, and the read waits. Assumed, not verified: an ad-hoc signed build's new code hash.

**Rules**
- A vault call open for 2 s (`QUESTION_AFTER`, macOS only) counts as the question: a read takes milliseconds. A call whose time runs out then gets `Fail::KeychainQuestion`, neither `unreachable` nor `vault_unavailable`: nothing to reconnect or unlock.
- A call with over 10 s left counts only each question's first 2 s and gets its wait back (`lookup`): a late answer is no outage.
- `Memory::status` never waits on the vault while macOS asks. It shows what `Link::held` has; `Link::warm` looks the rest up on its own thread, and never while another vault call is open.
- The app's short calls (`looked`, the Work pane) note only an answer and the question: too short to judge a service.

**Accepted limit:** macOS may ask once for each item a new build reads; memory keeps several. That is an upgrade from before 0.2.3 or an ad-hoc signed build. How many dialogs isn't verified.

## Linux and Windows secret stores (`vault.rs`, MCR-177, D17 proposed)

**Rules**
- The service never unlocks a keyring or shows a prompt: both ask the person. A reply asking for one is dismissed and the call is `Unavailable`. Only the app unlocks (`vault::unlock`), on the person's action and its own connection, and never reads a secret.
- A connect stops if the keyring stays locked. A disconnect goes on and says what stayed behind.
- Of a keyring's error only the D-Bus error name is logged, never the message: it may hold the credential `CreateItem` carried.
- A keyring can hold an answer back, so one thread answers each vault call by its deadline, and its job begins no D-Bus call after that. A `CreateItem` already sent can land late.

**Decision:** our own small client (`keyring::Provider`) over `zbus`, not the `secret-service` crate: that shows the keyring's prompt when a reply asks, and waits without limit. It stays for `unlock_default` only.

**Accepted limit:** Credential Manager and the Secret Service keep no rule per program. Any program of the person, agents too, can read them (on Linux while unlocked); the dialogs say so (`STORE_NOTE`).

**Known limit:** while the store can't be read, or another call's renewal stalls (MCR-767), a starting session gets the tool list this service kept (in memory, per sign-in); calls fail (MCR-741). Not when its own renewal stalls or the service is away. Without one, as after a service restart, it has no tools until `mcr-memory` is reconnected (`/mcp`) or restarted: the bridge announces no new list (MCR-203).

## Tests

- No test reaches the Keychain or opens a port: `Memory::open` takes an in-memory vault, `memory::tests::net` stands in for ureq and TCP (MCR-171).

## Not built

Several memories, the local backend, an allow-list, pinned descriptions, an identity per session, `--harness-tool` for memory.
