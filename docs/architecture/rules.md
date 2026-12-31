# Rules that cross modules

The rules that more than one module must keep, each with its source, the code that enforces it and the tests that prove it ([MCR-861](https://teob.atlassian.net/browse/MCR-861)). **The linked source governs when the two disagree.** The reasons and the details are there, not here.

- `Source`: the document that sets the rule. A decision has its status: signed, or proposed and awaiting the owner's signature. A proposed one can be built.
- `Code`: `file::symbol`, or `file::Type::member`. A Rust file is given from `src-tauri/src/`, any other file from the repository's root.
- `Tests`: tests that fail when the rule is broken. "Partial" says what they cover or miss; "no test" means that none was found.

A rule of one module stays in that module's file. Keep the form: one line of text, then one line for each part, and code marks in `Code` and `Tests` for references only. `src/architectureDocs.test.ts` fails on another form, and when a link, a symbol or a test named here is gone. It can't tell whether a test still proves its rule: check that when you change either.

## Processes and callers

### Agents outlive the app
Quitting or updating the app ends no session: the runner is a process of its own.
- Source: [D1](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, What it does](runner.md#what-it-does)
- Code: `runner.rs::serve`, `runner.rs::ensure_unit`
- Tests: no test

### The runner holds terminals, the service decides
The runner owns the agents' terminals and holds no policy, no MCP and no store. Those are the harness service's.
- Source: [runner.md, What it does](runner.md#what-it-does)
- Code: `runner.rs::serve`, `harness.rs::serve`
- Tests: no test

### One gate for the background units
Only the app's own folder may manage the background units, through `may_manage`; a test or another folder never touches them.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [runner.md, The unit and its gate](runner.md#the-unit-and-its-gate)
- Code: `runner.rs::may_manage`, `runner.rs::own_folder`
- Tests: `runner.rs::another_folder_or_a_test_never_touches_the_background_units`; partial: `upgrade.rs::another_copys_service_is_never_stopped` (the decision, from given facts)

### No unit without the person's consent
A background unit starts only with the person's consent: their answer in a native dialog, or a unit that an earlier version installed for the app's own folder. No page and no agent sets it.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [consent.md, Consent](consent.md#consent)
- Code: `runner.rs::decision`, `runner.rs::ensure_unit_by`, `harness_commands.rs::harness_background_allow`
- Tests: partial: `runner.rs::units_start_only_after_the_person_allowed_them` (the decision and a refused start, not a real start nor who sets the consent)

### The runner's protocol only grows
The runner's `PROTOCOL` changes only additively, because the app also speaks to the version before.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [runner.md, The protocol](runner.md#the-protocol)
- Code: `runner.rs::PROTOCOL`, `runner.rs::protocol_fits`, `runner.rs::check_protocol`
- Tests: no test

### The kernel says who calls
A caller's identity comes from the kernel's record of the peer process, never from an id it sends. A caller that can't be told is refused.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [D13](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `peer.rs::Peer`, `harness.rs::Harness::who_among`
- Tests: `peer.rs::a_connection_from_this_process_is_recognised`; partial: `peer.rs::walk_ancestry_distinguishes_found_outside_and_unknown`, `harness.rs::a_bridge_asks_who_again_until_it_knows` (what follows from a caller, with made-up processes and callers)

### Only this program controls sessions
Only this program, outside every hosted session, may control the runner or send the service a control request. Another program of the same user gets `hello`, and from the service also `stats`; another user gets nothing. Agents, hooks and bridges have operations of their own.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `runner.rs::Runner::handle`, `runner.rs::Runner::trusts`, `harness.rs::Harness::handle`
- Tests: partial: `runner.rs::another_program_gets_hello_only` (the runner, a foreign program), `harness.rs::no_agent_reaches_the_grant` (the service, two requests)

### Outside agents need the operator's setting
An agent outside Agent MCR has the supervisor tools only while the operator allows outside agents.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `harness.rs::Harness::supervise`
- Tests: no test

### A launch goes only to a service that knows the ladder
A client sends no launch to a harness service from before the permission ladder: such a service would drop the guard.
- Source: [agent-contract.md, The launch gate](agent-contract.md#the-launch-gate-launch_gaters)
- Code: `launch_gate.rs::admit`, `launch_gate.rs::ladder_of`
- Tests: `harness.rs::an_updated_client_sends_an_earlier_service_no_launch_at_all`, `launch_gate.rs::a_service_before_the_ladder_is_sent_no_launch_at_all`

## Typing and prompts

### Nothing is typed into the operator's line
While the operator has an unsent line, the harness types no text into that session, with no time limit. An interrupt is not held back: its key can clear the line.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [typing-holds.md, The operator's unsent line: `held` and drafts](typing-holds.md#the-operators-unsent-line-held-and-drafts)
- Code: `harness.rs::held`, `harness.rs::Harness::pump`, `harness.rs::write_refusal`, `runner.rs::Session::type_in_if`
- Tests: `harness.rs::nothing_is_typed_into_a_session_while_the_operator_has_an_unsent_line`, `runner.rs::a_views_key_is_seen_by_a_write_or_lands_after_it`

### Only its own app counts a hold clear
Only the app whose key count started a hold ends it by counting back to zero. A line placed by a cockpit click has no owner, so no count ends its hold.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [typing-holds.md, The operator's unsent line: `held` and drafts](typing-holds.md#the-operators-unsent-line-held-and-drafts)
- Code: `harness.rs::Harness::control_at`, `harness.rs::Harness::place`
- Tests: `harness.rs::a_reopened_window_keeps_real_drafts_and_can_clear_empty_input_boxes`

### Only the human answers a permission prompt
Tasks, terminal writes and interrupts are refused while a session waits at one. The exception for Codex's own reviewer below an auto-mode root is in D6.
- Source: [D6](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [auto-mode.md, Codex: approval review under a root](auto-mode.md#codex-approval-review-under-a-root-codex_reviewrs-mcr-518)
- Code: `harness.rs::Harness::tool_at`, `harness.rs::prompt_refusal`, `harness.rs::Harness::may_take_task`
- Tests: `harness.rs::input_and_interrupts_are_refused_at_a_prompt_that_opened_since`, `harness.rs::the_harness_own_mark_refuses_input_and_is_no_turn`; partial: `codex_review.rs::only_a_confirmed_reviewer_with_matching_management_policy_is_used` (when the exception holds)

### A hook decides nothing
The hook command always succeeds, never answers a request and prints nothing but one fixed line with the unread count, in Claude Code only.
- Source: [D6](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [AGENTS.md, Never](../../AGENTS.md#never)
- Code: `harness.rs::hook_bridge`, `harness.rs::hook_output`, `harness.rs::Harness::hook_answer`
- Tests: partial: `harness.rs::the_hook_prints_nothing_but_the_line`, `harness.rs::no_other_agents_hook_is_answered_with_a_number`, `harness.rs::a_service_that_does_not_answer_leaves_the_hook_silent` (what is printed, not that the command succeeds)

### Each terminal write is approved
Only a hosted Supervisor whose agent asks the operator at each call may use `terminal_write`, over MCP. It is never pre-approved.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `harness.rs::Harness::allows_terminal_write`, `harness.rs::without_terminal_write`, `agents/envelope.rs::Facts::asks_before_terminal_write`
- Tests: `harness.rs::non_claude_supervisor_cannot_use_terminal_write`, `agents.rs::only_the_harness_servers_are_pre_approved`, `harness.rs::launches_carry_the_harness_tools`

### Tasks and notices are typed as plain words
A task or a notice that the harness types into an agent passes `plain_prompt`. The text of a note, a message or a Slack post is never typed: the session reads it as data.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [runner.md, Socket callers](runner.md#socket-callers-peerrs); [tools.md, Reports and notes](tools.md#reports-and-notes)
- Code: `harness.rs::plain_prompt`, `harness.rs::Harness::deliver_awaiting`, `harness.rs::Harness::nudge`
- Tests: partial: `harness.rs::a_task_is_words_not_a_command` (the filter, not each place that types), `harness.rs::a_message_the_line_told_of_still_gets_its_typed_notice` (a message, not a note or a Slack post)

### A cockpit click places one stored line
A click places only the stored line of an action or a need that is still current, unsent. Whatever the line says, the click is not the owner's word: the operator presses Enter. A need that asks for an owner word or an irreversible choice gets no line.
- Source: [AGENTS.md, Owner-only steps](../../AGENTS.md#owner-only-steps); [cockpit.md, Clicks](cockpit.md#clicks-mcr-97)
- Code: `cockpit.rs::Cockpit::act`, `cockpit.rs::Cockpit::act_need`, `cockpit.rs::Need::guarded`, `cockpit.rs::placeable`, `harness.rs::Harness::place`
- Tests: `cockpit.rs::a_click_is_resolved_from_the_stored_action_and_checked_again`, `cockpit.rs::a_line_a_click_may_place_is_one_line_of_characters_that_are_all_seen`, `harness.rs::a_click_places_the_stored_line_unsent_and_it_counts_as_the_operators_line`, `cockpit.rs::a_click_on_a_need_places_the_line_the_service_builds_in_the_acting_session`

### A banner click acknowledges nothing by itself
While a click on a notification holds a view, no acknowledgement and no report of the operator's presence leaves it.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [banner-hold.md, The gate](banner-hold.md#the-gate)
- Code: `banner.rs::gate`
- Tests: `banner.rs::the_hold_follows_the_shared_cases`, `harness_commands.rs::every_exit_asks_the_gate`

## State and history

### What was not read is not written over
A state file that can't be read whole is kept, in place or under another name, before the service writes its own. When it can't be kept, the service writes nothing.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [harness-service.md, The state file and session ends](harness-service.md#the-state-file-and-session-ends)
- Code: `harness.rs::read_store`, `harness.rs::keep_aside`, `harness.rs::STORE_SCHEMA`
- Tests: `harness.rs::a_state_file_that_does_not_parse_is_moved_aside_and_never_written_over`, `harness.rs::a_state_file_that_cannot_be_opened_stays_in_place_and_the_run_writes_nothing`

### Nothing slow under the store's lock
With the store locked, nothing asks the tracker (only `push`) or the file system, except that `update` itself writes the state file, and nothing calls `update` again.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [sequence-numbers.md, §5 Invariants](sequence-numbers.md#5-invariants)
- Code: `harness.rs::Harness::update`, `harness_seq.rs::no_guard`
- Tests: partial: `harness_seq.rs::publication_comes_before_the_wake_and_nothing_runs_under_the_guard` (only the places that ask the test flag)

### A published sequence state is a written one
A session's sequence state and number are shown only after the state file was written. The live state beside them can be ahead: `available` is then false.
- Source: [sequence-numbers.md, §5 Invariants](sequence-numbers.md#5-invariants)
- Code: `harness.rs::Harness::write`, `harness_seq.rs::Store::project`, `harness_seq.rs::Store::seq_view`
- Tests: `harness_seq.rs::the_views_show_only_what_was_written`, `harness_seq.rs::publication_comes_before_the_wake_and_nothing_runs_under_the_guard`

### Sequence numbers decide nothing
The service decides as it would without the numbers. They only tell a reader what happened.
- Source: [sequence-numbers.md, §5 Invariants](sequence-numbers.md#5-invariants)
- Code: `harness.rs::Harness::update`, `harness_seq.rs::Store::seq_view`
- Tests: partial: `harness_baseline.rs::i1_decisions_and_writes_equal_the_integration_base` (the steps of one recorded trace)

### A command line stays in memory
What an agent asks to run never goes into a store, message, report or log. A mark that may hold it is `unsaved`.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [harness-service.md, Hooks and state](harness-service.md#hooks-and-state)
- Code: `harness.rs::saved`, `harness.rs::UNSAVED_PROMPT`
- Tests: partial: `harness.rs::what_an_agent_asks_to_run_is_not_written_to_disk` (the state folder and stored messages, not a report)

## Secrets, grants and the network

### Tokens live in the vault only
A token is never in a state file, status, tool result, log, or a session's configuration or environment. Memory's tokens go to the address the vault holds, Slack's to a fixed host.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [memory.md, Tokens and where they go](memory.md#tokens-and-where-they-go); [D14](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [D16](../AGENT_HARNESS_DESIGN.md#decisions) (proposed); [D17](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `vault.rs::Vault`, `memory.rs::Meta`, `slack.rs::Https::call`
- Tests: partial: `memory.rs::a_sign_in_ends_with_the_tokens_in_the_vault_and_nowhere_else`, `memory.rs::a_rewritten_state_file_does_not_say_where_the_refresh_token_goes`, `slack.rs::off_means_off_and_the_state_survives_a_restart`, `slack.rs::a_rate_limited_catch_up_is_shown_in_the_status_and_tried_again` (for Slack, the state file and the status)

### A vault that can't be read is not an empty one
Only the store's own "not found" means that a token is missing. A locked or silent store signs nobody out. Only the app unlocks it, on the person's action; the service never does.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [memory.md, Keeping the sign-in](memory.md#keeping-the-sign-in); [slack.md, A vault that can't be read](slack.md#a-vault-that-cant-be-read); [D17](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `vault.rs::Unavailable`, `vault.rs::unlock`
- Tests: partial: `vault.rs::only_the_stores_own_not_found_means_that_a_secret_is_missing` (how macOS's and Windows's answers are read, not who unlocks)

### Only the app changes Slack and memory
Only the app's control requests connect, disconnect or switch memory, change a Slack policy or decide on a post. No agent or supervisor tool does. A policy, or the operator's button in Slack, can also approve a post.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [memory.md, On, off and who may change it](memory.md#on-off-and-who-may-change-it); [slack.md, Rules that must hold](slack.md#rules-that-must-hold); [D14](../AGENT_HARNESS_DESIGN.md#decisions) (signed)
- Code: `harness.rs::Harness::handle`, `harness.rs::Harness::control_at`, `slack.rs::Slack::on_action`
- Tests: partial: `harness.rs::no_agent_reaches_the_grant` (the gate before all control requests, tried with two others)

### Slack: listed senders, approved posts
A Slack message reaches a session only from a sender on that channel's list, once, as inbox data. A post goes out only when approved, at most once.
- Source: [D14](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [slack.md, Rules that must hold](slack.md#rules-that-must-hold)
- Code: `slack.rs::Slack::route`, `slack.rs::Slack::destination`, `slack.rs::Slack::send`
- Tests: `slack.rs::only_allowed_senders_reach_the_routed_session_and_only_once`, `slack.rs::text_of_people_off_the_list_reaches_no_agent`, `slack.rs::a_post_waits_for_the_operator_and_is_sent_once`, `slack.rs::an_unanswered_send_is_looked_up_never_repeated`

### The memory server is called `mcr-memory`
While memory is on, a launch registers it under that name, never as `memory`. A Local unit run and an agent that takes no memory server get none.
- Source: [memory.md, On, off and who may change it](memory.md#on-off-and-who-may-change-it); [D16](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `memory.rs::SERVER`, `harness.rs::Harness::launch_with`, `agents/envelope.rs::Facts::takes_memory`
- Tests: `agents.rs::shared_memory_is_told_and_own_notes_are_off_only_with_the_server`; partial: `harness.rs::a_launch_has_the_memory_server_only_while_memory_is_on` (Claude Code and Codex)

### The app reads only what the person opened
A path is granted only from Rust on the person's action. The page can't grant one.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [backend.md, The allowlist](backend.md#the-allowlist-access-accessstate)
- Code: `main.rs::AccessState::grant`, `main.rs::AccessState::check`
- Tests: partial: `main.rs::access_list_limits_reads_to_opened_folders_and_files`, `main.rs::symlinks_in_opened_folders_are_followed_to_documents_only` (the check against a grant, not who grants)

### Transcripts have a grant of their own
The Sessions commands read transcripts only while the person's `session_workspace` grant holds. The grant opens no document; a Markdown file the person opens from there is granted alone.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [sessions-workspace.md, Access](sessions-workspace.md#access)
- Code: `session_commands.rs::allowed`, `harness.rs::has_session_workspace`
- Tests: partial: `harness.rs::session_workspace_permission_gates_resumable_titles` (how the service reads the grant)

### An endpoint gets none of the person's credentials
A session on an inference endpoint starts in a home of its own with a listed environment. It is refused where its agent finds a configuration above the folder that could add a credential.
- Source: [inference.md, The guarantee: transport and the starting environment](inference.md#the-guarantee-transport-and-the-starting-environment-owner-10-dec-2026)
- Code: `harness.rs::endpoint_home`, `agents.rs::exec_words`, `agents.rs::Adapter::endpoint_refusal`
- Tests: `agents.rs::no_endpoint_launch_carries_a_credential`, `agents.rs::an_endpoint_session_gets_the_allowlist_and_its_own_home_only`; partial: `agents.rs::a_claude_endpoint_launch_is_refused_while_a_folder_above_holds_mcp_servers_or_agents`, `agents.rs::a_codex_endpoint_launch_is_refused_while_its_project_layers_hold_a_codex_folder`, `agents/plugins/opencode.rs::an_endpoint_launch_is_refused_while_a_folder_above_the_session_holds_opencode_config` (each refusal, not that a launch asks for it)

### The app makes few network requests
The app itself uses the network only to look for its update through Homebrew, to show images the user allowed and to fetch a Work unit's base. An update is installed only on the person's click. Slack and memory are the service's.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [D3a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [backend.md, Files and links](backend.md#files-and-links)
- Code: `update.rs::check`, `git/fetch.rs::fetch_branch`
- Tests: partial: `packages/reader/src/markdown.test.ts::does not load remote images until allowed` (images)

## Agents, roles and delivery

### Shared code asks the adapter
Shared code asks `adapter(profile)` and never compares agent names. What it decides by is a fact in the agent's envelope.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [agent-contract.md, The envelope](agent-contract.md#the-envelope-mcr-404-mcr-405)
- Code: `agents.rs::adapter`, `agents/envelope.rs::conform`
- Tests: partial: `agents/envelope.rs::every_adapter_meets_the_contract_but_for_its_known_gaps`, `agents/envelope.rs::what_was_asked_by_name_is_a_fact_of_the_envelope` (the envelopes; no test looks for a name compared elsewhere)

### No profile skips the operator's prompts
Permissions are rungs of one ladder. A word that bypasses the prompts is never a rung, and no profile gets Auto; only an auto-mode root gives it.
- Source: [D7](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [agent-contract.md, The permission ladder](agent-contract.md#the-permission-ladder-mcr-407-d7)
- Code: `agents/envelope.rs::Rung`, `agents/envelope.rs::NEVER`, `agents.rs::Launch::root_promotes`, `profiles.rs::check`
- Tests: partial: `agents/envelope.rs::every_agent_has_the_ladder_and_no_bypass_word`, `profiles.rs::check_refuses_auto_and_every_bypass_word_for_every_adapter` (words and profiles, not that only a root gives Auto)

### Every launch carries the guard
Every launch, a bare one too, tells the agent's own permission system to keep Agent MCR's config folder unchanged, as far as that agent can express it. It is a guard, not a wall: the source names what gets past it.
- Source: [D7](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [agent-contract.md, The config folder's guard](agent-contract.md#the-config-folders-guard)
- Code: `agents.rs::config_guard`, `agents.rs::command_line`
- Tests: `agents.rs::every_bare_launch_carries_its_guard`, `agents.rs::role_sessions_are_kept_out_of_the_config_folder`, `agents/golden.rs::golden_record_of_every_adapter_is_unchanged`

### Only the operator changes roots and roles
No agent or supervisor tool writes `auto-mode.json` or `roles.yaml`. The operator does, by hand or in Settings.
- Source: [AGENTS.md, Owner-only steps](../../AGENTS.md#owner-only-steps); [auto-roots.md, Settings → Auto mode](auto-roots.md#settings--auto-mode); [profiles.md, Agent profiles](profiles.md#agent-profiles); [D18](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `auto_roots.rs::main_window`, `auto_roots/add.rs::add`, `roles.rs::save`
- Tests: partial: `auto_roots.rs::only_the_main_window_reaches_the_roots`, `auto_roots.rs::only_the_apps_commands_reach_the_write`, `auto_roots/add.rs::a_no_writes_nothing` (the roots, not the roles)

### Owner words stay the owner's
A role may add owner words and can't remove one. The exception is a lead whose profile delivers: merge and push are not on its list. It never forces a push. The denies for the others are best-effort.
- Source: [AGENTS.md, Owner-only steps](../../AGENTS.md#owner-only-steps); [agent-contract.md, Delivery denies below a lead](agent-contract.md#delivery-denies-below-a-lead-mcr-136); [profiles.md, A lead that delivers](profiles.md#a-lead-that-delivers-mcr-136)
- Code: `profiles.rs::AgentProfile::owner_words`, `profiles.rs::NO_DELIVERY_DENIES`, `profiles.rs::FORCE_PUSH_DENIES`
- Tests: `profiles.rs::owner_words_are_the_shared_list_plus_additions_and_never_less`, `profiles.rs::the_lead_built_ins_deliver_and_the_others_are_unchanged`, `profiles.rs::delivery_is_for_the_lead_role_only`, `profiles.rs::who_does_not_deliver_is_denied_the_other_spellings_and_still_reads`

### An executor is no wider than its creator
An executor of a session that has a profile and is not the root Supervisor gets no more than that profile allows, and never delivers. A lead that the root creates itself keeps its delivery.
- Source: [profiles.md, An executor is never wider than its creator](profiles.md#an-executor-is-never-wider-than-its-creator-lower_of)
- Code: `harness.rs::Harness::executor_create`, `profiles.rs::lower_of`, `profiles.rs::below`
- Tests: `profiles.rs::an_executor_is_lowered_to_its_creators_profile`, `profiles.rs::lowering_compares_rungs_across_adapters`, `profiles.rs::an_executor_below_a_lead_never_delivers`, `harness.rs::an_executor_never_delivers_whoever_starts_it`

### A Local unit run delivers nothing
A Local run needs no opt-in and no approved charter. It has no remote, and none of its members may push or merge.
- Source: [units.md, Consent](units.md#consent)
- Code: `harness/unit_runtime.rs::limited`, `harness/unit_runtime.rs::Harness::check_units_on`
- Tests: `harness/unit_runtime.rs::local_run_without_memory_reviews_a_commit_and_never_grants_delivery`

### A Work unit run needs its own approval
A Work run needs the person's opt-in for exactly this repository, remote, base, build and CI, and an approved charter. Only its lead delivers. The consent to background units is another question and gives neither.
- Source: [units.md, Consent](units.md#consent)
- Code: `harness/unit_runtime.rs::covers`, `harness/unit_runtime.rs::Book::reserve_for`, `harness/unit_runtime.rs::Harness::unit_launch`, `harness/unit_runtime.rs::limited`
- Tests: `harness/unit_runtime.rs::a_consent_outlives_memory_and_the_service_and_ends_with_what_it_was_given_for`, `harness/unit_runtime.rs::approval_depends_on_remote_binding_revision_roles_and_skills`, `harness/unit_runtime.rs::one_confirmation_gives_the_approval_with_the_start_or_neither`

## Programs and plugins

### A repository's configuration starts no program
The harness and the Changes pane run Git only through `git.rs`, which keeps a repository's configuration from starting a program. The fetch of a Work unit's base starts the operator's own helpers, but reads no configuration of the repository. The two unconfined calls and Windows are known limits.
- Source: [supervisors.md, The Git runner](supervisors.md#the-git-runner-gitrs-mcr-194-mcr-204-mcr-243)
- Code: `git.rs::confine`, `git.rs::capture_git`, `git.rs::trusted_git`, `git/fetch.rs::fetch_branch`
- Tests: partial: `git.rs::the_runners_git_starts_no_program_except_to_remove_a_worktree`, `git.rs::no_git_starts_with_optional_locks_on`, `git.rs::a_git_the_user_can_replace_never_runs`, `git.rs::a_hook_registered_after_the_guard_looked_does_not_run`, `changes.rs::the_pane_calls_only_subcommands_the_runner_guards` (the runner; none looks for a Git started elsewhere)

### An external plugin runs only as approved
The page gets the code of a plugin in the plugins folder only when the approved digest matches the bytes read. The person approves it, or trusts a linked source in a native dialog: then what the service's build of it wrote is approved.
- Source: [runtime-plugins.md, Consent](runtime-plugins.md#consent); [shipped-plugins.md, Plugins Shipped with the App](shipped-plugins.md#plugins-shipped-with-the-app-mcr-686)
- Code: `ui_plugins.rs::approve`, `ui_plugins.rs::read_for_page`, `ui_plugins.rs::trust`, `ui_plugins.rs::publish_trusted`
- Tests: `ui_plugins.rs::no_code_leaves_before_the_feature_is_on_and_the_person_approved`, `ui_plugins.rs::a_change_to_any_file_takes_the_code_back_until_it_is_approved_again`, `ui_plugins.rs::a_source_is_trusted_only_by_the_persons_answer_to_a_question_that_names_it`, `ui_plugins.rs::what_a_trusted_build_wrote_is_approved_and_other_files_wait`

### A shipped plugin needs no approval
A plugin that is part of the app runs once it is switched on. An approved external copy with its id runs in its place; an unapproved one gets nothing.
- Source: [shipped-plugins.md, Plugins Shipped with the App](shipped-plugins.md#plugins-shipped-with-the-app-mcr-686)
- Code: `src/plugins/shipped.ts::SHIPPED_PLUGINS`, `src/plugins/runtime.ts::RuntimePluginManager`
- Tests: `src/plugins/shipped.test.tsx::runs once it is switched on, with no feature, no approval and nothing in the folder, and leaves nothing running when it is off again`, `src/plugins/shipped.test.tsx::gives way to an approved copy without being loaded first, under the one switch`, `src/plugins/shipped.test.tsx::gives an unapproved copy with its id nothing, and loses nothing to it`

## App and tests

### A feature flag offers, it does not allow
A flag that is on gives no permission: the service's own checks and native confirmations stay.
- Source: [features.md, Offers, not allows](features.md#offers-not-allows)
- Code: `features.rs::on`, `features.rs::resolve`
- Tests: partial: `ui_plugins.rs::no_code_leaves_before_the_feature_is_on_and_the_person_approved` (runtime plugins)

### Markdown renders no raw HTML
Shared Markdown runs with `html: false`, and a custom renderer rule escapes what it emits.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [frontend.md, Shared packages](frontend.md#shared-packages-packages)
- Code: `packages/reader/src/markdown.ts::md`, `packages/reader/src/markdown.ts::escapeHtml`
- Tests: partial: `packages/reader/src/markdown.test.ts::escapes raw HTML`, `packages/reader/src/markdown.test.ts::neutralizes script links`, `packages/reader/src/markdown.test.ts::keeps code and diagram sources as text` (not the heading, link and image rules)

### Tests stay off the network
No automated test listens on or connects over TCP or UDP, and every Unix socket of a test is below `ipc::test_socket_dir`.
- Source: [AGENTS.md, Tests](../../AGENTS.md#tests)
- Code: `ipc.rs::test_socket_dir`
- Tests: partial: `memory.rs::no_test_listens_or_connects_over_tcp` (TCP and UDP names in the test code, not the place of Unix sockets)
