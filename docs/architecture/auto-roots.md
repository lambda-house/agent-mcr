# Settings → Auto mode

`auto_roots.rs` lists the roots of `auto-mode.json` and is the only code that writes the file (MCR-703). What a root does: [auto-mode.md](auto-mode.md).

**Why it is guarded so:** a program of the same user can write the file already, so the app's write gives none new power. But a page script or a plugin could raise a real, trusted-looking question, and an agent could lead the operator to it.

**Rules**
- The write lives in the app. No service op, MCP tool or CLI flag reaches it. The commands answer the `main` window only (a memory window can call app commands too), and the one that adds takes no folder, no text and no "confirmed".
- One picker or question at a time, held in Rust; a second is refused, not queued. The pause after a cancel doubles, up to 10 minutes.
- The question has three buttons, **Don't Add**, **Add folder** and **Cancel**: on macOS Return then presses the first and Escape the last. With two buttons either Return adds, or Escape does nothing or the safe button isn't the default.
- The folder comes from the native picker, opened at the home folder. It grants no document access. A path is refused, never cleaned; after the click it is resolved again, and the path, device and inode must be the same.
- Which folders are refused is in `add::judge`. A folder others can write counts by its mode, its owner and any ACL entry that allows.
- A file that a launch refuses is refused here too, never mended.
- The write follows `auto_mode::update_trust`, under a lock of its own (`auto-mode.lock`).
- The offer in "N need you" is in the harness's words, has a session's id and no path, and comes once per installation (`Store.root_offer`), for the first session the Supervisor starts without a root. Only the app's own read has it.
- A change made outside the app is told (`auto_mode::changed`), as for roles.yaml. A notice, not a gate: the file counts as it is.

**The add button is on macOS only** (`CAN_ADD`). Not shown to hold elsewhere: on Windows, who owns and can write a folder, what volume it is on, and its identity; on Linux, that Enter cancels, because GTK sets no default there. Both have the list and the removal.

**Known limits**
- Names with combining marks, right-to-left letters or two spaces in a row are refused: they can't be shown safely. Such a root is added by hand.
- An outside supervisor's start counts as the Supervisor's: the harness can't tell them apart there.
