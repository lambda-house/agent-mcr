# Planning before work

## What it does

Plan first (MCR-318, owner, 6 Dec 2026): leads and sessions started by hand are assumed to explore, so Claude Code starts in plan mode, and its plan reaches the Board. Implementers start as before.

Related: [harness-service.md](harness-service.md) (hooks, marks, the state file), [typing-holds.md](typing-holds.md) (keys at a mark), [agent-contract.md](agent-contract.md) (rungs), [FEATURES.md](../FEATURES.md) (the flag `plan-first`, which sets only what the page offers by default).

## Who plans first

`launch_as` sets `Launch.plan_first`, and Claude then starts with `--permission-mode plan` whatever its mode is.

**Rules**
- Claude Code only (`Expresses::plan_first`). Qwen Code has a plan mode but no hook that gives its plan, and Codex has none.
- A new conversation plans first when its profile says `start = "plan"`, or when it is a bare session the operator starts with no supervisor and no task. The operator's `create` may say `plan` either way, which goes before the rule that a resume doesn't plan: that is how a restart plans again.
- Never the root Supervisor, also at a restart: it acts on the operator's requests. Never by an agent's word: `Harness::create` removes `plan` from its request, and an executor plans first only by its own profile.
- A profile whose tools leave out the plan tool (`presents_plans`) can't plan first: in plan mode it could never present its plan. `check` refuses it, `lower_of` drops the start with a note, and `launch_as` asks it of the operator's choice too.

**The start is not the mode**
- `permissions.mode` stays the mode after the plan and the ceiling of the session's executors. Rejected: `plan` as the `mode`. It would then be the ceiling, and a lead's Claude implementers would be refused. No built-in has `mode = "plan"`.
- Under a root, a session that the root would have started in `auto` still gets the root's allow rules and folder trust, so it is like any promoted session once the operator leaves plan. A profile whose own `mode` is `plan` isn't promoted.
- Which mode follows is the operator's choice in Claude's dialog, not the harness's.

**A restart**
- `Tracked.planning` begins as the mode of the launch (`starts_in_plan`) and then follows `permission_mode` in the session's own hooks, never a subagent's conversation or a foreign one's. `restart_plan` passes it on, so a session the operator let out of plan isn't put back, and one they put into plan returns there.
- It is the agent's own report: it can move a restart into plan or out of it, never above the profile's ceiling.

## The plan dialog's mark

Claude's settings get one more hook: `PreToolUse` for `ExitPlanMode` alone (`PLAN_TOOL`), so every other tool call stays at one hook. It prints nothing and never decides (D6).

**Rules**
- The event sets a `permission` mark, so the dialog is a prompt like any other. `Attention.plan` and the call's id decide words and the Board's row, nothing of D6.
- `apply_hook` takes it only from the foreground, in the session's own conversation, which it must name. Any other returns at the top and changes nothing, not even `hooked`.
- The mark comes `ahead` of the dialog, and a hook of the operator's own may still deny the tool. So D6 holds from the mark on, a key isn't yet taken for an answer, and `session_restart` needs `force`, because the turn may still run.
- The mark ends as any prompt's does, with the session's next foreground hook. Rejected: keeping it until the plan tool's own `PostToolUse` named the call. After a plan declined with a word on what to change, the mark stood while the session worked, the operator's keys were taken for answers, and `pump` could type into their unsent line (MCR-85).
- Claude's notice keeps the plan's words only when it is, as a whole, one Claude Code has for that dialog (`names_plan`). An unknown wording costs the words and the Board's Answer, never the mark.
- Input the hook process can't read (no JSON, or cut at 8 MiB) sends nothing, not a made-up tool name: who a hook is from stands in the input too. Claude's notification then marks the prompt.

## The plan's text

The plan is the tool's input, so it may hold a command line or a password in a shape no detector knows (owner, 18 Nov).

**Rules**
- Its text stays in memory: never in the state file (`saved` writes `PLAN_UNSAVED`), a mark, a notification, an inbox message or a log. Writing it "as the agent's message" was tried, and a review found a plain password on disk.
- `reports_list` gives a session the row without the text (`PLAN_LISTED`): what a tool returns goes into the reader's transcript, on disk and indexed. Only the Board shows it, and the terminal, to a session that may read it.
- The hook process does the trimming: it reads no path the payload names, asks `looks_secret` of the whole text before it cuts (a credential split by the cut would leave its start), and says what it left out (`plan_cut`, `plan_withheld`), since the service can't tell.

## On the Board

**Rules**
- A session has one plan report, always of the plan now asked: every `PreToolUse` of the tool replaces it, also one that came without text (`PLAN_UNREAD`). It isn't counted against the agent's report limit.
- The snapshot itself says which row is asked now (`asked`, `Store::plan_asked`). The pane must not join rows to the session list, which it reads apart and which could show an earlier plan as the one to answer.
- `PostToolUse` stamps `approved` only when both hooks named the same call. With no id on either side, or after a service restart, nothing says which plan went through, so there is no stamp. An earlier rule stamped a declined plan.
- The stamp is the agent's report, not a proof, and of the plan as presented: the operator can edit a plan in Claude's dialog under the same call. The row says so.
- A plan report's id is made without a random source (`plan_id`), because `apply_hook` is pure and runs with the store locked.

## Facts about Claude Code

Read in the program file of 2.1.337, none seen live:
- `SessionStart` carries no mode, so after a start `planning` is what the launch set until the next hook that names one.
- Claude Code fills `tool_input.plan` in from its plan file. Its notices for the dialog are in `PLAN_NOTICES`.

## Known limits and what is owed

- A plan left with Esc, or declined with nothing following, sends no hook we know of: the mark stays until the session's next foreground hook, and the session is refused input for that long.
- The end of one foreground call drops a mark while another call's dialog may be open. That holds for every prompt (MCR-350).
- A prompt the harness learns of late, once its dialog is open, or a mark set between the last check and the runner's write, doesn't stop text already on its way: a menu can take a digit as an answer without Enter. Before the Enter the mark is asked again (`submit_as`, MCR-339), for every prompt.
- After a downgrade and a return, an approved plan no longer says so, and a session that planned restarts in its profile's mode (`STORE_SCHEMA` 3).
- Owed live checks (MCR-318): that the hook gets `tool_input.plan` and the same `tool_use_id` as `PostToolUse`; that `PostToolUse` follows only an approval; what follows Esc or "keep planning"; that a notification comes for the plan dialog, and its words (without one a restart there needs `force`); and which modes the dialog offers under a root.
