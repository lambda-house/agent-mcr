# Watchdog

The rules that say when a session looks stuck (D20, MCR-726). Code: `tracker/watchdog.rs` judges, `harness_watch.rs` (`harness::watch`) asks the store and acts. Decision and the rules: [AGENT_HARNESS_DESIGN.md](../AGENT_HARNESS_DESIGN.md), "Watchdog".

## What it does

- Every 3 s it looks at each live session. A rule raises a *flag*: a row of the needs list where no other row speaks of the session, and a line on the session's row. The flag goes when its condition ends.
- Some flags also owe one message, to the task's assigner or the session's `listener`, never to the session it is about.
- The flags are in the session's record. The [tracker](tracker.md) records them, and which message was sent for which rule.

## Rules

- **It types nothing, and never interrupts, restarts or ends a session or answers a prompt.** What it causes to be typed is the inbox notice of its own message, in the session that gets it, through `nudge` with every [hold](typing-holds.md).
- `watchdog.rs` is pure: the time comes in. A rule has no other state than the flags it raised.
- One pass has one time (`now`): what comes due during it waits for the next, or its mark would be made before its flag.
- A flag and its message are one write of the state file, so the message goes once. The file is written only when something changes: ask first (`flags_now`, `can_act`), then `update`.
- Only the session's own sign that it took a text, the operator's line there (`end_untaken`) or the end of that task ends *untaken*, never a change of its mark: other marks replace that one, and a notice and a task share it (MCR-770).
- A message holds fixed words and ids, never words of an agent. Only the two older ones hold more: *held* the session's label, *wait-late* the label and the wait's text, quoted.
- A session causes at most four messages or banners an hour (`may_act`); the next one waits. A message whose flag ended meanwhile is dropped.
- Time in which nobody could act counts for nobody: the time before the service started, and any time its loop stood still for more than 60 s (`Clock`). The expected time of a wait does not move.
- `hang_up` records that an end was asked for before the signal, and takes it back when the signal failed. An end nobody asked for is *lost-member*; the operator's close in the app looks like one.

## Known limits

- *Silent* cannot tell a stuck session from one long tool call, and an agent that gives no sign during a turn (no hooks, or a Codex that only notifies) is never judged by it.
- The times of hooks are in memory. After a start of the service *silent* counts from that start.
- A session that ends takes its flags along; a message still owed then is not sent.
