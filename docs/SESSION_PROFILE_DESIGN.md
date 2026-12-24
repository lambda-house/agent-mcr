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

- Show the profile used to launch the focused session, as pinned at launch (the copy whose digest the session record holds), never as `roles.yaml` holds it now. Use its display name when available and fall back to the saved profile ID. Show the model and effort the pinned copy sets. If the pinned copy cannot be read, say the profile may have changed since launch and show no model or effort. Profile details are read-only and available before the first reply. Supervisor sessions show their profile too.
- Keep the existing per-session metrics and last terminal attach below the profile, always shown (MCR-557 removed the **Usage** fold), including the current loading and session-access messages. In split view, the pane follows the focused session, and only that pane's Profile button shows pressed.
- If the Usage pane was open previously, open Profile once; the earlier setting is then replaced. A fold state an earlier build stored is ignored and removed.

## All session stats

The chart icon opens an app-wide popover from any view. Use **All session stats** for its tooltip and accessible label.

This proposal interprets **All session stats** as the existing app-wide counters currently displayed under **Terminal attach**. Move full and unchanged Live list polls, bytes sent for full lists, and terminal attaches by outcome (fresh, since, and fell back) to the popover. The selected session’s last attach stays in the Profile pane. Since MCR-702 it also shows the permission prompts of the sessions still listed, as the Profile pane shows the session's own ([section 7 of the prompts design](PERMISSION_PROMPTS_DESIGN.md#7-a-prompt-ledger)).

## Current UI references

- [LiveWorkspace.tsx](../src/components/LiveWorkspace.tsx) renders the Usage button and controls the selected side pane.
- [SessionStats.tsx](../src/components/SessionStats.tsx) renders per-session usage alongside app-wide counters.
- [harness.ts](../src/utils/harness.ts) defines profile metadata and the existing profile display-name fallback.
