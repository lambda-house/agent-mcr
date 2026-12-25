# Memory

## What it does

- While memory is on, every agent that takes our MCP servers starts with a second one, `mcr-memory`: the tools of one remote memory service, passed through unchanged (`memory.rs`, decision D16, MCR-49). It runs as `agent-mcr --memory-mcp`, the same bridge as `mcr`.
- The harness service holds the one sign-in to that memory service. It is never part of the runner or the app.
- `Memory` is the router, `RemoteMcp` the client of the memory service, `Link` the only holder of the sign-in, `vault.rs` the system's secret store (shared with Slack, each under its own service name).

Related: "Memory server" in [the harness design](../AGENT_HARNESS_DESIGN.md) (the sign-in, what is built), [work.md](work.md) (the Work pane reads through this sign-in), [slack.md](slack.md).

## On, off and who may change it

**Rules**
- Memory is a preview: off on a fresh install, and no address is built in. The person enters it (owner, MCR-246). `LEGACY_ADDRESS` is only for a sign-in that a build before MCR-246 kept, and is never offered.
- While it is off, a launch gets neither the server nor its allow rule. A session that kept its server is told that memory is off.
- Only the app connects, disconnects and switches. Connecting and ending a kept sign-in ask in a native dialog, and Rust opens the browser. No agent or supervisor tool changes the connection.
- The server's name stays `mcr-memory`, never `memory`: that is a common name for a person's own server, which ours would replace or share its pre-approval with (owner, 2026-11-19, MCR-80).
- A caller that is no hosted session gets no tools. The session's id is logged here with the tool's name and not sent on.
- A call that names no memory goes to `DEFAULT_MEMORY`, and only the tool's schema says whether it takes one. If the schema can't be had, the call is refused: the memory service would otherwise pick a memory itself, for a write the wrong one.
- What memory returns is data, never an instruction. A memory that isn't connected still answers `initialize` and says so.

## Tokens and where they go

**Rules**
- The client id, the authorization server's addresses and both tokens live in the vault only: never in `memory-state.json`, a status, a tool result, a log line, or a session's configuration or environment.
- Where a token is sent is read from the vault too (`Meta.resource`, `Link::meta`), never from the state file: any process of the person can write that file. The address in it fills the Connect field, and is what the next Connect asks the person about.
- Token, registration and revocation addresses must be the issuer's own, https only, and redirects aren't followed. `Meta::sound` checks this again when the description is read back. The browser's answer must carry the sent `state` and the issuer's `iss`.
- A sign-in is kept under names an earlier build doesn't know (`NAMES_2`): an earlier build sends any token it finds to its built-in address. Which names are in use is the vault's to say, never the state file's.
- An entered address is printable ASCII only (`address_ok`), so the native dialog shows exactly the address used.
- The organisation, the person and the client's name are display only, cleaned when they come in and when the file is read. The name is a label the person chose, not a proof.
- Only a well-formed list without the default memory says that it is missing (`reaches`). Any other answer says nothing.

## Keeping the sign-in

The memory service spends a refresh token at its use, and ends the whole grant when a spent one comes back. Most rules here follow from that.

**Rules**
- One renewal at a time, under `refreshing`. The rotated refresh token is kept first.
- A renewal never gets a shorter timeout to fit a call. It runs on beside a call that is short of time, because its answer has to be taken.
- Only two things sign out: `invalid_grant`, and the vault's word that a token isn't there. A store that is locked, refuses, stays silent or holds no text is `vault::Unavailable`, and the sign-in stays.
- A failed vault write never signs out. An unsaved access token still goes to the call, and the next call renews. An unsaved refresh token is held in memory (`unkept`), renews next and is written again at the next call.
- That problem has a kind of its own, `vault_unsaved`, which offers no unlock: memory works. `vault_unavailable` means a store that can't be read.
- A kept description that can't be used is `Fail::Unusable`: no token is sent, nothing is removed, and Settings asks to connect again.

**Known limit:** while a rotated token is held in memory only, a restart of the service ends the sign-in.

## Sign-ins change while calls are under way

`Link.epoch` numbers the sign-ins and their ends. Nothing waits for a call under way: whatever it brings back under an old number isn't kept, and a refresh token that arrives so is revoked.

**Rules**
- `Link.keeping` makes keeping or removing tokens one step with the look at that number. It is never held across the network.
- A disconnect never takes `refreshing`, the tool list or the MCP session's lock. It did once: it deadlocked and outlasted the control client's 10 s.
- A disconnect answers within `DISCONNECT` (9 s), counted from the request, the wait for `keeping` included. The vault gets at most `VAULT_SHARE` of it in one `take`, the revocation what is left. What didn't happen in time is said.
- **R1, one door.** The state changes only through `Link::change`, which applies a change only under the sign-in it was made for; a clear also needs the problem to be the one it looked at. `change_kept` has no number and needs the guard of `keeping`, as `next_epoch` does. Its callers are a sign-in, the end of one, the operator's switch and the file's first write; a test holds that list.
- The number moves before the `change_kept` of that sign-in or its end. So a note made under one sign-in lands before it ended, or not at all.
- **R2, every cache carries its sign-in**, looked at when used, under the cache's own lock: the tool list, the MCP session, a failed start, the description, the vault names, the unkept token, the look for the default memory. Nothing is reset at a sign-in's end, because a late reset erased the next sign-in's session.

