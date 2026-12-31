# Rules that cross modules

The rules that more than one module must keep, each with its source, the code that enforces it and the tests that prove it ([MCR-861](https://teob.atlassian.net/browse/MCR-861)). **The linked source governs when the two disagree.** The reasons and the details are there, not here.

- `Source`: the document that sets the rule. A decision has its status: signed, or proposed and awaiting the owner's signature. A proposed one can be built.
- `Code`: `file::symbol` or `file::Type::member`; `file::self::symbol` where a type has a member of that name too. A Rust file is given from `src-tauri/src/`, any other file from the repository's root.
- `Tests`: tests that fail when the rule is broken. "Partial" says what they cover or miss; "no test" means that none was found.

A rule of one module stays in that module's file. Keep the form: one line of text, then one line for each part, and code marks in `Code` and `Tests` for references only. `src/architectureDocs.test.ts` fails on another form, and when a link, a symbol or a test named here is gone. It can't tell whether a test still proves its rule: check that when you change either.

## Processes and callers

### Agents outlive the app
The runner, a process of its own, owns the agents' terminals. The app quits without stopping it.
- Source: [D1](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, What it does](runner.md#what-it-does)
- Code: `runner.rs::serve`, `runner.rs::ensure_unit`
- Tests: partial: `runner.rs::spawn_attach_type_replay_and_exit` (hosting and replay, not a process of its own nor the app quitting)

### One gate for the background units
Asking launchd about the units, writing or removing their files and starting them goes through `may_manage`, which refuses a test build and any folder but the app's own. `stop_unit` ends the process that answers on the socket without that gate.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [runner.md, The unit and its gate](runner.md#the-unit-and-its-gate)
- Code: `runner.rs::may_manage`, `runner.rs::own_folder`, `runner.rs::stop_unit`
- Tests: partial: `runner.rs::another_folder_or_a_test_never_touches_the_background_units` (in a test build, which is refused for any folder), `upgrade.rs::another_copys_service_is_never_stopped` (the decision, from given facts)

### No unit without the person's consent
The app starts a background unit only after the person consents in a native dialog. With no readable consent file, an installed runner file in the app's own folder counts as consent, recorded without a dialog.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [consent.md, Consent](consent.md#consent)
- Code: `runner.rs::decision`, `runner.rs::ensure_unit_by`, `harness_commands.rs::harness_background_allow`
- Tests: partial: `runner.rs::units_start_only_after_the_person_allowed_them` (the decision and a refused start, not a real start nor who sets the consent)

### The runner's protocol only grows
A change of `PROTOCOL` must be additive: the app accepts a runner of its own protocol version or of the one before.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [runner.md, The protocol](runner.md#the-protocol)
- Code: `runner.rs::PROTOCOL`, `runner.rs::protocol_fits`, `runner.rs::check_protocol`
- Tests: no test

### The kernel says who calls
The runner and the service take the calling process from the kernel's record of the socket, not from an id in the request. The service finds the caller's session by that process's ancestry.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [D13](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `peer.rs::Peer`, `harness.rs::Harness::who_among`
- Tests: partial: `peer.rs::a_connection_from_this_process_is_recognised`, `peer.rs::walk_ancestry_distinguishes_found_outside_and_unknown`, `harness.rs::a_bridge_asks_who_again_until_it_knows` (this process as the caller, and what follows from made-up ones)

### Only this program controls sessions
The runner takes requests other than `hello`, and the service its control requests other than `hello` and `stats`, only from this program outside a hosted session. Hooks and the tools' bridges have checks of their own.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `runner.rs::Runner::handle`, `runner.rs::Runner::trusts`, `harness.rs::Harness::handle`
- Tests: partial: `runner.rs::another_program_gets_hello_only` (the runner, a foreign program only), `harness.rs::no_agent_reaches_the_grant` (the service, two requests)

### Outside agents need the operator's setting
The service gives an agent outside Agent MCR the supervisor tools only while the operator's setting for outside agents is on.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `harness.rs::Harness::supervise`
- Tests: partial: `harness.rs::a_supervisor_resume_reaches_create_on_a_service_of_this_build` (they work while it is on, not the refusal while it is off)

### A launch goes only to a service that knows the ladder
A client of this build sends no request that can start a session (`launch_of`) to a service whose `hello` does not name the permission ladder. A runner restart is not gated.
- Source: [agent-contract.md, The launch gate](agent-contract.md#the-launch-gate-launch_gaters)
- Code: `launch_gate.rs::admit`, `launch_gate.rs::launch_of`, `launch_gate.rs::ladder_of`
- Tests: `harness.rs::an_updated_client_sends_an_earlier_service_no_launch_at_all`, `launch_gate.rs::a_service_before_the_ladder_is_sent_no_launch_at_all`

## Typing and prompts

### Nothing is typed into a recorded draft
The harness types no task, notice, terminal write or cockpit line into a session while the service has a draft of the operator recorded there, with no time limit. A key that was not reported yet holds typing for a short quiet period only. An interrupt is not held.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [typing-holds.md, The operator's unsent line: `held` and drafts](typing-holds.md#the-operators-unsent-line-held-and-drafts)
- Code: `harness.rs::held`, `harness.rs::Harness::keys_so_far`, `harness.rs::write_refusal`, `runner.rs::Session::type_in_if`
- Tests: `harness.rs::nothing_is_typed_into_a_session_while_the_operator_has_an_unsent_line`, `harness.rs::a_click_places_the_stored_line_unsent_and_it_counts_as_the_operators_line`; partial: `runner.rs::a_views_key_is_seen_by_a_write_or_lands_after_it` (a key against a write, not the quiet period)

### Only its own app counts a hold clear
A key count of zero ends only a hold that the same app's count started. A line placed by a cockpit click has no owner, so no count ends its hold. The operator's Enter or an empty box read on screen can end either.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [typing-holds.md, The operator's unsent line: `held` and drafts](typing-holds.md#the-operators-unsent-line-held-and-drafts)
- Code: `harness.rs::Harness::control_at`, `harness.rs::Harness::place`
- Tests: partial: `harness.rs::a_reopened_window_keeps_real_drafts_and_can_clear_empty_input_boxes`, `harness.rs::a_placed_decision_stays_held_after_a_key_is_typed_and_deleted` (the counts, not each other way a hold ends)

### The harness answers no known permission prompt
Tasks, terminal writes and interrupts are refused while the service has a permission mark on the session. A prompt it has not seen is not covered. D6 has an exception for Codex's own reviewer.
- Source: [D6](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [auto-mode.md, Codex: approval review under a root](auto-mode.md#codex-approval-review-under-a-root-codex_reviewrs-mcr-518)
- Code: `harness.rs::Harness::tool_at`, `harness.rs::prompt_refusal`, `harness.rs::Harness::may_take_task`
- Tests: `harness.rs::input_and_interrupts_are_refused_at_a_prompt_that_opened_since`, `harness.rs::a_claimed_task_is_not_typed_into_a_prompt_that_opened_since`, `harness.rs::the_harness_own_mark_refuses_input_and_is_no_turn`; partial: `codex_review.rs::only_a_confirmed_reviewer_with_matching_management_policy_is_used` (when the exception holds)

### A hook decides nothing
The hook command reports success whatever the service answers. It prints nothing but one fixed line with the unread count, after a tool call in Claude Code.
- Source: [D6](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [AGENTS.md, Never](../../AGENTS.md#never)
- Code: `harness.rs::hook_bridge`, `harness.rs::hook_output`, `harness.rs::Harness::hook_answer`
- Tests: partial: `harness.rs::the_hook_prints_nothing_but_the_line`, `harness.rs::no_other_agents_hook_is_answered_with_a_number`, `harness.rs::a_service_that_does_not_answer_leaves_the_hook_silent` (what is printed, not that the command succeeds)

### Each terminal write is approved
The service takes `terminal_write` only over MCP, from a hosted Supervisor whose agent's envelope says that it asks the operator at each call. The harness does not put it on the list of pre-approved tools.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `harness.rs::Harness::allows_terminal_write`, `harness.rs::without_terminal_write`, `agents/envelope.rs::Facts::asks_before_terminal_write`
- Tests: partial: `harness.rs::non_claude_supervisor_cannot_use_terminal_write`, `agents.rs::only_the_harness_servers_are_pre_approved` (the decision, not that a call asks for it)

### Tasks and notices are typed as plain words
A task or an inbox notice that the harness types into an agent passes `plain_prompt`. A notice holds no text of the message, note or Slack post: the session reads that with a tool.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [runner.md, Socket callers](runner.md#socket-callers-peerrs); [tools.md, Reports and notes](tools.md#reports-and-notes)
- Code: `harness.rs::plain_prompt`, `harness.rs::Harness::deliver_awaiting`, `harness.rs::Harness::nudge`
- Tests: partial: `harness.rs::a_task_is_words_not_a_command` (the filter, not each place that types), `harness.rs::a_message_the_line_told_of_still_gets_its_typed_notice` (a message, not a note or a Slack post)

### A cockpit click places one stored line
A click places the stored line of an action or a need that is still current, without Enter: the operator sends it. A need that asks for an owner word or an irreversible choice places no answer. Asking about such a need can still place a line.
- Source: [AGENTS.md, Owner-only steps](../../AGENTS.md#owner-only-steps); [cockpit.md, Clicks](cockpit.md#clicks-mcr-97)
- Code: `cockpit.rs::Cockpit::act`, `cockpit.rs::Cockpit::act_need`, `cockpit.rs::Need::guarded`, `cockpit.rs::placeable`, `harness.rs::Harness::place`
- Tests: `cockpit.rs::a_click_is_resolved_from_the_stored_action_and_checked_again`, `cockpit.rs::a_line_a_click_may_place_is_one_line_of_characters_that_are_all_seen`, `harness.rs::a_click_places_the_stored_line_unsent_and_it_counts_as_the_operators_line`, `cockpit.rs::a_click_on_a_need_places_the_line_the_service_builds_in_the_acting_session`

### A banner click acknowledges nothing by itself
After a click on a notification the app's gate refuses acknowledgements until the operator types or clicks, and a terminal's report of their presence until the hold ends.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [banner-hold.md, The gate](banner-hold.md#the-gate)
- Code: `banner.rs::gate`
- Tests: partial: `banner.rs::the_hold_follows_the_shared_cases` (the hold's decisions), `harness_commands.rs::every_exit_asks_the_gate` (the callers ask); not the gate between

## State and history

### An unread state file is not written over
When the state file can't be opened or parsed, or `read_store` reports a part as lost, the file is kept, in place or under another name, before the service writes it again. When it can't be kept, that run doesn't write it. An old notice that can't be read is dropped without this.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [harness-service.md, The state file and session ends](harness-service.md#the-state-file-and-session-ends)
- Code: `harness.rs::read_store`, `harness.rs::keep_aside`, `harness.rs::STORE_SCHEMA`
- Tests: `harness.rs::a_state_file_that_does_not_parse_is_moved_aside_and_never_written_over`, `harness.rs::a_state_file_that_cannot_be_opened_stays_in_place_and_the_run_writes_nothing`, `harness.rs::one_bad_entry_or_part_costs_itself_and_the_file_is_kept_first`, `harness.rs::a_file_that_cannot_be_kept_aside_is_never_written_over`

### Nothing slow under the store's lock
Code that holds the store's lock must not ask the tracker (except `push`) or the file system, nor call `update`. The exception: writing the state file.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [sequence-numbers.md, §5 Invariants](sequence-numbers.md#5-invariants)
- Code: `harness.rs::Harness::update`, `harness_seq.rs::no_guard`
- Tests: partial: `harness_seq.rs::publication_comes_before_the_wake_and_nothing_runs_under_the_guard` (only the calls that check for the lock in a test)

### A published sequence state is a written one
`Store::seq_view` shows a session's sequence state and number from the last written projection. The live state beside it can be ahead: `available` is then false. Tracker facts are not covered: they are pushed before the write.
- Source: [sequence-numbers.md, §5 Invariants](sequence-numbers.md#5-invariants)
- Code: `harness.rs::Harness::write`, `harness_seq.rs::Store::project`, `harness_seq.rs::Store::seq_view`
- Tests: `harness_seq.rs::the_views_show_only_what_was_written`

### A command line is not saved
The saved state has a fixed line in place of the text of a permission mark flagged `unsaved`, and of a plan. Code that sets a mark with what an agent asked to run must flag it.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [harness-service.md, Hooks and state](harness-service.md#hooks-and-state)
- Code: `harness.rs::saved`, `harness.rs::UNSAVED_PROMPT`
- Tests: partial: `harness.rs::what_an_agent_asks_to_run_is_not_written_to_disk` (four ways a prompt is seen; not a report or a log)

## Secrets, grants and the network

### Tokens live in the vault only
Memory's and Slack's tokens are kept in the vault. They must not be in a state file, status, tool result, log, or a session's configuration or environment. Memory's go to the address the vault holds, Slack's to a fixed host.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [memory.md, Tokens and where they go](memory.md#tokens-and-where-they-go); [D14](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [D16](../AGENT_HARNESS_DESIGN.md#decisions) (proposed); [D17](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `vault.rs::Vault`, `memory.rs::Meta`, `slack.rs::Https::call`
- Tests: partial: `memory.rs::a_sign_in_ends_with_the_tokens_in_the_vault_and_nowhere_else`, `memory.rs::a_rewritten_state_file_does_not_say_where_the_refresh_token_goes`, `slack.rs::off_means_off_and_the_state_survives_a_restart` (for Slack, the state file and the status; no log)

### A vault that can't be read is not an empty one
Only the store's own "not found" counts as a missing token: a locked or silent store is no sign-out. The app's commands unlock the vault, not the service.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [memory.md, Keeping the sign-in](memory.md#keeping-the-sign-in); [slack.md, A vault that can't be read](slack.md#a-vault-that-cant-be-read); [D17](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `vault.rs::Unavailable`, `vault.rs::unlock`
- Tests: partial: `vault.rs::only_the_stores_own_not_found_means_that_a_secret_is_missing` (macOS's and Windows's answers, not Linux's, nor who unlocks)

### Only the app changes Slack and memory
Connecting or switching memory, changing a Slack policy and deciding on a post in the app are control requests, which the service takes only from this program. No agent or supervisor tool offers them. While approval in Slack is on, the operator's buttons there approve or deny a post too.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [memory.md, On, off and who may change it](memory.md#on-off-and-who-may-change-it); [slack.md, Rules that must hold](slack.md#rules-that-must-hold); [D14](../AGENT_HARNESS_DESIGN.md#decisions) (signed)
- Code: `harness.rs::Harness::handle`, `harness.rs::Harness::control_at`, `slack.rs::Slack::on_action`
- Tests: partial: `harness.rs::no_agent_reaches_the_grant` (the gate before all control requests, tried with two others)

### Slack: listed senders, approved posts
A Slack message reaches a session only from a sender on that channel's list, once, as inbox data. A post goes out only when the operator or its channel's policy approved it, and is accepted at most once. A rate-limited one is sent again later; an uncertain outcome is only looked up.
- Source: [D14](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [slack.md, Rules that must hold](slack.md#rules-that-must-hold)
- Code: `slack.rs::Slack::route`, `slack.rs::Slack::destination`, `slack.rs::Slack::send`
- Tests: `slack.rs::only_allowed_senders_reach_the_routed_session_and_only_once`, `slack.rs::text_of_people_off_the_list_reaches_no_agent`, `slack.rs::a_post_waits_for_the_operator_and_is_sent_once`, `slack.rs::an_unanswered_send_is_looked_up_never_repeated`

### The memory server is called `mcr-memory`
While memory is on, the harness registers the memory server under that name for an agent that takes one. A Local unit run gets none.
- Source: [memory.md, On, off and who may change it](memory.md#on-off-and-who-may-change-it); [D16](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `memory.rs::SERVER`, `harness.rs::Harness::launch_with`, `agents/envelope.rs::Facts::takes_memory`
- Tests: partial: `harness.rs::a_launch_has_the_memory_server_only_while_memory_is_on`, `harness.rs::launches_carry_the_harness_tools` (the name, for Claude Code and Codex; no test fails when a Local run gets the server)

### The page grants no path
A path gets on the app's access list from Rust in three ways: the folder picker, a linked file confirmed in a native dialog, and a Markdown memory that the person opened. The page can't add a path of its choice.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [backend.md, The allowlist](backend.md#the-allowlist-access-accessstate)
- Code: `main.rs::AccessState::grant`, `main.rs::pick_directory`, `main.rs::follow_local_link`, `session_commands.rs::read_session_memory`
- Tests: partial: `main.rs::access_list_limits_reads_to_opened_folders_and_files`, `main.rs::symlinks_in_opened_folders_are_followed_to_documents_only` (the check against the list, not who adds to it)

### Transcripts have a grant of their own
The Sessions commands check the person's `session_workspace` grant when they start; one that is under way goes on after a revoke. A session's memory needs a second grant, which `read_session_memory` checks again after the read.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [sessions-workspace.md, Access](sessions-workspace.md#access)
- Code: `session_commands.rs::allowed`, `session_commands.rs::memory_allowed`, `session_commands.rs::read_session_memory`, `harness.rs::has_session_workspace`
- Tests: partial: `harness.rs::session_workspace_permission_gates_resumable_titles` (how the service reads the grant, not the commands)

### An endpoint session starts without the person's credentials
A session on an inference endpoint starts with a listed environment and a configuration home per agent and endpoint, which such sessions share. This covers the transport and the starting environment: `HOME` stays the person's, so a command can still read their files.
- Source: [inference.md, The guarantee: transport and the starting environment](inference.md#the-guarantee-transport-and-the-starting-environment-owner-10-dec-2026)
- Code: `harness.rs::endpoint_home`, `agents.rs::exec_words`
- Tests: partial: `agents.rs::no_endpoint_launch_carries_a_credential`, `agents.rs::an_endpoint_session_gets_the_allowlist_and_its_own_home_only` (with a given home, not which one)

## Agents, roles and delivery

### New shared code asks the adapter
New shared code asks `adapter(profile)` and decides by a fact of the agent's envelope, not by its name. Some comparisons by id remain in `harness.rs`, such as `is_claude`, `composer_ready` and `apply_hook`.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [agent-contract.md, The envelope](agent-contract.md#the-envelope-mcr-404-mcr-405)
- Code: `agents.rs::adapter`, `agents/envelope.rs::conform`
- Tests: partial: `agents/envelope.rs::every_adapter_meets_the_contract_but_for_its_known_gaps`, `agents/envelope.rs::what_was_asked_by_name_is_a_fact_of_the_envelope` (the envelopes; no test looks for a name compared elsewhere)

### No profile skips the operator's prompts
A profile names a rung of one permission ladder. Auto and the listed words that skip the operator's prompts are refused in it; an auto-mode root can raise a launch to Auto.
- Source: [D7](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [agent-contract.md, The permission ladder](agent-contract.md#the-permission-ladder-mcr-407-d7)
- Code: `agents/envelope.rs::Rung`, `agents/envelope.rs::NEVER`, `agents.rs::Launch::root_promotes`, `profiles.rs::self::check`
- Tests: partial: `agents/envelope.rs::every_agent_has_the_ladder_and_no_bypass_word`, `profiles.rs::check_refuses_auto_and_every_bypass_word_for_every_adapter` (words and profiles, not the root)

### A launch carries the config guard
The harness starts an agent, also without a profile, with a guard for Agent MCR's config folder in the form its adapter has. It is no wall: a shell command can get past it, and Windows gets no path rule.
- Source: [D7](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [agent-contract.md, The config folder's guard](agent-contract.md#the-config-folders-guard)
- Code: `agents.rs::config_guard`, `agents.rs::self::command_line`
- Tests: partial: `agents.rs::every_bare_launch_carries_its_guard`, `agents.rs::role_sessions_are_kept_out_of_the_config_folder` (the settings, not what an agent does with them)

### Only the operator changes roots and roles
No agent or supervisor tool of the harness writes `auto-mode.json` or `roles.yaml`. The app writes them from Settings; it adds a root only from the main window and after a native question.
- Source: [AGENTS.md, Owner-only steps](../../AGENTS.md#owner-only-steps); [auto-roots.md, Settings → Auto mode](auto-roots.md#settings--auto-mode); [profiles.md, Agent profiles](profiles.md#agent-profiles); [D18](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `auto_roots.rs::main_window`, `auto_roots/add.rs::add`, `roles.rs::save`
- Tests: partial: `auto_roots.rs::only_the_main_window_reaches_the_roots`, `auto_roots.rs::only_the_apps_commands_reach_the_write`, `auto_roots/add.rs::a_no_writes_nothing` (the roots, not the roles)

### Owner words come from one list
A profile's owner words are the shared list plus its own additions. A lead whose profile delivers has no push or merge on it, unless the profile adds them. That it never forces a push is its contract: the denies are best-effort, and Codex takes none.
- Source: [AGENTS.md, Owner-only steps](../../AGENTS.md#owner-only-steps); [agent-contract.md, Delivery denies below a lead](agent-contract.md#delivery-denies-below-a-lead-mcr-136); [profiles.md, A lead that delivers](profiles.md#a-lead-that-delivers-mcr-136)
- Code: `profiles.rs::AgentProfile::owner_words`, `profiles.rs::NO_DELIVERY_DENIES`, `profiles.rs::FORCE_PUSH_DENIES`
- Tests: partial: `profiles.rs::owner_words_are_the_shared_list_plus_additions_and_never_less`, `profiles.rs::the_lead_built_ins_deliver_and_the_others_are_unchanged`, `profiles.rs::who_does_not_deliver_is_denied_the_other_spellings_and_still_reads` (the words and the deny lists; none shows that an agent can't force a push)

### An executor is lowered to its creator
An executor of a session that has a profile and is not the root Supervisor is lowered to what that profile allows, and does not deliver. If Codex can't take deny rules, a general note says so and the executor still starts.
- Source: [profiles.md, An executor is never wider than its creator](profiles.md#an-executor-is-never-wider-than-its-creator-lower_of)
- Code: `harness.rs::Harness::executor_create`, `profiles.rs::lower_of`, `profiles.rs::below`
- Tests: `profiles.rs::an_executor_is_lowered_to_its_creators_profile`, `profiles.rs::lowering_compares_rungs_across_adapters`, `profiles.rs::an_executor_below_a_lead_never_delivers`, `harness.rs::an_executor_never_delivers_whoever_starts_it`

### A Local unit run has no delivery rights
A Local run needs no opt-in and no approval, has no unit remote binding, and gives none of its members delivery rights. Its checkout can still have a Git remote.
- Source: [units.md, Consent](units.md#consent)
- Code: `harness/unit_runtime.rs::approves`, `harness/unit_runtime.rs::limited`, `harness/unit_runtime.rs::Request::read_remote`
- Tests: partial: `harness/unit_runtime.rs::local_run_without_memory_reviews_a_commit_and_never_grants_delivery` (in a new repository without a remote)

### A Work unit run needs its own approval
A Work run needs the person's opt-in for this repository, remote, base, build and CI, and an approved charter. Of its members only the lead gets delivery rights. The consent to background units gives neither.
- Source: [units.md, Consent](units.md#consent)
- Code: `harness/unit_runtime.rs::covers`, `harness/unit_runtime.rs::Book::reserve_for`, `harness/unit_runtime.rs::Harness::unit_launch`, `harness/unit_runtime.rs::limited`
- Tests: partial: `harness/unit_runtime.rs::a_consent_outlives_memory_and_the_service_and_ends_with_what_it_was_given_for`, `harness/unit_runtime.rs::approval_depends_on_remote_binding_revision_roles_and_skills`, `harness/unit_runtime.rs::one_confirmation_gives_the_approval_with_the_start_or_neither`; not the native dialog

## Programs and plugins

### Git runs confined
The harness and the Changes pane run Git through `git.rs`, which on Unix keeps it from starting other programs, but for two calls that the source names. On Windows the guard is weaker. The network process that fetches a Work unit's base reads no configuration of the repository; the partial-clone check before it does.
- Source: [supervisors.md, The Git runner](supervisors.md#the-git-runner-gitrs-mcr-194-mcr-204-mcr-243)
- Code: `git.rs::confine`, `git.rs::capture_git`, `git.rs::trusted_git`, `git/fetch.rs::Private::fetch`, `git/fetch.rs::fetch_branch`
- Tests: partial: `git.rs::the_runners_git_starts_no_program_except_to_remove_a_worktree`, `git.rs::a_git_the_user_can_replace_never_runs`, `git.rs::a_hook_registered_after_the_guard_looked_does_not_run`, `changes.rs::the_pane_calls_only_subcommands_the_runner_guards` (the runner; none looks for a Git started elsewhere)

### An external plugin runs only as approved
The page gets the code of a plugin in the plugins folder only when the approved digest matches the bytes read. The person approves a digest, or trusts a linked source, in a native dialog. A build of a trusted source is approved when published, after feature, link and trust are rechecked.
- Source: [runtime-plugins.md, Consent](runtime-plugins.md#consent); [shipped-plugins.md, Plugins Shipped with the App](shipped-plugins.md#plugins-shipped-with-the-app-mcr-686)
- Code: `ui_plugins.rs::view`, `ui_plugins.rs::approve`, `ui_plugins.rs::trust`, `ui_plugins.rs::ui_plugin_trust`, `ui_plugins.rs::publish_trusted`
- Tests: partial: `ui_plugins.rs::no_code_leaves_before_the_feature_is_on_and_the_person_approved`, `ui_plugins.rs::a_change_to_any_file_takes_the_code_back_until_it_is_approved_again`, `ui_plugins.rs::what_a_trusted_build_wrote_is_approved_and_other_files_wait`, `ui_plugins.rs::a_trust_the_file_does_not_hold_whole_is_none`, `ui_plugins.rs::a_source_is_trusted_only_by_the_persons_answer_to_a_question_that_names_it`; neither native dialog

### A shipped plugin needs no approval
A plugin that is part of the app runs once it is switched on. An approved external copy with its id runs in its place, and the shipped one comes back when that copy fails or goes. An unapproved copy gets nothing.
- Source: [shipped-plugins.md, Plugins Shipped with the App](shipped-plugins.md#plugins-shipped-with-the-app-mcr-686)
- Code: `src/plugins/shipped.ts::SHIPPED_PLUGINS`, `src/plugins/runtime.ts::RuntimePluginManager`
- Tests: `src/plugins/shipped.test.tsx::runs once it is switched on, with no feature, no approval and nothing in the folder, and leaves nothing running when it is off again`, `src/plugins/shipped.test.tsx::gives way to an approved copy without being loaded first, under the one switch`, `src/plugins/shipped.test.tsx::comes back, still on, when %s, and gives way again to a good approved copy`, `src/plugins/shipped.test.tsx::gives an unapproved copy with its id nothing, and loses nothing to it`
