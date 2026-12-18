# Profiles and roles

## What it does

- Settings → Roles edits `<config dir>/roles.yaml` (MCR-400). Without it, MCR uses `roles-seed.yaml`.
- `roles::expand` turns each role into an `AgentProfile` (MCR-126). `profiles::check` validates it. Each session records the profile id and version.
- [Claude startup inventory](../../scripts/claude-inventory/README.md) defaults to compact built-ins for bare sessions and roles without a tool list. This launch default does not restrict delegation. Skill and MCP expectations alone change nothing.

Related: [agent-contract.md](agent-contract.md) (what each agent can be told, the modes as one ladder), [inference.md](inference.md) (a role's `endpoint`), [supervisors.md](supervisors.md) (who may start whom), [auto-mode.md](auto-mode.md).

## Agent profiles

**Where they come from**
- From the roles file and the compiled Supervisor only: never from a repository, a session's folder or the text of a request, and never through a link. A caller names an id, and `create_as` loads the profile itself (`profiles::choose`).
- No agent or supervisor tool writes a role. Only Save in the app does, on the person's click.
- A role that fails `check` costs only itself and is listed with its reason. A file that can't be read leaves the compiled Supervisor, so there is always one.
- The ids of the former built-in profiles still find the role each became (`roles::OLD_IDS`), because stored sessions name them.
- The seed and the compiled Supervisor are for everyone: they name no skill, server, reservation, host or tool of ours (MCR-25). SRE is only in a saved file.

**Decision: no approval of the file** (owner, 2026-12-08; it replaced an approval by content hash). Any program of the owner's user can write the file, so an approval stopped only accidents. What bounds a role is `check` and `lower_of`.

Two things stand beside that, and neither is a wall:
- `agents::config_guard` denies the agents' file tools the config folder on every launch of an agent that takes deny rules, a bare one too. A folder that a rule can't carry refuses the launch; the guard is never dropped in silence. Shell commands that write there aren't caught: they ask, as any command does (the operator, or the classifier under an auto-mode root). Unix only, because the path rules aren't verified on Windows.
- Settings → Roles says when the file changed outside the screen. The service keeps the digest of the last save in the secret store, not beside the file, where an agent could change both (`roles::mark_known`, `roles::changed`). It is a notice and blocks nothing.

**What a profile may say** (`check`)
- It is an allow-list. Every table refuses unknown fields, and no field passes words to a command line: no extra arguments, raw `-c`, settings, added folders or `--allowedTools`.
- A field the agent can't be told is refused, never ignored.
- Words that skip the operator's prompts (`envelope::NEVER`) are never allowed. The Auto rung is refused for every role until D18a and a security review; for the Supervisor and a validator it is refused for good.
- The Supervisor's agent must report from its first moment (C3) and ask the operator before `terminal_write`. The other roles need an agent that takes tasks (C2), else the role is `custom`. A terminal takes no role.
- Tool lists are best-effort: an agent can step around a prefix rule. What holds a promise is branch protection, read-only credentials and the operator's prompts. `CEILING_NOTE` says so wherever the ceiling is shown.

**Owner words.** `OWNER_WORDS` is the one list for the cockpit and the profiles. A profile adds words and never removes one; only a delivering lead holds merge and push itself.

**The role's text.** `definition` reaches the agent through its role skill and the `guide` tool, after the harness's own role guide, which wins. It is never typed. The guide is asked of the agent, not enforced.

## Launch, restart and refresh

**Rules**
- A profile's fields reach a command line only through `Adapter::profile_words`, a fixed mapping, on both launch paths (`command_line`, `windows_args`). Tool flags are variadic, so the harness's own flags follow them, and a rule never starts with `-`.
- `profile_fits` checks the profile again at every launch. The Supervisor role starts the root Supervisor only, and the root takes no other role.
- The launched text is pinned by digest (`pin`), and a restart starts those same bytes, checked by this build's ceiling. A missing service record or a missing, changed or refused pin prevents a restart. Runner metadata alone cannot distinguish a bare agent from one with a role. The new session keeps the folder and takes over the worktree record.
- Only `refresh_profile` takes the role as it is now. It is lowered again to the recorded ceiling, also when it fitted at the start: it may have widened since. Without that ceiling's pin it refuses. A lead that only lost its delivery has no ceiling; `undelivered` records that, and a refresh takes delivery out again.
- A role with `worktree = "scratch"` needs `worktree: {repo, commit}` when an agent starts it. The operator's own launch and a resume don't (MCR-174).
- What a session shows of its profile (`Tracked.agent_profile`, `session_facts`) comes from the harness's record, never from what the agent says. The record is read leniently, so one a later build wrote never costs the session.

## An executor is never wider than its creator (`lower_of`)

- Denies and owner words are united, only-lists intersected; the lower mode, push and limits win. Model and effort are the asked profile's, because they aren't rights.
- A bare agent asked for by a creator with a profile goes through the same rule.
- What the executor's agent can't be told is named in the result. An only-list it can't take refuses the start.
- A creator that may not edit gives an agent without tool lists its read-only mode. Otherwise its deny rules would be lost on the way.
- A creator whose pin can't be read starts no executor.
- Nothing is lowered into Claude Code's `plan`: whether the `mcr` writes pass there isn't verified.

## A lead that delivers (MCR-136)

**Decision** (owner, 2026-11-23): a role with `push = "delivery"` pushes and merges its track's work without asking for each one, under the contract in its role guide. CLAUDE.md has that contract's terms.

**Rules**
- Only the `lead` role may have it. It is never handed down: below a delivering lead nothing pushes, and an agent that takes such rules also gets `NO_DELIVERY_DENIES`.
- Only a lead that works for the root Supervisor or for nobody delivers (`profiles::below`). A launch, restart or refresh below any other session takes delivery out, and `bind` refuses to put a delivering lead there.
- Claude Code gets exactly two allow rules: `git push origin *` and `gh pr merge --merge -- *`. In the second the wildcard stands after the end of the options, so it can't carry a flag. Denies win over them.
- The launcher adds its denies at every launch, also for an older pinned profile. They cover `--admin`, body files, push command overrides, `ext::` destinations (MCR-143) and version tags.
- Codex has no such lists. Its lead keeps the sandbox and `on-request`: each push and merge asks the operator (D6), or Codex's own reviewer under an auto-mode root ([auto-mode.md](auto-mode.md)).
- The start menu says which roles deliver without asking, and offers them only while the feature `delivering-lead` is on. The features decide what the menu offers, never what the service accepts.

**Decision: few safe deny rules, not exhaustive ones.** A rule matches text, not words. A false deny of an ordinary push is worse than a missed exotic form, because the boundary that holds is the protection of main. `FORCE_PUSH_DENIES` lists the forms it doesn't catch, and the role guide says so too.

**Version tags are the owner's** (MCR-254). `git push origin *` also matched `git push origin v0.2.4`, and a pushed `v*` tag starts the release workflow. `tag_push_denies` therefore denies tags, with one rule per digit: `v*` can't tell `v0.2.4` from the branch `validator-fix`.
- The price is two names. A branch that starts with `v` and a digit, or with `tags/v`, is pushed as `HEAD:refs/heads/<branch>`.

**Known limits of the tag rules**
- They see the command text only. Git also picks refs from its config, and `git -C`, `git -c`, aliases and scripts fall outside both the allow and the deny rules.
- GitHub can't tell an agent from the owner, because they share credentials. The `release` environment stops publishing only after a run has started. A ruleset on `v*` tags is the owner's step ([MCR-195](https://teob.atlassian.net/browse/MCR-195)).
- On Windows the rules with `"` are left out, because `cmd_line` refuses that character. Whether a plain rule catches a quoted name there isn't verified.

## Facts about Claude Code's rules

- `*` is the only wildcard and matches any text, spaces included. A trailing ` *` also matches the bare command, but only when it is the rule's only `*`. Deny is evaluated before allow (code.claude.com/docs/en/permissions).
- 2.1.337 was seen to match deny rules against the parsed arguments too. That isn't documented.
- An `Edit` rule with a path covers every file tool that writes. A `Write` rule with a path never matches, and Claude Code warns of it at each start (MCR-494).

## Not built

- Push to feature branches (`push = "feature-branches"`) and gateway inference (`source = "gateway"`): `check` refuses both.
- Usage from transcripts: `tokens_soft` is a number nothing measures.
- The `skills` written in the roles file are read and checked, not shipped.

Not verified live: what each role's agent does with its mode and rules, one check per role (MCR-126 M3).
