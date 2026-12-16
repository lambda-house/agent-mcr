# Banner clicks

## Banner hold (MCR-180)

### What it does

- A click on a macOS banner opens the session that raised it, and nothing leaves for the operator until they act. Without the hold, opening the session alone would acknowledge its report and tell its agent that somebody looks.
- The hold lives in the app process only (`banner::Hold`). It is never written to a store, and neither the runner's nor the service's protocol carries it.
- **Keep what may leave in the gate, not in guards on the page.** Guarding each path on the page was tried and failed six reviews.

### Posting

- The service posts through `banner::post`. A banner about a session carries `session/<id>/<random>` as its request identifier, with no prompt or command text in it.
- The body does show the attention text, an approval command included, although Notification Centre keeps it on disk (owner, 26 Nov, MCR-184).
- The app asks macOS for the permission right after the person's Allow on the welcome card (`banner::ask`). `post` asks again before each banner, for an install whose app never asked.

### The token

- Only the app's notification delegate issues it (`listen_in_app`, set in `setup` before launching ends). `present` keeps the order: issue the token, tell the page, then bring the window forward.
- A newer click replaces the token and keeps the hold. Opening the session doesn't end it, and it has no deadline.
- Without the input monitor no token is issued, and a click opens nothing (`NO_MONITOR` in the log): a hold that nothing could end must never stand. `watched` has three answers, so that a missing monitor never reads as "no banners here".

### The gate

`banner::gate` is the only check. `acknowledge` is the only sender of the `ack` op and `Views::type_into` the only writer to a view. Each asks the gate first: before the service call, the write and the `Draft`. The views' streams are private to `mod views`, and a test reads the command files for any other exit. Text built to hide from that test is left to review.

While held, the gate refuses:

- every acknowledgement;
- the reports xterm makes of the operator's presence (focus and mouse);
- after the first scroll since the click, keys too (`State::Scrolled`). xterm turns a wheel over a full-screen program that doesn't track the mouse (less, man) into Up and Down keys.

It lets through:

- keys before that scroll: a key typed after the click ends the hold first, so a key that meets the hold was typed before the click;
- the terminal's answers to queries. An OSC or DCS answer counts only when it is whole, because Option+] sends a bare `ESC ]`. A cursor report at row 1 is also F3 with a modifier (`KeyShaped`): it passes while held, and is refused with the keys after a key and before a click.

Not gated: `terminal_resize` (a size is no word of the operator's, and the opened session must draw), reads, and commands that only follow a click or key.

### What ends it

An `NSEvent` monitor sees the operator's input before AppKit dispatches it (`input_of`):

- A key-down ends the hold for acknowledgements and focus. Keys still reach no session until a mouse button goes down (`State::Unclicked`, `CLICK_FIRST`), so the key that ended the hold, and the Enter after it, never answer a menu in a terminal nobody clicked into.
- A mouse button going down ends it whole.
- A scroll ends nothing: momentum from before the click, and fingers resting on a trackpad, come as scrolls too. Nor does activation, focus, a move, a button going up, a modifier alone or anything a script makes.

Only the AppKit and notification calls are macOS code (`banner::platform`). Elsewhere the hold is never armed and the gate lets everything through.

### The page

`utils/bannerHold.ts` mirrors the hold in the main window, for what the operator sees. It holds nothing back for safety.

- Live opens the session only from a list answer whose rows were read after that very click and before a newer one (`stamped_list`, `rowsAfter`), and only if it runs there. Otherwise it says that the session no longer runs.
- While the mirror holds, no terminal takes the keyboard, and xterm gets no wheel that it would turn into keys or a report.
- A refusal is quiet where the page sent on its own (the automatic acknowledgement, a report, a key after a scroll) and for what the terminal made (`madeByTerminal`). It is shown where the operator asked.

### Tests

`banner_cases.json` is one table, run by the Rust tests and by the page's fake hold (`src/test/bannerGate.ts`). Put a new case there.

### Known limits

- The service's own delegate and fallback are not built: MCR-185 must first record which process macOS hands a click to. Until then, an activation that reaches the page before the delegate runs can let an acknowledgement and a report leave before the token exists.
- Keys queued in a pane that the banner replaces are dropped, as at every pane switch (MCR-224).
- Answers to queries that are replayed from the scrollback at mount still go out, and a refused focus report isn't sent again.
