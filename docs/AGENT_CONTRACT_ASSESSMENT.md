# Agent contract assessment

Agent MCR, epic [MCR-404](https://teob.atlassian.net/browse/MCR-404) · 11 December 2026 · read from `origin/main` at [c72d5e6](https://github.com/lambda-house/agent-mcr/commit/c72d5e6)

How roles map to the permission model, what skills and role focus amount to, what envelope a session runs in, and how far sandboxing and isolation go, for each of the seven supported agents and terminals. Section 9 proposes a roadmap to close the gaps.

> **Read this first.** This is a read-only assessment of code and docs, a snapshot of one day. No test, build or live session was run. A claim that rests on the docs alone is marked *(docs)*. The design and its signed decisions stay in [`AGENT_HARNESS_DESIGN.md`](AGENT_HARNESS_DESIGN.md); each module's design stays in [`ARCHITECTURE.md`](ARCHITECTURE.md). Where this file and those differ, they win.
>
> When it was written, the installed app was 0.3.2 and the contract slices E1 to E4 were on `main` only: unreleased and not checked live.
>
> **Since then (same day):** [#105](https://github.com/lambda-house/agent-mcr/pull/105) (MCR-446, MCR-448, MCR-449) and [#96](https://github.com/lambda-house/agent-mcr/pull/96) (MCR-427) merged, and 0.4.0 was tagged from [#106](https://github.com/lambda-house/agent-mcr/pull/106). The live checks on [MCR-417](https://teob.atlassian.net/browse/MCR-417) are still owed. The rest of the text is left as written.

## Verdict

The contract is real and well pinned as a declaration and launch-rendering layer. It is thin as an isolation layer, and the role layer is half built.

- **Solid:** one envelope per agent, facts derived from it, a conformance test that pins each agent's gaps, a golden record of every launch line, one ladder with guards that fail closed, endpoint launches isolated by home and environment.
- **Weak:** only Codex runs in an OS sandbox. For the other four agents the permission model is the agent's own prompts plus best-effort deny rules. OpenCode and Antigravity cannot be held to their rung.
- **Half built:** skills are parsed and never shipped. The model catalog is not built. Several role fields are validated and enforced by nothing.
- **Not started:** keyed endpoints (E5), OpenCode conformance (E6), Hermes, Gemini CLI and Copilot CLI (E7 to E9).

## 1. Delivery state

| Slice | What | State | Where |
|---|---|---|---|
| E1 [MCR-405](https://teob.atlassian.net/browse/MCR-405) | Envelope, `Facts`, `conform`, name compares removed | Merged | [#89](https://github.com/lambda-house/agent-mcr/pull/89), review [#97](https://github.com/lambda-house/agent-mcr/pull/97) |
| E2 [MCR-406](https://teob.atlassian.net/browse/MCR-406) | Every agent on, Supervisor from its role, Pi a terminal | Merged | [#91](https://github.com/lambda-house/agent-mcr/pull/91); follow-ups MCR-421, MCR-422 |
| E3 [MCR-407](https://teob.atlassian.net/browse/MCR-407) | One ladder, every launch through a profile, guards | Merged | [#98](https://github.com/lambda-house/agent-mcr/pull/98), [#102](https://github.com/lambda-house/agent-mcr/pull/102), [#103](https://github.com/lambda-house/agent-mcr/pull/103); P2s MCR-446, 448, 449 in [#105](https://github.com/lambda-house/agent-mcr/pull/105); MCR-447 deferred to 0.4.1 |
| E4 [MCR-408](https://teob.atlassian.net/browse/MCR-408) | Keyless inference endpoints, isolated launches | Merged | [#92](https://github.com/lambda-house/agent-mcr/pull/92); follow-ups MCR-424, 425, 428, 429, 436, 437, 438 |
| E5 [MCR-409](https://teob.atlassian.net/browse/MCR-409) | Keyed endpoints: vault and a loopback proxy | Not started | Needs a security review first |
| E6 [MCR-410](https://teob.atlassian.net/browse/MCR-410) | OpenCode conformance | Not started | |
| E7 to E9 | Hermes, Gemini CLI, Copilot CLI | Not started | [MCR-411](https://teob.atlassian.net/browse/MCR-411), [MCR-412](https://teob.atlassian.net/browse/MCR-412), [MCR-413](https://teob.atlassian.net/browse/MCR-413) |
| Roles R1 | `roles.yaml`, Settings → Roles | Built | [MCR-400](https://teob.atlassian.net/browse/MCR-400), released in 0.3.x |
| Roles R2 | Model and effort lists from the agents | Not built | No `catalog` on `Adapter` |
| Roles R3 | Written skills shipped to sessions | Parsed only | `roles.rs`: "read and checked, not yet shipped" |

Every live check is owed on [MCR-417](https://teob.atlassian.net/browse/MCR-417).

Jira lags the code: the epic and every child, the four merged slices included, still read "To Do". D18, the roles design, is still marked as awaiting the owner's signature, though R1 is built on it.

## 2. The agents

Seven adapters. Five are agents; two are terminals that owe the contract nothing. Source: the envelope statics and the test list `KNOWN` in `src-tauri/src/agents/envelope.rs`.

| | Claude Code | Codex | Qwen Code | OpenCode | Antigravity | Pi | Terminal |
|---|---|---|---|---|---|---|---|
| Kind | agent | agent | agent | agent | agent | terminal | terminal |
| Channel | Stable | Stable | Beta | Beta | Experimental | Experimental | Stable |
| Level | C3 | C2, C3 once its hooks report | C3 | C0 | C1 | C0 | C0 |
| Turn state | hooks from start | `notify` after first turn | hooks from start | **none** | **none** | none | none |
| Prompt seen | hooks | screen | hooks | **no** | screen | no | no |
| Conversation bound | at launch | reported | at launch | plugin hook | **no** | no | no |
| Harness MCP server | file | command-line words | file | environment | **none** | none | none |
| Takes tasks, can be an executor | yes | yes | yes | **no** | **no** | no | no |
| Supervisor seat | yes | no | no | no | no | no | no |
| History | JSONL | JSONL | JSONL | its database | **none** | none | none |
| Resume | yes | yes | yes | **no** | yes | yes | no |
| Endpoint APIs | Anthropic messages | OpenAI Responses | none | OpenAI chat | none | none | none |
| Conformance gaps | none | none | none | turns, prompt, resume | turns, conversation, MCP, history | none owed | none owed |

- **Three first-class agents:** Claude Code, Codex and Qwen Code. Only they take tasks, run as executors, restart, and fill the harness roles (lead, implementer, validator, sre, backlog).
- **Claude Code alone** holds the Supervisor seat: an agent with hooks from its first moment that asks before `terminal_write`.
- **OpenCode and Antigravity are hosted, not managed.** They get a rung and nothing else: no tasks, no restart, custom roles only. Antigravity's plugin is staged in code but dormant *(docs)*.
- **The nine seed roles** sit on Claude Code (six) and Codex (three). None is on Qwen Code, OpenCode or Antigravity.

## 3. The permission model

### The ladder

Four rungs, lowest first: ReadOnly, Ask, Edit, Auto. Shared code compares rungs, never the agents' own words.

| Agent | ReadOnly | Ask | Edit (bare) | Auto | Tool lists | Config-folder guard | Harness MCP pre-approved |
|---|---|---|---|---|---|---|---|
| Claude Code | `plan` | `manual` | `acceptEdits` | `auto` | deny and only | deny rules | yes |
| Codex | `read-only` | none | `workspace-write` | none | none | its sandbox | no |
| Qwen Code | `plan` | `default` | `auto-edit` | `auto` | deny | deny rules | yes |
| OpenCode | `read-only` | `ask` | `edit` | none | none | best-effort | no |
| Antigravity | `plan` | none | `accept-edits` | `auto` | none | **none** | no MCP |

Rules that hold in code:

- Every agent's bare line starts on Edit.
- A role's mode must be one of its agent's rung words. Auto is refused for every role. Ten words that skip the operator's prompts (`bypassPermissions`, `danger-full-access`, `yolo`, `--auto` and the rest) are refused by name.
- Every launch is rendered from a profile, a bare one from the agent's bare profile, so a bare session carries the same guards as a role session.
- An executor is never above its creator's rung: deny lists are unioned, an only list is intersected, push is lowered to none.
- A guard that cannot be written refuses the launch instead of being dropped.
- An updated client sends an outdated harness service no launch at all. The docs call this best-effort, not a wall.

### How a role maps onto it

| Role field | What it becomes | Enforced by |
|---|---|---|
| `agent` | The adapter | launch |
| `model`, `fallback_model`, `effort` | Command-line words, only where the agent takes them | launch |
| `endpoint` | An inference endpoint and its model | launch, isolated |
| `permissions.mode` | The rung word | launch |
| `permissions.plan_first` | Start in plan, work in the mode after | launch, Claude Code only |
| `permissions.deny`, `deny_sets` | Deny rules | launch, Claude Code and Qwen Code only |
| `permissions.only` | The only tools it has | launch, Claude Code only |
| `permissions.push: delivery` | Allow rules for a branch push and a merge; merge and push leave the owner words | launch, lead role only; Codex still asks |
| `permissions.worktree: scratch` | A detached worktree is required | harness |
| `rules` | The role kind: its harness guide and check rules | check |
| `limits.max_executors` | A cap on executors | harness |
| `contract.owner_words` | Words added to the cockpit's guarded list | cockpit |
| `definition` | Text appended to the role guide | guidance only |
| `skills` (names) | Shown in `whoami` | **nothing** |
| `mcp` | Shown in `whoami` as expected servers | **nothing** |
| `contract.done`, `report_status_every_min` | Shown in `whoami` | **nothing** |
| `limits.tokens_soft`, `reservations` | Validated, lowered for executors | **nothing** |

### Three things the ladder does not say on its face

1. **Auto is refused in roles and still reached through `auto-mode.json`.** A root promotes Claude Code's Ask and Edit rungs to `auto`, so every Claude Code session under a root runs on the Auto rung outside plan, the sre role's `kubectl` included. That is by design (MCR-152) and documented, and only the operator edits the file. But the role's rung is then not the effective one, and whether Auto becomes a rung a role can name (D18a) is undecided.
2. **A rung means different things per agent.** Codex's Edit is an OS sandbox. Claude Code's and Qwen Code's Edit is their own prompt logic plus deny rules. OpenCode's is a config block that a project can widen. Antigravity's is a flag.
3. **Deny rules match command text.** The docs list what they miss: `git -C`, aliases, scripts, `gh api`. The stated boundaries are branch protection, read-only credentials and the operator's prompts.

## 4. Skills and role focus

What keeps a session on its role today:

| Mechanism | Reaches | Strength |
|---|---|---|
| Harness role guide | Claude Code as the plugin skill `agent-mcr:role`; Codex and Qwen Code through the `guide` tool | advisory: nothing checks it was read |
| Operator's definition | Appended after the harness guide, which wins | advisory |
| Peers note | System prompt (Claude Code, Qwen Code), developer instructions (Codex), first prompt (OpenCode, Antigravity) | advisory |
| Rung, deny rules, only list, push | The agents that take them | enforced at launch, best-effort at run time |
| Executor cap, scratch worktree, supervisor and validator rules | The harness | enforced |

- **Written skills are not shipped.** The `skills:` map in `roles.yaml` is parsed and checked. Nothing writes it into a plugin folder or serves it, and there is no `skill` tool.
- **Named skills are not checked.** A role naming `main-line` starts whether or not that skill is installed. The designed presence check is not built.
- **Expected MCP servers are not checked.** A role that expects `atlassian` or `kubernetes` starts without it. The role guide asks the agent to say so in its first status.
- **OpenCode and Antigravity get no role guide.** A role on them changes the rung and nothing else.
- **Usage limits are unbuilt.** Token limits and reservations are stored and lowered, never read.

## 5. The envelope a session runs in

Every hosted session gets these per launch, with nothing written into the person's own agent config files:

- **Identity from the kernel:** peer credentials and process ancestry, never an id the session sends.
- **The harness MCP server**, and the memory server while memory is on, where the agent takes MCP. The supervisor server goes to the Supervisor only, and its `terminal_write` asks the operator at each call.
- **Hooks for state:** Claude Code and Qwen Code from the start, Codex's `notify`, OpenCode's one conversation hook.
- **The peers note** and, with a role, the role guide.
- **Its rung words and guards** from the profile.
- **Only the operator answers a permission prompt.** Tasks, `terminal_write` and interrupts are refused while one is open.
- **Nothing is typed into a box that holds the operator's unsent line.**

An ordinary session otherwise starts in the person's interactive login shell, with their whole environment, their real home folder and their agent logins.

## 6. Sandboxing and isolation

| Layer | Claude Code | Codex | Qwen Code | OpenCode | Antigravity |
|---|---|---|---|---|---|
| OS sandbox set by the harness | no | **yes**: Seatbelt, read everywhere, write the folder, `/tmp` and its own temp folder | no | no | no |
| Network confined | no | **yes**: off, or a proxy that answers 403 under a root | no | no | no |
| Private temp folder (macOS) | no | yes, per session | no | no | no |
| Config-folder guard | deny rules, file tools only, Unix only | sandbox | deny rules, Unix only | best-effort, [MCR-442](https://teob.atlassian.net/browse/MCR-442) | **none** |
| Rung can be widened from outside the launch | the person's own allow rules still apply | managed config still applies | not assessed | **yes**, by a project, read-only included | not assessed |
| Endpoint isolation | yes | yes | no endpoints | yes | no endpoints |

### Isolation that exists

- **Managed worktrees** give each executor its own checkout, branch or detached, with repository hooks and filters disabled for the harness's own Git. This separates working copies. It is not a boundary: a session can write outside its worktree as far as its rung lets it.
- **Endpoint launches** are the one place with real starting-state isolation: a config home per endpoint and agent, opened without following links; an allowlisted environment; a refusal when a folder above holds config that could carry credentials; a start pinned to the checked folder. Tests cover it. It is macOS and Linux only, keyless only, and covers transport and the starting environment, not what the model reaches through its tools.

### Isolation that does not exist

- **None between sessions.** Every check fails closed, and none is a wall between programs of the same user. A hosted agent with a shell can reach the sockets, read other processes' environments, write `roles.yaml`, or start an older binary.
- **No sandbox for four of five agents.** The design records "a sandbox per agent" as an option for when untrusted agents are run. No slice builds it. Whether Claude Code's own command sandbox could confine writes was to be checked during the roles work; no result is recorded.
- **Windows:** no config-folder guard, every endpoint launch refused ([MCR-424](https://teob.atlassian.net/browse/MCR-424)), a connect without a deadline.

## 7. Risks and gaps, most important first

1. **Unreleased and unverified live.** E1 to E4 were on `main` only. The ladder changes every launch: OpenCode now asks before every shell command, bare Claude Code and Qwen Code sessions get the guard, and every launch is refused until the harness service restarts. None of it had run in the real app. [MCR-417](https://teob.atlassian.net/browse/MCR-417) holds the checks.
2. **OpenCode is offered a rung it cannot be held to.** A project's own OpenCode config can widen any rung, read-only included; Settings already says so, and [MCR-442](https://teob.atlassian.net/browse/MCR-442) holds the fix. (Antigravity's [MCR-460](https://teob.atlassian.net/browse/MCR-460) guard is passed as `--settings` `permissions.deny` `write_file(<dir>)`; no live run has shown it hold.)
3. **Isolation is Codex-only.** The envelope has the field for it and one agent that sets it. Filed as a decision: [MCR-459](https://teob.atlassian.net/browse/MCR-459).
4. **The effective top rung is set outside the ladder** by auto-mode roots, and D18a is undecided. Documented, and the operator's own file.
5. **Role focus is advisory.** Skills, expected MCP servers, report cadence, done fields and token limits are unenforced. R2 and R3 sit inside [MCR-400](https://teob.atlassian.net/browse/MCR-400) without keys of their own. The unenforced fields are filed as [MCR-461](https://teob.atlassian.net/browse/MCR-461).
6. **`roles.yaml` is writable by any agent's shell.** The guard covers file tools; a change is noticed, not blocked. Once skills ship, an edited skill is instructions to every session of a role. Tracked as [MCR-402](https://teob.atlassian.net/browse/MCR-402).
7. **Known defects on `main`.** MCR-446 (a delivering lead bound as an ordinary executor), MCR-448 and MCR-449, all fixed since in #105; MCR-447 (a stale mount stalls every launch), deferred; [MCR-451](https://teob.atlassian.net/browse/MCR-451) (an executor the harness did not track, which reads like MCR-322 again); MCR-438 (after a rollback an older service restarts an endpoint session on the vendor).
8. **Endpoints are partial.** No keys (E5), no Windows, no Qwen Code, no History for endpoint sessions (MCR-425), a fixed placeholder bearer sent to the endpoint (MCR-436).
9. **Codex friction.** No Ask rung, no tool lists, no pre-approved harness tools. A Codex lead that delivers still asks before each push, and its only fence is the sandbox.
10. **Tracker hygiene.** Merged slices read "To Do" and D18 is unsigned, so Jira shows an epic that has not begun.

## 8. Recommended next steps

1. **Release 0.4.0 and run the checks on MCR-417** before more contract work lands on top. Everything here is judged against code that had not run live.
2. **Decide what sandboxing the contract promises** ([MCR-459](https://teob.atlassian.net/browse/MCR-459)): accept "Codex only, prompts elsewhere" in writing, or probe Claude Code's and Qwen Code's own command sandboxes and declare the result in the envelope.
3. **Close OpenCode's rung gap:** OpenCode's layering ([MCR-442](https://teob.atlassian.net/browse/MCR-442)). (Antigravity's [MCR-460](https://teob.atlassian.net/browse/MCR-460) guard is now implemented via `--settings`.)
4. **Give R2 and R3 keys of their own**, or state that role focus stays advisory. The presence check for named skills and expected MCP servers is the cheapest real gain ([MCR-461](https://teob.atlassian.net/browse/MCR-461)).
5. **Do OpenCode conformance (E6) before the new agents (E7 to E9).** A new agent on the Qwen Code template is cheap; the two hosted-not-managed agents are where the contract is weakest.
6. **Sign or amend D18, and move Jira** for E1 to E4.

## 9. Roadmap to close the gaps

A proposal, not a decision. Six stages, each with one goal and a test for when it is done. Sizes are relative estimates (S, M, L); the only figure from an issue is MCR-402's one to two days. For scale: E2 took 36 review rounds and E3 took ten.

| Stage | Goal | Work | Done when | Size |
|---|---|---|---|---|
| 0 · Ship | What is merged runs in the installed app | Merge [#105](https://github.com/lambda-house/agent-mcr/pull/105) and [#96](https://github.com/lambda-house/agent-mcr/pull/96) (done since). Release 0.4.0 and restart the harness service (owner). Run the contract's checks on [MCR-417](https://teob.atlassian.net/browse/MCR-417). Then 0.4.1: MCR-447, [MCR-451](https://teob.atlassian.net/browse/MCR-451), MCR-438. Move E1 to E4 in Jira; sign or amend D18. | The installed app starts every session through the ladder, and the E1 to E4 checks on MCR-417 are ticked | S, mostly the owner's time |
| 1 · Hold | Every promise the contract already makes holds, or is withdrawn | [MCR-402](https://teob.atlassian.net/browse/MCR-402): a changed `roles.yaml` or `auto-mode.json` has no effect until accepted in the app. [MCR-442](https://teob.atlassian.net/browse/MCR-442): OpenCode's rung survives a project's own rules, with a security review. [MCR-460](https://teob.atlassian.net/browse/MCR-460): Antigravity's `--settings` `permissions.deny` guard is passed (`write_file(<dir>)`), and a profile's deny rule that has no documented equivalent is refused; a live check is owed. [MCR-459](https://teob.atlassian.net/browse/MCR-459): probe Claude Code's and Qwen Code's command sandboxes, then decide. | For each agent the guard holds or the app refuses the rung; an edit to either file from outside the app changes no new session | M each for MCR-402 and MCR-442; S for MCR-459 |
| 2 · Focus | A role is more than a rung and a guide | Skills (R3 of [MCR-400](https://teob.atlassian.net/browse/MCR-400)): ship written skills, refuse a start when a named skill is missing. [MCR-461](https://teob.atlassian.net/browse/MCR-461): check expected MCP servers at launch, mark the rest advisory. Decide D18a with [MCR-146](https://teob.atlassian.net/browse/MCR-146): Auto as a rung a role names, or root-only as now. Model lists (R2) last. Budgets ([MCR-212](https://teob.atlassian.net/browse/MCR-212), MCR-150) later, on their own design. | A role with a written skill starts on Claude Code and on Codex and each session can quote it; a missing skill or MCP server refuses the start by name | L for skills; S for MCR-461; S for R2 |
| 3 · Manage | No agent is hosted without being managed | [MCR-410](https://teob.atlassian.net/browse/MCR-410): OpenCode turns, prompts, resume, restart. Antigravity plugin slices of [MCR-319](https://teob.atlassian.net/browse/MCR-319) (MCR-326, 327, 328, 345) are implemented. | The conformance test lists no gap for OpenCode; Antigravity lists none | L for OpenCode |
| 4 · Endpoints | Endpoints work everywhere they are offered | Small first: MCR-425 (History), MCR-436 (placeholder bearer), MCR-429, MCR-437. Then [MCR-424](https://teob.atlassian.net/browse/MCR-424) (Windows). Then [MCR-409](https://teob.atlassian.net/browse/MCR-409) (keyed endpoints), security review before any code. MCR-428 (Qwen Code) waits on Qwen Code itself. | An endpoint session appears in History, starts on Windows, and a keyed endpoint puts no key in any launch | S for the four; M for Windows; L for keyed |
| 5 · New agents | Each new agent enters complete | [MCR-412](https://teob.atlassian.net/browse/MCR-412) Gemini CLI first, on the Qwen Code template. [MCR-413](https://teob.atlassian.net/browse/MCR-413) Copilot CLI. [MCR-411](https://teob.atlassian.net/browse/MCR-411) Hermes last: it needs a signed config exception. | Each is in the conformance test with no gap, and its guard holds | M, M, L |

### Why this order

- **Ship before building more.** Four slices have never run live. A finding from MCR-417 is cheaper now than under two more slices.
- **MCR-402 before skills.** A shipped skill is instructions to every session of a role. The file that holds it should not be changeable by any agent's shell first.
- **MCR-442 before OpenCode conformance.** Conformance lets OpenCode take tasks and run as an executor. Its rung should hold before it does.
- **Stage 1's four items do not depend on one another** and can run as separate lanes, within the one-build-at-a-time rule. Stage 4's small items fit any gap.

### What this changes in the signed order

The order of 10 December is E5, E6, E7, E8, E9. This roadmap moves three things, and each needs the owner's word:

- Hardening and role focus (stages 1 and 2) come before any further slice.
- E6 (OpenCode) comes before E5 (keyed endpoints): it closes existing gaps, and E5 opens a new network surface that needs its own security review.
- E8 and E9 come before E7: Gemini CLI reuses a template that already conforms, and Hermes needs a config exception.

### Decisions the roadmap waits on

1. The reorder above: accept, or keep E5 next.
2. [MCR-459](https://teob.atlassian.net/browse/MCR-459): does the contract promise an OS sandbox beyond Codex?
3. D18a with [MCR-146](https://teob.atlassian.net/browse/MCR-146): may a role name Auto, or does only an auto-mode root reach it?
4. Antigravity: plugin slices (MCR-319) and `--settings` guard (MCR-460) implemented on `antigravity-parity`.
5. D18: sign or amend.

## Filed from this assessment

| Issue | What |
|---|---|
| [MCR-459](https://teob.atlassian.net/browse/MCR-459) | Decide what OS sandboxing the contract promises; probe Claude Code's and Qwen Code's own command sandboxes |
| [MCR-460](https://teob.atlassian.net/browse/MCR-460) | Probe whether Antigravity's settings flag can carry the config-folder guard (implemented via `--settings` `permissions.deny`) |
| [MCR-461](https://teob.atlassian.net/browse/MCR-461) | Role fields that nothing enforces: enforce them or mark them advisory |
| [MCR-404](https://teob.atlassian.net/browse/MCR-404) | Comment: where the epic stands and the findings in short |
| [MCR-400](https://teob.atlassian.net/browse/MCR-400) | Comment: R1 built, R2 not built, R3 parsed and not shipped |

No issue was transitioned.

---

Sources: `src-tauri/src/agents/envelope.rs`, the seven envelope statics, `roles.rs`, `roles-seed.yaml`, `profiles.rs`; `docs/ARCHITECTURE.md`, `docs/AGENT_HARNESS_DESIGN.md` and the unreleased section of `CHANGELOG.md`; Jira epic MCR-404 and pull requests #96 and #105, as they stood on 11 December 2026.
