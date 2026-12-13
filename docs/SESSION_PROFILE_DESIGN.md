# Session Profile and All session stats

Replace **Usage** with **Profile** in the session toolbar. Open the existing side pane with the running session’s profile at the top and **Usage** expanded below it. Place a bar-chart icon immediately to the left of **Settings** in the window toolbar.

```text
Window toolbar                            [chart] [Settings]
                                           All session stats

Session toolbar           Changes   Documents   Profile
                                                ┌─────────────────────┐
                                                │ Profile             │
                                                │ Codex · Reviewer    │
                                                │ Model  GPT-5.5      │
                                                │ Effort High         │
                                                │                     │
                                                │ ▾ Usage             │
                                                │   Context · Cache   │
                                                │   Tokens · Tools    │
                                                │   Skills · Session  │
                                                │   Terminal attach   │
                                                └─────────────────────┘
```

## Profile pane

- Show the profile used to launch the focused session. Use its display name when available and fall back to the saved profile ID. Show the configured model and effort when known. Profile details are read-only and available before the first reply.
- Keep the existing per-session metrics and last terminal attach under **Usage**, including the current loading and session-access messages. In split view, the pane follows the focused session.
- If Usage was open previously, restore Profile with Usage expanded.

## All session stats

The chart icon opens an app-wide popover from any view. Use **All session stats** for its tooltip and accessible label.

This proposal interprets **All session stats** as the existing app-wide counters currently displayed under **Terminal attach**. Move full and unchanged Live list polls, bytes sent for full lists, and terminal attaches by outcome (fresh, since, and fell back) to the popover. The selected session’s last attach stays under **Usage**.

## Current UI references

- [LiveWorkspace.tsx](../src/components/LiveWorkspace.tsx) renders the Usage button and controls the selected side pane.
- [SessionStats.tsx](../src/components/SessionStats.tsx) renders per-session usage alongside app-wide counters.
- [harness.ts](../src/utils/harness.ts) defines profile metadata and the existing profile display-name fallback.