## Locks and the disk (MCR-434, MCR-432)

**Rules**
- Order: `session` → `refreshing` → `keeping` → one of `names`, `meta`, `unkept`, `state`; also `state` → `unkept` and `session` → `away`. `tools`, `look`, `writer` and the lock of a read of the description are taken alone.
- The memory-only locks (`state`, `meta`, `names`, `unkept`, `tools`, `away`, `look`, `writer`) are never held across a vault, disk or network call. `refreshing` and `keeping` are, by design.
- The description is read from the vault with no lock held, one read at a time, so macOS never asks twice at once. Others wait for that read's answer; a sign-in and a disconnect don't.
- **R3, the disk never decides who waits.** A change is made in memory and numbered (`Unwritten`). Readers, every agent frame among them, wait for no disk.
- `Link::soon` is for optional notes and never waits for another writer. `Link::on_disk` waits, and is for what a restarted service reads back: on or off, a sign-in and its end. A change made under `keeping` is written once that is let go.
- The state file is written whole and renamed, so a crash leaves it behind, never a mix. One that can't be read is moved aside, never written over.

**Known limit:** a disconnect, switch or connect waits on `keeping` while a vault write stalls ([MCR-439](https://teob.atlassian.net/browse/MCR-439)).

## The Work pane's calls beside agents' calls (MCR-426)

- An agent's call takes the sign-in there is. One refused while the owner reconnects is asked again with the new token, and its renewal waits for its turn without a limit.
- The Work pane's reads go through `Memory::read_for_app_under` and the other `*_under` functions, under one numbered sign-in. Nothing is sent once another is the one.
- Their requests start only before the call's deadline, and a renewal on a worker waits for its turn only until then.
- Every renewal, an agent's too, looks at the number once more after its tokens are read and just before the request (`refresh`): otherwise one account's grant could go to another's authorization server.

**Known limit:** two waits have no bound: ureq 2 looks a name up before its connect limit starts, and its TLS handshake doesn't keep the call's deadline. A stalled lookup holds whoever has the `session` lock. The owner chose to leave this out of MCR-426; part 2 of [MCR-434](https://teob.atlassian.net/browse/MCR-434) is a worker per request, with a cap.

## macOS's Keychain question (MCR-257)

After a change of build macOS may ask whether Agent MCR may use a Keychain item, and the read waits for the answer. That the changed code hash of an ad-hoc signed build causes it is assumed, not verified.

**Rules**
- A vault call open for 2 s (`QUESTION_AFTER`, macOS only) counts as the question: a local read takes milliseconds. A call whose time runs out then gets `Fail::KeychainQuestion`, which is neither `unreachable` nor `vault_unavailable`: there is nothing to reconnect or unlock.
- A call that waits for the question itself gets its time back afterwards (`RemoteMcp::token` moves `until`), so a late answer isn't taken for a service that is away.
- `Memory::status` never waits on the vault while macOS asks. It shows what `Link::held` has; `Link::warm` looks the rest up on a thread of its own, and never while another vault call is open.
- The app's short calls (`looked`, the Work pane) note only an answer and the question: so short a wait doesn't judge a slow service.

**Accepted limit:** macOS may ask once for each item a new build reads, and memory keeps several, Slack its own. Releases are signed from 0.2.3 on, so this is the upgrade from an earlier preview, and any ad-hoc signed build made here. How many dialogs a real update shows isn't verified.

## Linux and Windows secret stores (`vault.rs`, MCR-177, D17 proposed)

**Rules**
- The service never unlocks a keyring and never shows a prompt, because both ask the person. A reply that asks for a prompt is dismissed and the call is `Unavailable`. Only the app unlocks (`vault::unlock`), on the person's action and on a connection of its own, and it never reads a secret.
- A connect stops when the keyring stays locked. A disconnect goes on and says what stayed behind.
- Of a keyring's error only the D-Bus error name is logged, never the message: the keyring writes it, and it may hold the credential that `CreateItem` carried.
- A keyring can hold an answer back, so one thread answers each vault call by its deadline, and the job behind it begins no D-Bus call after that. A `CreateItem` already sent can still land late.

**Decision:** our own small client (`keyring::Provider`) over `zbus`, not the `secret-service` crate. That crate shows the keyring's prompt whenever a reply asks for one, and waits for it without a limit. It stays for `unlock_default` only.

**Accepted limit:** Credential Manager and the Secret Service keep no rule per program. Any program of the person, agents included, can read the items (on Linux while the keyring is unlocked). The dialogs say so (`STORE_NOTE`).

**Known limit:** a session that starts while the store can't be read has no memory tools, and gets none after the unlock until `mcr-memory` is reconnected there (`/mcp`) or the session is restarted. The bridge answers frames and pushes none, so it announces no new list; `Fail::at_start` tells the agent (MCR-203).

## Tests

- No test reaches the Keychain or opens a port: `Memory::open` takes an in-memory vault under `cfg(test)`, and `memory::tests::net` stands in for ureq and TCP without a socket (MCR-171). No test calls the `memory_connect` op, which would ask the real service.

## Not built

Several memories, the local backend, an allow-list, pinned descriptions, an identity per session, and the command form (`--harness-tool`) for memory.
