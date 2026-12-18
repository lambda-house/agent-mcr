# Session analysis

## Session analysis MCP

### What it does

- Local MCP clients can query the app's index of conversations, read only. `session_analysis.rs` is the bounded query layer, `session_mcp.rs` the MCP server, its Unix socket (also on Windows) and the `--mcp` stdio bridge, and `session_analysis_commands.rs` the grant and the scanner.
- It works on the same index as the page (`SessionState.index`). Queries read what the index holds and never walk the folders.
- `docs/SESSION_ANALYSIS_MCP.md` has the semantics and the remaining limits. `examples/analysis_host.rs` and `scripts/validate-session-mcp.mjs` try it with the official MCP client and given fixture paths.

### The grant

- The person gives it in a native dialog, for this run of the app only. Revoking it closes connected sockets. Keep the lock order: grant, then index.
- Never infer from a reference in a transcript: whether an inner command ran, whether a skill worked, which version of a definition held then, or the tokens of one tool.

### The bridge

- Its branch in `main` runs before AppKit and Tauri start, and it never opens SQLite.
- Its socket can be given (`--mcp <path>`), so it may reach another server. `analysis_handshake` asks for the server's name before any line of the client's goes out, under one deadline. Otherwise a harness service could take a relayed line as a launch, and another MCP server would get the client's tool arguments. `ping` was rejected: it proves only MCP.
- It relays only a JSON-RPC 2.0 object without `op`, and answers any other line itself as the service would (`not_sent`, shared with the harness's bridges).
- An answer that can't be written ends the bridge, so that a client that stopped reading holds none of the service's 16 places.

### Index scans (MCR-332)

The Journal, the Live list, the stats pane and the analysis scanner each ask for scans on their own timers, all through `Index::scan` on the one index.

- A scan within `SCAN_REUSE` of a complete walk answers from that walk: it opens no transcript and never prunes or saves. Both the monotonic and the wall clock must say that the walk is recent, because a Mac that slept stops the first.
- A walk is complete only with no error, nothing pending, every listed transcript read in its turn and no row left to save. The pending count alone isn't enough: it misses a transcript replaced by one of the same length and time that the read budget skipped.
- A walk with an error prunes no transcript, a failed listing included (MCR-370): otherwise an unreadable folder would delete its history. OpenCode's sessions, read from its database, are kept or pruned by that store's errors alone.
- `Index::default()` has no reuse, so tests walk at every scan; the app's index is `Index::shared`.
- The counters for `app_counters` are published after each scan and read without the index lock.

### Transcript identity (MCR-392)

A transcript of the same length and time counts as unchanged only while its identity is the same (`transcript_identity`): device and inode on Unix, volume serial and file index on Windows. The Windows creation time was rejected: NTFS gives a file renamed over a recently replaced name the old creation time. It is only the fallback when the file index can't be read.

### Known limits

- Live can miss in-place edits outside the first 4,096 and last 256 indexed bytes when file size and modification time stay unchanged (MCR-500).
- An analysis cursor stays valid in three cases where it shouldn't: a transcript listed before it is read, a changed summary whose save failed, and a saved generation behind the one in memory after a reopen (MCR-373).
- ReFS has 128-bit file ids, so the 64-bit index isn't guaranteed to be unique there.
- `sessions_snapshot_since` has no caller in the page.
