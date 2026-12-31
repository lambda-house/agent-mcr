# Rules that cross modules

The rules that more than one module must keep, each with its source, the code that enforces it and the tests that prove it ([MCR-861](https://teob.atlassian.net/browse/MCR-861)). **The linked source governs when the two disagree.** The reasons are there, not here.

- `Source`: the document that sets the rule. A decision has its status: signed, or proposed and awaiting the owner's signature. A proposed one can be built.
- `Code`: `file::symbol`. A Rust file is given from `src-tauri/src/`, any other file from the repository's root.
- `Tests`: tests that fail when the rule is broken. "Partial" says what a test covers; "no test" means that none was found.

A rule of one module stays in that module's file. `src/architectureDocs.test.ts` fails when a link, a symbol or a test named here is gone. It can't tell whether a test still proves its rule: check that when you change either.

## Processes and callers

### Agents outlive the app
Quitting or updating the app ends no session: the runner is a process of its own.
- Source: [D1](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, What it does](runner.md#what-it-does)
- Code: `runner.rs::serve`, `runner.rs::ensure_unit`
- Tests: no test

### One gate for the background units
Only the app's own folder may manage the background units, through `may_manage`; a test or another folder never touches them.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [runner.md, The unit and its gate](runner.md#the-unit-and-its-gate)
- Code: `runner.rs::may_manage`, `runner.rs::own_folder`
- Tests: `runner.rs::another_folder_or_a_test_never_touches_the_background_units`, `upgrade.rs::another_copys_service_is_never_stopped`

### No unit without the person's consent
A background unit starts only after the person allowed it in a native dialog. No page and no agent sets that consent.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [consent.md, Consent](consent.md#consent)
- Code: `runner.rs::consent`, `runner.rs::ensure_unit_by`
- Tests: partial: `runner.rs::units_start_only_after_the_person_allowed_them` (the start, not who sets the consent)

### The runner's protocol only grows
The runner's `PROTOCOL` changes only additively, because the app also speaks to the version before.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [runner.md, The protocol](runner.md#the-protocol)
- Code: `runner.rs::PROTOCOL`, `runner.rs::protocol_fits`, `runner.rs::check_protocol`
- Tests: no test

### The kernel says who calls
A caller's identity comes from the kernel's record of the peer process, never from an id it sends. A caller that can't be told is refused.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [D13](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `peer.rs::ancestor_among`, `harness.rs::who`
- Tests: `peer.rs::walk_ancestry_distinguishes_found_outside_and_unknown`, `harness.rs::a_bridge_asks_who_again_until_it_knows`

### Only this program controls sessions
Only this program, outside every hosted session, may control the runner or send the service a control request. Anyone else gets `hello`, and from the service also `stats`.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `runner.rs::trusts`, `harness.rs::control_at`
- Tests: `runner.rs::another_program_gets_hello_only`, `harness.rs::no_agent_reaches_the_grant`

### Outside agents need the operator's setting
An agent outside Agent MCR has the supervisor tools only while the operator allows outside agents.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `harness.rs::supervise`
- Tests: no test

### A launch goes only to a service that knows the ladder
A client sends no launch to a harness service from before the permission ladder: such a service would drop the guard.
- Source: [agent-contract.md, The launch gate](agent-contract.md#the-launch-gate-launch_gaters)
- Code: `launch_gate.rs::admit`, `launch_gate.rs::ladder_of`
- Tests: `launch_gate.rs::a_service_before_the_ladder_is_sent_no_launch_at_all`

## Typing and prompts

### Nothing is typed into the operator's line
While the operator has an unsent line, the harness types nothing into that session, with no time limit.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [typing-holds.md, The operator's unsent line: `held` and drafts](typing-holds.md#the-operators-unsent-line-held-and-drafts)
- Code: `harness.rs::held`, `harness.rs::pump`, `runner.rs::type_in_if`
- Tests: `harness.rs::nothing_is_typed_into_a_session_while_the_operator_has_an_unsent_line`, `runner.rs::a_views_key_is_seen_by_a_write_or_lands_after_it`

### Only the human answers a permission prompt
Tasks, terminal writes and interrupts are refused while a session waits at one. The exception for Codex's own reviewer below an auto-mode root is in D6.
- Source: [D6](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [auto-mode.md, Codex: approval review under a root](auto-mode.md#codex-approval-review-under-a-root-codex_reviewrs-mcr-518)
- Code: `harness.rs::prompt_refusal`, `harness.rs::write_refusal`
- Tests: `harness.rs::input_and_interrupts_are_refused_at_a_prompt_that_opened_since`, `harness.rs::the_harness_own_mark_refuses_input_and_is_no_turn`; partial: `codex_review.rs::only_a_confirmed_reviewer_with_matching_management_policy_is_used` (when the exception holds)

### A hook decides nothing
The hook command always succeeds, never answers a request and prints nothing but one fixed line with the unread count, in Claude Code only.
- Source: [D6](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [AGENTS.md, Never](../../AGENTS.md#never)
- Code: `harness.rs::hook_output`, `harness.rs::hook_answer`
- Tests: `harness.rs::the_hook_prints_nothing_but_the_line`, `harness.rs::no_other_agents_hook_is_answered_with_a_number`, `harness.rs::a_service_that_does_not_answer_leaves_the_hook_silent`

### Each terminal write is approved
Only a hosted Supervisor whose agent asks the operator at each call may use `terminal_write`, over MCP. It is never pre-approved.
- Source: [D5a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [runner.md, Socket callers](runner.md#socket-callers-peerrs)
- Code: `harness.rs::allows_terminal_write`, `harness.rs::without_terminal_write`, `agents/envelope.rs::asks_before_terminal_write`
- Tests: `harness.rs::non_claude_supervisor_cannot_use_terminal_write`, `agents.rs::only_the_harness_servers_are_pre_approved`

### Typed text is never a command
What the harness types into an agent passes `plain_prompt`. The text of a note, message or Slack post is never typed: the session reads it as data.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [runner.md, Socket callers](runner.md#socket-callers-peerrs); [tools.md, Reports and notes](tools.md#reports-and-notes)
- Code: `harness.rs::plain_prompt`, `harness.rs::nudge`
- Tests: partial: `harness.rs::a_task_is_words_not_a_command` (`plain_prompt`, not that a message's text stays out)

### A cockpit click places one stored line
A click places only the stored line of an action that is still current. It presses no Enter and places no owner word.
- Source: [AGENTS.md, Owner-only steps](../../AGENTS.md#owner-only-steps); [cockpit.md, Clicks](cockpit.md#clicks-mcr-97)
- Code: `cockpit.rs::act`, `cockpit.rs::placeable`, `harness.rs::place`
- Tests: `cockpit.rs::a_click_is_resolved_from_the_stored_action_and_checked_again`, `cockpit.rs::a_line_a_click_may_place_is_one_line_of_characters_that_are_all_seen`, `cockpit.rs::the_owner_words_are_the_shared_list_with_none_first`, `harness.rs::a_click_places_the_stored_line_unsent_and_it_counts_as_the_operators_line`

### A banner click acknowledges nothing by itself
While a click on a notification holds a view, no acknowledgement and no report of the operator's presence leaves it.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [banner-hold.md, The gate](banner-hold.md#the-gate)
- Code: `banner.rs::gate`
- Tests: `banner.rs::the_hold_follows_the_shared_cases`

### Agents can't message each other without end
Messages between two sessions, chains of replies and one session's messages each have a limit.
- Source: [tools.md, Message loops: pair limit and hop count](tools.md#message-loops-pair-limit-and-hop-count-mcr-296)
- Code: `harness.rs::MAX_PAIR`, `harness.rs::MAX_HOPS`, `harness.rs::MAX_SENT`
- Tests: `harness.rs::two_agents_that_ping_pong_are_refused_before_the_session_limit`, `harness.rs::a_chain_of_replies_is_refused_past_the_hop_limit_also_after_a_restart`, `harness.rs::the_session_limit_still_refuses_with_its_old_text_and_no_banner`

## State and history

### What was not read is not written over
A state file that can't be read or parsed is kept. The service never writes its own state over it.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [harness-service.md, The state file and session ends](harness-service.md#the-state-file-and-session-ends)
- Code: `harness.rs::read_store`, `harness.rs::keep_aside`, `harness.rs::STORE_SCHEMA`
- Tests: `harness.rs::a_state_file_that_does_not_parse_is_moved_aside_and_never_written_over`, `harness.rs::a_state_file_that_cannot_be_opened_stays_in_place_and_the_run_writes_nothing`

### A failed listing deletes no history
When a transcript folder can't be listed or read, the index keeps what it has of it.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [session-analysis.md, Index scans](session-analysis.md#index-scans-mcr-332)
- Code: `sessions.rs::scan`
- Tests: `sessions.rs::an_enumeration_error_keeps_the_files`, `sessions.rs::a_read_error_prunes_nothing`

### Nothing slow under the store's lock
With the store locked, nothing asks the file system or the tracker (only `push`), and nothing calls `update` again.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [sequence-numbers.md, §5 Invariants](sequence-numbers.md#5-invariants)
- Code: `harness.rs::update`, `harness_seq.rs::no_guard`
- Tests: partial: `harness_seq.rs::publication_comes_before_the_wake_and_nothing_runs_under_the_guard` (only the places that ask `no_guard`)

### A published state is a written state
Readers see a new state and its sequence number only after the state file was written.
- Source: [sequence-numbers.md, §5 Invariants](sequence-numbers.md#5-invariants)
- Code: `harness.rs::update`, `harness_seq.rs::draw`
- Tests: `harness_seq.rs::publication_comes_before_the_wake_and_nothing_runs_under_the_guard`

### A command line stays in memory
What an agent asks to run never goes into a store, message, report or log. A mark that may hold it is `unsaved`.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [harness-service.md, Hooks and state](harness-service.md#hooks-and-state)
- Code: `harness.rs::saved`, `harness.rs::UNSAVED_PROMPT`
- Tests: partial: `harness.rs::what_an_agent_asks_to_run_is_not_written_to_disk` (the state folder and stored messages, not a report)

## Secrets, grants and the network

### Tokens live in the vault only
A token is never in a state file, status, tool result, log, or a session's configuration or environment. Where it is sent comes from the vault too.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [memory.md, Tokens and where they go](memory.md#tokens-and-where-they-go); [D14](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [D16](../AGENT_HARNESS_DESIGN.md#decisions) (proposed); [D17](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `vault.rs::Vault`, `memory.rs::Meta`
- Tests: partial: `memory.rs::a_sign_in_ends_with_the_tokens_in_the_vault_and_nowhere_else`, `memory.rs::a_rewritten_state_file_does_not_say_where_the_refresh_token_goes` (memory; none for Slack)

### Only the app changes Slack and memory
Only the app connects or disconnects memory, changes a Slack policy or decides on a post. No agent or supervisor tool does.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [memory.md, On, off and who may change it](memory.md#on-off-and-who-may-change-it); [slack.md, Rules that must hold](slack.md#rules-that-must-hold)
- Code: `harness.rs::control`, `harness.rs::agent_tools`, `harness.rs::supervisor_tools`
- Tests: partial: `harness.rs::no_agent_reaches_the_grant` (the gate before all control requests, tried with two others)

### Slack: listed senders, approved posts
A Slack message reaches a session only from a sender on that channel's list, once, as inbox data. A post goes out only when approved, at most once.
- Source: [D14](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [slack.md, Rules that must hold](slack.md#rules-that-must-hold)
- Code: `slack.rs::on_event`, `slack.rs::set_policy`
- Tests: `slack.rs::only_allowed_senders_reach_the_routed_session_and_only_once`, `slack.rs::text_of_people_off_the_list_reaches_no_agent`, `slack.rs::a_post_waits_for_the_operator_and_is_sent_once`, `slack.rs::an_unanswered_send_is_looked_up_never_repeated`

### The memory server is called `mcr-memory`
Every launch registers it under that name, never as `memory`, and only while memory is on.
- Source: [memory.md, On, off and who may change it](memory.md#on-off-and-who-may-change-it); [D16](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `memory.rs::SERVER`
- Tests: `harness.rs::a_launch_has_the_memory_server_only_while_memory_is_on`

### The app reads only what the person opened
A path is granted only from Rust on the person's action. The page can't grant one.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [backend.md, The allowlist](backend.md#the-allowlist-access-accessstate)
- Code: `main.rs::grant`, `main.rs::check`
- Tests: partial: `main.rs::access_list_limits_reads_to_opened_folders_and_files`, `main.rs::symlinks_in_opened_folders_are_followed_to_documents_only` (the check against a grant, not who grants)

### Transcripts have a grant of their own
The Sessions commands read transcripts only under `session_workspace`. It opens no other document, and no other grant opens transcripts.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [sessions-workspace.md, Access](sessions-workspace.md#access)
- Code: `session_commands.rs::allowed`, `session_commands.rs::revoke_sessions`
- Tests: no test

### Session analysis ends with its grant
A client reads the index only while the person's grant holds. Revoking it closes connected sockets. The lock order is grant, then index.
- Source: [session-analysis.md, The grant](session-analysis.md#the-grant)
- Code: `session_mcp.rs::revoke`, `session_mcp.rs::call`
- Tests: `session_mcp.rs::live_socket_protocol_and_revocation`, `session_mcp.rs::service_start_enforces_socket_hygiene_and_concurrent_revocation`, `session_mcp.rs::revoke_blocks_queries_and_audits_failures_without_arguments`; the lock order has no test

### The analysis bridge knows its server
The `--mcp` bridge sends a client's line only after the socket said that it is the analysis service.
- Source: [session-analysis.md, The bridge](session-analysis.md#the-bridge)
- Code: `session_mcp.rs::analysis_handshake`
- Tests: `session_mcp.rs::the_bridge_relays_nothing_to_a_socket_that_is_not_the_analysis_service`

### An endpoint gets none of the person's credentials
A session on an inference endpoint starts in a home of its own with a listed environment, and is refused where a configuration above its folder could add a credential.
- Source: [inference.md, The guarantee: transport and the starting environment](inference.md#the-guarantee-transport-and-the-starting-environment-owner-10-dec-2026)
- Code: `agents.rs::endpoint_home`, `agents.rs::endpoint_refusal`
- Tests: `agents.rs::no_endpoint_launch_carries_a_credential`

### The app makes few network requests
The app itself asks for Homebrew's updates, images the user allowed and a Git fetch of a Work unit's base, and nothing else. It has no client for ticket keys. Slack and memory are the service's.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [D3a](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [backend.md, Files and links](backend.md#files-and-links)
- Code: `update.rs::newer`
- Tests: no test

## Agents, roles and delivery

### Shared code asks the adapter
Shared code asks `adapter(profile)` and never compares agent names. What it decides by is a fact in the agent's envelope.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [agent-contract.md, The envelope](agent-contract.md#the-envelope-mcr-404-mcr-405)
- Code: `agents.rs::adapter`, `agents/envelope.rs::conform`
- Tests: partial: `agents/envelope.rs::every_adapter_meets_the_contract_but_for_its_known_gaps`, `agents/envelope.rs::what_was_asked_by_name_is_a_fact_of_the_envelope` (the envelopes; no test looks for a name compared elsewhere)

### No profile skips the operator's prompts
Permissions are rungs of one ladder. A word that bypasses the prompts is never a rung, and no profile gets Auto; only an auto-mode root gives it.
- Source: [D7](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [agent-contract.md, The permission ladder](agent-contract.md#the-permission-ladder-mcr-407-d7)
- Code: `agents/envelope.rs::LADDER`, `agents/envelope.rs::NEVER`, `profiles.rs::check`
- Tests: `agents/envelope.rs::every_agent_has_the_ladder_and_no_bypass_word`, `profiles.rs::check_refuses_auto_and_every_bypass_word_for_every_adapter`

### Every launch carries the guard
Every launch, a bare one too, forbids the agent to change Agent MCR's config folder, where the agent can express that.
- Source: [D7](../AGENT_HARNESS_DESIGN.md#decisions) (signed); [agent-contract.md, The config folder's guard](agent-contract.md#the-config-folders-guard)
- Code: `agents.rs::command_line`
- Tests: `agents.rs::every_bare_launch_carries_its_guard`, `agents/golden.rs::golden_record_of_every_adapter_is_unchanged`

### Only the operator changes roots and roles
No agent or supervisor tool writes `auto-mode.json` or `roles.yaml`. The operator does, by hand or in Settings.
- Source: [AGENTS.md, Owner-only steps](../../AGENTS.md#owner-only-steps); [auto-roots.md, Settings → Auto mode](auto-roots.md#settings--auto-mode); [profiles.md, Agent profiles](profiles.md#agent-profiles); [D18](../AGENT_HARNESS_DESIGN.md#decisions) (proposed)
- Code: `auto_roots.rs::main_window`, `auto_roots/add.rs::add`, `roles.rs::save`
- Tests: `auto_roots.rs::only_the_main_window_reaches_the_roots`, `auto_roots.rs::only_the_apps_commands_reach_the_write`, `auto_roots/add.rs::a_no_writes_nothing`; no test for `roles.yaml`

### Owner words stay the owner's
A role may add owner words and can't remove one. Of the agents, only a lead whose profile delivers may push and merge, and never by force.
- Source: [AGENTS.md, Owner-only steps](../../AGENTS.md#owner-only-steps); [agent-contract.md, Delivery denies below a lead](agent-contract.md#delivery-denies-below-a-lead-mcr-136); [profiles.md, A lead that delivers](profiles.md#a-lead-that-delivers-mcr-136)
- Code: `profiles.rs::OWNER_WORDS`, `profiles.rs::NO_DELIVERY_DENIES`, `profiles.rs::FORCE_PUSH_DENIES`
- Tests: `profiles.rs::owner_words_are_the_shared_list_plus_additions_and_never_less`, `profiles.rs::delivery_is_for_the_lead_role_only`, `profiles.rs::who_does_not_deliver_is_denied_the_other_spellings_and_still_reads`

### An executor is no wider than its creator
An executor's permissions are lowered to those of the session that created it, and it never delivers.
- Source: [profiles.md, An executor is never wider than its creator](profiles.md#an-executor-is-never-wider-than-its-creator-lower_of)
- Code: `profiles.rs::lower_of`
- Tests: `profiles.rs::an_executor_is_lowered_to_its_creators_profile`, `profiles.rs::lowering_compares_rungs_across_adapters`, `profiles.rs::an_executor_below_a_lead_never_delivers`

### A Local unit run delivers nothing
A Local run needs no opt-in and no approved charter. It has no remote, and none of its members may push or merge.
- Source: [units.md, Consent](units.md#consent)
- Code: `harness/unit_runtime.rs::approves`
- Tests: `harness/unit_runtime.rs::local_run_without_memory_reviews_a_commit_and_never_grants_delivery`

### A Work unit run needs its own approval
A Work run needs the person's opt-in for exactly this repository, remote, base, build and CI, and an approved charter. Only its lead delivers. The consent to background units is another question and gives neither.
- Source: [units.md, Consent](units.md#consent)
- Code: `harness/unit_runtime.rs::approves`, `harness/unit_runtime.rs::covers`
- Tests: `harness/unit_runtime.rs::a_consent_outlives_memory_and_the_service_and_ends_with_what_it_was_given_for`, `harness/unit_runtime.rs::approval_depends_on_remote_binding_revision_roles_and_skills`

## Programs and plugins

### Git starts no other program
The harness and the Changes pane run Git only through `git.rs`, which keeps a repository's configuration from starting a program. The two unconfined calls and Windows are known limits.
- Source: [supervisors.md, The Git runner](supervisors.md#the-git-runner-gitrs-mcr-194-mcr-204-mcr-243)
- Code: `git.rs::confine`, `git.rs::capture_git`, `git.rs::trusted_git`
- Tests: `git.rs::the_runners_git_starts_no_program_except_to_remove_a_worktree`, `git.rs::no_git_starts_with_optional_locks_on`, `git.rs::a_git_the_user_can_replace_never_runs`, `git.rs::a_hook_registered_after_the_guard_looked_does_not_run`, `changes.rs::the_pane_calls_only_subcommands_the_runner_guards`

### An external plugin runs only as approved
The page gets the code of a plugin in the plugins folder only when the approved digest matches the bytes read. An external copy of a shipped plugin is no exception.
- Source: [runtime-plugins.md, Consent](runtime-plugins.md#consent); [shipped-plugins.md, Plugins Shipped with the App](shipped-plugins.md#plugins-shipped-with-the-app-mcr-686)
- Code: `ui_plugins.rs::approve`, `ui_plugins.rs::read_for_page`
- Tests: `ui_plugins.rs::no_code_leaves_before_the_feature_is_on_and_the_person_approved`, `ui_plugins.rs::a_change_to_any_file_takes_the_code_back_until_it_is_approved_again`, `src/plugins/shipped.test.tsx::gives an unapproved copy with its id nothing, and loses nothing to it`

### A trusted source approves only its own build
Trust in a linked source is given in a native dialog. After that the service approves what its build of that source wrote, without another dialog, and nothing else.
- Source: [runtime-plugins.md, Consent](runtime-plugins.md#consent)
- Code: `ui_plugins.rs::trust`, `ui_plugins.rs::publish_trusted`
- Tests: `ui_plugins.rs::a_source_is_trusted_only_by_the_persons_answer_to_a_question_that_names_it`, `ui_plugins.rs::what_a_trusted_build_wrote_is_approved_and_other_files_wait`

### A shipped plugin needs no approval
A plugin that is part of the app runs once it is switched on.
- Source: [shipped-plugins.md, Plugins Shipped with the App](shipped-plugins.md#plugins-shipped-with-the-app-mcr-686)
- Code: `src/plugins/shipped.ts::SHIPPED_PLUGINS`
- Tests: `src/plugins/shipped.test.tsx::runs once it is switched on, with no feature, no approval and nothing in the folder, and leaves nothing running when it is off again`

## App and tests

### A feature flag offers, it does not allow
A flag decides what the app shows. The service's own checks and native confirmations stay, whatever it says.
- Source: [features.md, Offers, not allows](features.md#offers-not-allows)
- Code: `features.rs::on`, `features.rs::resolve`
- Tests: no test

### Markdown renders no raw HTML
Shared Markdown runs with `html: false`, and a custom renderer rule escapes what it emits.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [frontend.md, Shared packages](frontend.md#shared-packages-packages)
- Code: `packages/reader/src/markdown.ts::md`, `packages/reader/src/markdown.ts::escapeHtml`
- Tests: `packages/reader/src/markdown.test.ts::escapes raw HTML`, `packages/reader/src/markdown.test.ts::neutralizes script links`

### A terminal is mounted only where it is seen
A `TerminalPane` is mounted only for a session that a visible pane shows.
- Source: [AGENTS.md, Never](../../AGENTS.md#never); [tools.md, Terminals](tools.md#terminals)
- Code: `src/components/LiveWorkspace.tsx::LiveWorkspace`, `src/utils/terminalKeep.ts::TerminalKeep`
- Tests: `src/components/LiveWorkspace.test.tsx::keeps a terminal only for a session a pane shows, and mounts it anew when it is shown again (MCR-139)`, `src/components/LiveWorkspace.test.tsx::takes the terminals away while the Live view itself is hidden, and gives them back when it is shown (MCR-139)`

### Tests stay off the network
No test listens on or connects over TCP or UDP, and every Unix socket of a test is below `ipc::test_socket_dir`.
- Source: [AGENTS.md, Tests](../../AGENTS.md#tests)
- Code: `ipc.rs::test_socket_dir`
- Tests: partial: `memory.rs::no_test_listens_or_connects_over_tcp` (TCP; not the place of Unix sockets)
