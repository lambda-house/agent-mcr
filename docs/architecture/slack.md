# Slack

## Slack connector (`slack.rs`, D14)

Part of the harness service, never of the runner or the app. It holds one Socket Mode connection and calls Slack's Web API. The design and what is built: "Slack connector" in `docs/AGENT_HARNESS_DESIGN.md`. The Slack app's manifest: `docs/slack-app-manifest.yaml`. The page's panel: `SlackView.tsx`.

### Rules that must hold

- The bot and app-level tokens live only in the system's secret store (`Vault`, see [memory.md](memory.md)). Never put them in `slack-state.json`, a status, a tool result, a log line or the audit.
- Every change is written to `slack-state.json` before it is acted on. While a write fails, nothing is sent, delivered or acknowledged: a restart would act on the older file again.
- A message reaches a session only from a sender on the channel's list, once, as inbox data (`Message.slack`). It is never typed into a terminal.
- A post goes out only in the state `approved` with `allowed_by` set: by the channel's policy, by the app (`slack_decide`), or by a Slack button that the recorded operator pressed for the stored hash of that text.
- A post is sent at most once. An unanswered call leaves it `unknown`; it is then looked up in the channel's history and never sent again.
- What an agent wrote is escaped and shown without parsing (`plain_text` blocks or `verbatim: true`), so it mentions nobody.
- Only the app, over `control`, changes policies or decides. Sessions ask through the `slack_*` tools; the Supervisor has only `slack_status`.
- The app asks in a native dialog before it connects, before a policy that posts without approval, and before another person's messages may reach an agent.

### Decisions

- Approval in Slack is off at connect (owner, 18 Nov 2026). Only the operator's switch turns it on, after a native dialog; a stored connection keeps its setting.

### A vault that can't be read

- It is `Fail::Vault`, never a refusal by Slack, and changes no stored outcome. `send` reads the token before it marks a post `sending`, so the post stays `approved`.
- The listener looks every `LOOK_EVERY` whether the app token can still be read, also while frames keep coming. If not, it ends the connection (`Stop::Unreadable`) and the panel offers to unlock the keyring. Otherwise the link would look connected while nothing can go out.
