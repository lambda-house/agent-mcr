# Typing holds

When the harness types nothing into a session, and which key answers a question. A mistake here types a task over a person's line (MCR-85) or into a dialog (D6). In doubt it holds.

Related: [harness-service.md](harness-service.md) (what sets and ends a mark), [cockpit.md](cockpit.md) (a click's text), [qwen.md](qwen.md).

## The operator's unsent line: `held` and drafts

**Rules**
- Nothing is typed into a session while the operator has an unsent line there (MCR-85). Anything new that types there goes through `pump` or asks `held`. `terminal_write` skips both, as the operator approves each call, and is refused while there is a draft (`write_refusal`) or a fresh key (next rule).
- The app's word trails the key, so a write also asks the runner (`keys_so_far`, MCR-170): none goes in within `DRAFT_QUIET_MS` of a key or after a new one (`ifViewInputs`), save `session_interrupt` and `answer_program_query`. A failed read refuses. With an older runner the word decides.
- A hold has no time limit, and none may be added. So it must never be silent: `held_info` in the tools, `heldNote` on the row, and a word to operator and supervisor after `HELD_TELL_MS` (`tell_held`).
- The harness's own text can stand unsent too (`Tracked.unsent`, MCR-339: what and when, never the text). It sets `draft`, so an earlier build holds too. No app owns that hold: no key count ends it, nor `answered`, nor an Enter told while a permission mark stands. `unsure`: it may have been sent ([delivery.md](delivery.md)).
- A hold ends on Enter, when the app counts back to zero, on proof of an empty box (`check_drafts`, or a cockpit click through `stale_hold`), on Clear hold and with the session. Clear hold writes no byte, and is refused for a hold newer than the one shown.

**Across app relaunches (MCR-148)**
- An app process is known by a generation from the host's monotonic clock, and the service rejects words of an older one. It stays in memory: the clock holds only within one boot. After a service restart the operator ends an inherited hold with Enter or Clear hold.

**Keys**
- Shift+Enter in an agent's chat types LF, and none of its events reach xterm. It counts as typing, so the line stays held.
- `TerminalPane` keeps one plain Enter while its view attaches, only if no earlier key was dropped: an Enter after a lost key would send a broken line. One retry after a reattach, then it is dropped and the pane says so (MCR-354). Leaving the pane cancels it.

**Known limits**
- A line whose word never reached the service is safe for `DRAFT_QUIET_MS` after its last key only.
- The operator's own Enter within 250 ms of a task's text sends it: the task reads "failed" but runs, and a hold can stay over the empty box. A click's line can land before a key on its way.
- Nothing ends the approval mark of an agent whose turns aren't tracked; text left there ends by Clear hold or with the session.

## Keys at a permission mark (MCR-375)

**Rules**
- While any permission mark stands, no word of the app ends a hold from before it: that Enter or Ctrl+C went to the dialog, and the line still stands behind it.
- Only the first single key at a question is its answer (`one` in the app's word); every other starts a line. A mark stays up while the approved tool runs.
- No key is the answer where no question of the session's own is known to stand: at the harness's own mark (`Attention::own`), at a subagent's, and at one that is `ahead`. With Codex's own hooks that is a mark beside which a question may be open that leaves the input box usable (MCR-187): one from the title or a notification, one kept over a tool, or a request's set while the title asked already, with nothing marked or over such a mark. The harness's own mark is no such question: a request there counts as with nothing marked.
- A key can be told just before its mark (`ANSWER_LEAD_MS`). One key alone then goes with the mark (`answered`, MCR-122). Not for Claude Code, whose box can be proved: there a line typed ahead of a prompt keeps its hold.
- An Enter can be told just before its mark too. The hold it ended comes back with the mark (`entered`), unless the Enter answered an open question. A mark that had its answer is no open question: the next dialog may take the Enter of a line typed under it.

**Known limits**
- A hold on an empty box:
  - a digit at a subagent's dialog, or at Codex's under a mark that is `ahead`;
  - on Qwen Code an older line sent, or emptied with Ctrl+C or Backspace, while the answered mark still stood;
  - a line sent just before a mark;
  - two single keys under one mark: one the dialog ignores and then the digit, or the answers to two requests already open (MCR-542);
  - a digit for one question, then an arrow and Enter for a second under the same mark, when a third dialog opens within `ANSWER_LEAD_MS`.
- Claude Code's empty box ends such a hold. Codex's does only if the last key went to its box; else it stays until Enter or Clear hold (MCR-534), as always on Qwen Code.
- An Enter or a Ctrl+C that answered a dialog, but is told after the mark went, ends the hold (an `unsent` one too), though the text may still stand there. So does a Ctrl+C told before its mark: only an Enter is remembered.
- An Enter in an idle session isn't remembered either: one that a background subagent's dialog took ends the hold of a line that still stands.
- A line typed between two dialogs of subagents that share one mark loses its hold at the Enter for the second.
- A `needs_human` report under a prompt stays open when a line begun before the prompt is sent while the approved tool runs. An Enter in a dialog of several steps or in its text field can close it.
- A line's first key is taken for the answer after an answer by Esc, mouse or Ctrl+C, after a service restart under an answered mark (`answer_taken` is in memory), and on hooked Codex between the hook and the dialog's painting. A line of one counted character is then not held, and a task can be typed over it (MCR-542).

## Proof of Codex's empty box (MCR-355)

Codex draws a suggestion in its empty box, on a plain screen like a typed line. The app miscounts keys that leave none (the wheel, Tab to queue, `?` then Escape).

**Rules**
- Only a marked screen can prove it (`screen_text_marked`; what counts as an empty box stands at `codex_box_text` and `empty_input_box`), and only when the box was redrawn after the last input (`marked_box_screen`, `redrawn_box`): a stalled Codex still shows the old box.
- The last input is the runner's mark (`inputMark`), counted in output bytes. Rejected: the app's last word about a key (once a second).
- A write on the strength of a proof carries its mark (`ifInputMark`), and the runner refuses it (`INPUT_MOVED`) when input came since. Then, and when such a write fails otherwise, the hold comes back. `proof_marks` does this for the next write after `check_drafts`.
- Anything missing (a mark, a count, a size, an earlier runner, a mark older than the scrollback) proves nothing.

**Known limits**
- A key that changes nothing in an empty box (Down, Esc beside an overlay) leaves the hold until the next key, Enter or Clear hold.
- `answer_program_query` moves the input mark, so the next write is refused and the hold comes back.
- Not seen: an empty box drawn just before a key that a stalled Codex hasn't read, and a key still in the view's socket during the proof. The stall would have to last `DRAFT_CHECK_MS`, or `DRAFT_QUIET_MS` for a click. A placement never adds Enter; a task from the queue does.
- A service restart forgets `proof_marks` (MCR-420).
- Claude Code's proof of a plain empty box asks for no redraw yet (MCR-419).

**A suggestion in Claude Code's box (MCR-761)**
- It ends a hold only if drawn after the last input: the box then on the same row with other words (`suggests_since`), the mark in `proof_marks`. Never an `unsent` hold, nor for a click.
- It stays after a key that changed nothing there (the wheel, Up) or went to a menu, when the box moved, and when an accepted suggestion was cleared and is drawn again.
- Look the same: faint dictated words with no cursor, and one typed letter under the cursor before a faint completion.
