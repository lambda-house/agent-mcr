# SPEC-invariants — Agent MCR: сквозные инварианты

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream`, HEAD `311675e9` (read-only; `git status --short` — пусто). Сборка/тесты не запускались — анализ статический.

База: `capability-map-draft.md` (32 способности, id стабильны). Источники: `docs/AGENT_HARNESS_DESIGN.md` (D-таблица D1–D18, §10 Traceability R1–R16), `CLAUDE.md` (разделы «Owner-only steps», «Never», «Tests»), `docs/FEATURES.md`, `docs/architecture/*.md`, код `src-tauri/src/*.rs` (сверка контрактов и имён тестов).

Правило меток (замечание L capability-map): у каждого инварианта ДВЕ независимые метки —
- **D-статус**: `signed` / `proposed` / `n/a` (инвариант происходит не из D-таблицы, а из CLAUDE.md «Never»/«Owner-only»/«Tests» или модульного дока);
- **реализация**: `built` / `proposed` / `planned`. Ярлык D-решения ≠ факт реализации и наоборот: D16/D17/D18 «Proposed, awaits the owner's signature», но `memory.rs`, `vault.rs`, `roles.rs` существуют и описаны в доках как работающие; наоборот, D2/D8 signed, а их часть не построена (см. флаги ниже).

Цитаты — из документов/кода дословно; ссылка — путь + заголовок/символ (номера строк не используются, они дрейфуют). Имена тестов — символы `#[test] fn …`, найденные в коде на HEAD `311675e9`.

Принятые ранее решения (не флагуются): `harness_commands.rs` отнесён к `backend-commands` (пользователь подтвердил); владелец спека install-check = `consent-install` (поведение), `agent-contract` цитирует только данные Envelope (`Install`).

---

## A. Границы процессов и протокол

### INV-01 — Агенты переживают выход и обновление приложения; раннер отделён от вида и управления
- **Источник**: D1 (signed 2026-11-13), `docs/AGENT_HARNESS_DESIGN.md`, «Decisions»: «Agents survive quitting or updating the app. The part that runs agents is separate from the view and controls»; §10 R10: «Agents survive app quit and update | runner and service as LaunchAgents; protocol N−1 | update test»; `docs/architecture/runner.md`, «What it does»: «It runs outside the app's process tree, so agents outlive the app».
- **Механизм**: `agent-mcr --runner` — отдельный фоновый юнит (LaunchAgent на macOS), сокет `runner.sock` в config folder; сервис и раннер переживают приложение; протокол N−1 (INV-03).
- **Verified-by**: §10 обещает «update test» / «app-quit test» — отдельного теста с таким именем не найдено; в `runner.rs` есть жизненные тесты протокола (`spawn_attach_type_replay_and_exit`, `a_replay_starts_where_the_view_left_off_while_the_ring_holds_it`), но тест «переживает ли агент выход приложения» в коде не найден.
- **Метки**: D-статус: signed | реализация: built.

### INV-02 — Раннер не держит policy, MCP и SQLite; policy — дело сервиса
- **Источник**: `docs/architecture/runner.md`, «What it does»: «It holds no policy, MCP or SQLite, because its crash or restart ends every hosted session: keep it small and change it rarely. Policy is the service's (`--harness`, harness-service.md)»; D1 (signed).
- **Механизм**: разделение процессов (INV-01); раннер хранит только терминалы/scrollback/коды выхода; все решения (launch, tasks, hooks) — в `harness.rs`.
- **Verified-by**: прямого теста нет (структурное свойство). Оговорка (замечание C карты): `runner.rs` импортирует утилиты `crate::banner::only_reports`, `crate::launch_gate::HELLO_WAIT`, `crate::upgrade::version()/build()` — это легальные утилитарные связи, не policy-решения; «no policy» означает «нет policy-решений», а не изоляцию импортов.
- **Метки**: D-статус: n/a (модульный док + D1) | реализация: built.

### INV-03 — Протокол раннера меняется только аддитивно; приложение говорит N−1
- **Источник**: `CLAUDE.md`, «Never»: «Change the runner `PROTOCOL` only additively: the app speaks N−1»; `docs/architecture/runner.md`, «The protocol»: «Change `PROTOCOL` only additively: the app speaks N−1, and a new runner goes live only when the owner restarts it, which ends every session. So each newer field can be absent (`from`, `replay`, `inputMark`, `viewInputs`); don't ask for a restart because of one».
- **Механизм**: константа `pub const PROTOCOL: u32 = 1;` отдельно в `runner.rs` и `harness.rs`; новые поля опциональны; раннер всегда сообщает счёт входных клавиш в строке `list` (`view_inputs`, `input_mark`; MCR-170: «the list always says how many keys came, also that none did»); сервис читает его как `keys_so_far` (`harness.rs`); если счётчика нет (`None` — старый раннер), линию охраняет только слово приложения: «Without the count (`keys_so_far`: `None`) only the app's word (`Draft`) guards the line (MCR-170)» (`docs/architecture/runner.md`).
- **Verified-by**: специфичного теста «аддитивность PROTOCOL / совместимость с раннером N−1» не найдено; смежные тесты протокола есть (`runner.rs::a_list_reply_on_the_socket_is_the_bytes_writeln_sent`, `harness_commands.rs::a_frame_is_never_short_enough_to_go_as_source_text_and_says_its_length`).
- **Метки**: D-статус: n/a (CLAUDE.md «Never») | реализация: built.

## B. Идентичность и доступ

### INV-04 — Идентичность сокета берётся только из ядра; id и пути вызывающего не believed
- **Источник**: `CLAUDE.md`, «Never»: «Never trust an id or path a caller sends: socket identity comes from the kernel (`peer.rs`); paths are granted only from Rust on a user action. These checks fail closed and are no wall between same-user programs; don't describe them as one»; D5a (signed 2026-11-15): «a hook is attributed by its process, not by the id it sends»; D13 (signed 2026-11-16): «the same identity checks as macOS (D5a): local IPC restricted to the user, caller identity from the kernel, failing closed»; §10 R11: «peer credentials, rate limits, hop count».
- **Механизм**: `peer.rs` («Who is on the other end of a local socket, as the kernel reports it»): `getpeereid`, `LOCAL_PEERPID`/`SO_PEERCRED`, обход родословной процессов; `runner.rs::Runner::trusts` (раннер отвечает что угодно кроме `hello` только этой программе вне сессий); `harness.rs::Harness::who` (hook засчитывается сессии, от которой происходит процесс).
- **Verified-by**: `peer.rs::a_connection_from_this_process_is_recognised`, `peer.rs::walk_ancestry_distinguishes_found_outside_and_unknown`, `peer.rs::parse_peer_pid_handles_afunix_bytes_returned`, `runner.rs::another_program_gets_hello_only`, `harness.rs::a_bridge_asks_who_again_until_it_knows`.
- **Метки**: D-статус: signed (D5a, D13) | реализация: built. Оговорка (несёма): проверки fail-closed, но НЕ стена между программами одного пользователя — так и описано в доках; на Windows принят остаточный риск pid-gонки (D13).

### INV-05 — Пути выдаются только из Rust по действию пользователя; страница путь не grants
- **Источник**: `CLAUDE.md`, «Never» (та же строка, что INV-04); `docs/architecture/backend.md`, «The allowlist (`Access`, `AccessState`)»: «Paths are granted only from Rust, on a user action: the folder picker (`pick_directory`), a link confirmed in a native dialog (`follow_local_link`) and an opened memory. Never grant a path because the page names it: a script injected into a document could then read anything».
- **Механизм**: `main.rs` `Access`/`AccessState`, `check(target, Use)`, нативные диалоги из Rust; JS-dialog и opener-plugins не экспонируются странице.
- **Verified-by**: `main.rs::access_list_limits_reads_to_opened_folders_and_files`, `main.rs::symlinks_in_opened_folders_are_followed_to_documents_only`, `main.rs::agent_files_of_session_folders_open_only_while_the_workspace_is_on`, `main.rs::only_app_pages_are_navigable`.
- **Метки**: D-статус: n/a (CLAUDE.md «Never») | реализация: built.

### INV-32 — General document reads для транскриптов не давать; статус, выведенный из файлов, не показывать как verified liveness
- **Источник**: `CLAUDE.md`, «Never»: «Never grant general document reads for transcripts; never show status inferred from files as verified liveness»; `docs/architecture/sessions-workspace.md`, «Access»: «`Access.session_workspace` is a native grant of its own, independent of `agent_workspace` and of `session_memories`. Never grant general document reads for transcripts»; `docs/architecture/tools.md`, «Subagents and running shells»: «Subagents are activity seen in files, never verified liveness; shells come from the process table, so they are verified».
- **Механизм**: три независимых grant'а (`session_workspace`, `agent_workspace`, `session_memories`); живой статус — из hooks/процесс-таблицы, не из файлов.
- **Verified-by**: `session_commands.rs::the_sessions_question_names_what_is_kept_and_where_it_is_turned_off`; отдельного теста «inferred ≠ verified liveness» не найдено (частично покрыто grant-тестами).
- **Метки**: D-статус: n/a (CLAUDE.md «Never») | реализация: built.

## C. Секреты

### INV-11 — Токены живут только в vault; ни в файле, ни в state, ни в логе, ни в конфиге/окружении сессии; заблокированное хранилище ≠ «токена нет»
- **Источник**: `CLAUDE.md`, «Never»: «Tokens live in the vault only: never in a state file, status, tool result, log, audit, or a session's config or environment. Where a token is sent comes from the vault, never from a state file (any process can write it). The app may unlock the vault but never reads a secret; the service never unlocks or raises a prompt»; D17 (**proposed** 2026-11-26), «Decisions»: «the Slack tokens and the memory sign-in are held by the harness service alone in the system's secret store (`vault.rs`): the macOS Keychain, Windows Credential Manager (built with D13), and on Linux the desktop's Secret Service over D-Bus (gnome-keyring, KWallet, KeePassXC); never in a file. A store that is locked, refuses or does not answer is never taken for a missing token: the sign-in is kept and the reason is shown»; D14 (signed), D16 (proposed) — ключи в Keychain.
- **Механизм**: `vault.rs` («A secret read from here never goes into a state file, a status, a tool result or a log line»; `Unavailable` — отдельный тип, не «missing»; `STORE_NOTE` — примечание диалогов о лимите); `memory.rs` `Link` — единственный держатель sign-in; `slack.rs` — токены бота; адрес отправателя токена читается из vault (`Link::meta`), не из state-файла.
- **Verified-by**: `vault.rs::only_the_stores_own_not_found_means_that_a_secret_is_missing`, `vault.rs::a_value_that_is_not_text_is_no_missing_secret`, `vault.rs::the_log_line_holds_the_error_name_and_never_its_message`, `vault.rs::a_reply_that_asks_for_a_prompt_is_dismissed_and_unavailable`, `memory.rs::a_sign_in_ends_with_the_tokens_in_the_vault_and_nowhere_else`, `slack.rs::nothing_is_sent_while_the_tokens_cannot_be_read_and_nothing_is_lost`.
- **Метки**: D-статус: **proposed (D17)** | реализация: **built** — расхождение меток вживую (замечание L); плюс принятый лимит: Credential Manager/Secret Service не имеют правила на программу — «any program that runs as the person, agents included, can read the tokens while the store is unlocked» (D17, «Stated plainly»; `memory.md`, «Accepted limit»: «Credential Manager and the Secret Service keep no rule per program. Any program of the person, agents included, can read the items (on Linux while the keyring is unlocked). The dialogs say so (`STORE_NOTE`)»).

## D. Ввод текста и holds

### INV-08 — Ничего не печатается в сессию, пока у оператора есть неотправленная строка; hold не имеет временного лимита
- **Источник**: `CLAUDE.md`, «Never»: «Never type into an input box while the operator has an unsent line (MCR-85): go through `pump` or ask `held`, and add no time limit that types anyway. `terminal_write` skips only `pump`/`held` (each call approved) and is refused while a session has a draft, asked under the writer's lock. A cockpit click never adds Enter»; `docs/architecture/typing-holds.md`: «In doubt it holds»; `docs/architecture/runner.md`, «The protocol»: «`write` with `ifViewInputs` or `ifInputMark` is refused (`INPUT_MOVED`) when input came since».
- **Механизм**: приложение — единственный свидетель клавиш (`Draft`, MCR-85: «The same command is the only witness of the person's unsent line (`Draft`, MCR-85), because the service never sees a key. It errs towards unsent»); раннер ведёт счёт входных клавиш (`view_inputs`, `input_mark`; условная запись `type_in_if` с `ifViewInputs`/`ifInputMark`, откат `INPUT_MOVED`); сервис спрашивает `held`/`pump` (`harness.rs::held`, `harness.rs::pump`); `terminal_write` — «refused while a session has a draft, asked under the writer's lock» (`CLAUDE.md`); в `terminal_input` не ставится блокирующий вызов сервиса: «Never put a blocking call to the service into it: one worker thread (`Told`) tells the service, and its failure is no terminal error» (`docs/architecture/runner.md`).
- **Verified-by**: `harness.rs::nothing_is_typed_into_a_session_while_the_operator_has_an_unsent_line`, `harness.rs::operator_enter_releases_the_hold_while_idle_or_working`, `harness.rs::a_click_places_the_stored_line_unsent_and_it_counts_as_the_operators_line`, `runner.rs::no_byte_is_typed_once_the_end_is_published`, `runner.rs::a_views_key_is_seen_by_a_write_or_lands_after_it`.
- **Метки**: D-статус: n/a (CLAUDE.md «Never», MCR-85) | реализация: built.

### INV-26 — Метка, способная нести командную строку, хранится `unsaved`; её текст не попадает ни в store, ни в сообщение, ни в отчёт, ни в лог
- **Источник**: `CLAUDE.md`, «Never»: «Keep any mark that may hold a command line `unsaved`; its text never goes into a store, message, report or log (owner, 18 Nov)»; `docs/architecture/harness-service.md`, «Hooks and state»: «a mark whose text may hold a command line has `Attention.unsaved`, `saved` writes `UNSAVED_PROMPT` in its place, and `waiting_notice` points to `session_status` instead of quoting».
- **Механизм**: поле `Attention.unsaved`; подстановка фиксированного текста при записи.
- **Verified-by**: `harness.rs::what_an_agent_asks_to_run_is_not_written_to_disk` (ассерт: state-файл не содержит секрет и команду).
- **Метки**: D-статус: n/a (решение owner в CLAUDE.md) | реализация: built.

## E. Разрешения и слова владельца

### INV-09 — Разрешения на prompts отвечает только человек; ждущая сессия видна, а не тихо стоит
- **Источник**: D6 (signed 2026-11-13; exception owner 2026-12-15 MCR-518), «Decisions»: «Only the human answers permission prompts. A session waiting on the human must be clearly visible, never quietly stalled… The harness, a supervisor and a peer still answer none»; §10 R16: «Only the human approves; a waiting session is never quietly stalled | attention processor, macOS notifications, input refusal during prompts | prompt-with-app-closed test; refusal test; zero-tolerance count stays 0»; `CLAUDE.md`, «Never»: «D6: `task_assign`, `terminal_write` and `session_interrupt` stay refused at a `permission` prompt. `--harness-hook` prints nothing, always succeeds and never decides a request».
- **Механизм**: attention processor + уведомления; отказ ввода при `permission`-метке; исключение (единственное): под auto-mode root собственный ревьюер Codex отвечает на eligible-запросы (`codex_review.rs`), harness/supervisor/peer — по-прежнему нет.
- **Verified-by**: `harness.rs::input_and_interrupts_are_refused_at_a_prompt_that_opened_since`, `harness.rs::the_harness_own_mark_refuses_input_and_is_no_turn`, `harness.rs::the_supervisors_input_does_not_take_the_claim_of_a_task_that_waits`, `codex_review.rs::only_a_confirmed_reviewer_with_matching_management_policy_is_used`. §10-овский «zero-tolerance count stays 0» как отдельный тест не найден.
- **Метки**: D-статус: signed (с датированной оговоркой-исключением) | реализация: built (исключение тоже built; live-прогон Codex-hooks не проверялся — `docs/FEATURES.md`: «Codex hooks (`codex-hooks`) | Off by default; no effect on Windows»).

### INV-10 — `terminal_write` никогда не pre-approved; только hosted Supervisor, спрашивая оператора на каждый вызов, только по MCP
- **Источник**: `CLAUDE.md`, «Never»: «`terminal_write` is never pre-approved (MCR-76): only a hosted Supervisor whose agent asks the operator at each call may use it, over MCP, never through the CLI or as an outside agent. Keep any tool that can run a command out of the pre-approved list»; D5a (signed): «`terminal_write` is not pre-approved for the hosted Supervisor, so the operator is asked each time»; `docs/architecture/runner.md`, «Socket callers (`peer.rs`)»: «`terminal_write` is never pre-approved (MCR-76): only a hosted Supervisor whose agent asks the operator at each call may use it (`Adapter::asks_before_terminal_write`), over MCP, never through the CLI and never as an outside agent (`allows_terminal_write`). A caller that would be refused doesn't see the tool listed».
- **Механизм**: `Adapter::asks_before_terminal_write`; allowlist не содержит `supervisor`-сервер (`harness-service.md`: «Never name the Supervisor's server there: `terminal_write` must ask at each call (MCR-76)»); outside-агенту инструмент не выдаётся (`allows_terminal_write`).
- **Verified-by**: `agents.rs::only_the_harness_servers_are_pre_approved`, `harness.rs::non_claude_supervisor_cannot_use_terminal_write`, `harness.rs::terminal_write_submits_escaped_enter`, `harness.rs::a_refused_terminal_write_keeps_anothers_claim`.
- **Метки**: D-статус: signed (D5a) | реализация: built.

### INV-18 — Клик cockpit шлёт только id; Enter не добавляется; текст — из stored-записи и по allow-list; слова владельца набирает только оператор
- **Источник**: `CLAUDE.md`, «Never»: «Never loosen a cockpit click rule (MCR-97) or `banner::gate` (MCR-180) without a security review; the service never types, runs or opens cockpit text…» и «Owner words … the operator types the answer in the acting session. A cockpit click never places one»; `docs/architecture/cockpit.md`, «Clicks (MCR-97)»: «A click sends ids only: part, entry, the `updated` stamp on screen and an option's place in the list. No text, session, link or command comes from the page. No MCP tool can click» и «A click never sends. `Harness::place` writes one bracketed paste without an Enter, and none may be added: the operator presses it».
- **Механизм**: `Cockpit::act` перепроверяет stored-запись; allow-list `visible_line`/`placeable`/`copyable` (не список известных плохих символов); `OWNER_WORDS` — один список для cockpit и profiles (`profiles.md`: «A profile adds words and never removes one»); owner-слова кликом не place'ятся.
- **Verified-by**: `cockpit.rs::a_click_is_resolved_from_the_stored_action_and_checked_again`, `cockpit.rs::a_line_a_click_may_place_is_one_line_of_characters_that_are_all_seen`, `cockpit.rs::the_owner_words_are_the_shared_list_with_none_first`, `cockpit.rs::a_link_a_click_may_open_is_https_to_a_named_public_host`, `profiles.rs::owner_words_are_the_shared_list_plus_additions_and_never_less`, `harness.rs::a_click_places_the_stored_line_unsent_and_it_counts_as_the_operators_line`.
- **Метки**: D-статус: n/a (CLAUDE.md «Never»/«Owner-only», MCR-97) | реализация: built.

### INV-19 — Hold баннера живёт только в процессе приложения; ни в каком протоколе его нет; clears hold считает только приложение, начавшее hold
- **Источник**: `docs/architecture/banner-hold.md`: «The hold lives in the app process only (`banner::Hold`). It is never written to a store, and neither the runner's nor the service's protocol carries it»; `CLAUDE.md`, «Never»: «Only the app whose key count started a hold may count it clear; a cockpit placement owns no hold (MCR-148)».
- **Механизм**: `banner.rs` `Hold` + `gate` (единственная проверка; `acknowledge` и `Views::type_into` спрашивают gate первыми); hold вооружается только путём уведомлений приложения (`banner::platform`, macOS).
- **Verified-by**: `banner.rs::the_hold_follows_the_shared_cases` (общая таблица `banner_cases.json`, запускается и Rust-тестами, и тестом страницы), `banner.rs::a_click_issues_nothing_without_the_monitor_so_no_hold_stands_that_nothing_can_end`, `banner.rs::the_operators_input_is_what_the_shared_table_says`.
- **Метки**: D-статус: n/a (модульный док + CLAUDE.md, MCR-148/180) | реализация: built (macOS only; на других ОС hold не вооружается — «Elsewhere the hold is never armed and the gate lets everything through»).

## F. Состояние и блокировки

### INV-06 — State-файл никогда не пишется поверх непрочитанного; новая часть store добавляется в `read_store`; история сессий не выбрасывается при сбое enumeration
- **Источник**: `CLAUDE.md`, «Never»: «Never write the state file over what was not read (MCR-99): add each new store part to `read_store`; raise `STORE_SCHEMA` when an earlier build would misread. Never discard session history when directory enumeration fails»; `docs/architecture/harness-service.md`, «The state file and session ends»: «A file nothing can be taken from is moved aside… `frozen` stops every write of that run»; `docs/architecture/sessions-workspace.md`: «Never discard history when a folder can't be listed: any error in the walk keeps it from pruning and from being reused (MCR-370)».
- **Механизм**: `read_store` по частям; `keep_aside`; `frozen`; в индексе — ошибки обхода запрещают prune и reuse.
- **Verified-by**: `harness.rs::a_state_file_that_does_not_parse_is_moved_aside_and_never_written_over`, `harness.rs::a_state_file_that_cannot_be_opened_stays_in_place_and_the_run_writes_nothing`, `harness.rs::a_file_that_cannot_be_kept_aside_is_never_written_over`, `sessions.rs::an_enumeration_error_keeps_the_files`, `sessions.rs::a_read_error_prunes_nothing`, `sessions.rs::a_walk_with_a_listing_error_is_not_reused`.
- **Метки**: D-статус: n/a (CLAUDE.md «Never», MCR-99/370) | реализация: built.

### INV-07 — Дисциплина блокировок store: ни файловой системы под замком store, ни `update` под удержанным guard'ом; memory-блокировки не держат через vault/disk/network
- **Источник**: `CLAUDE.md`, «Never»: «Never hold the store's lock in an `if let` or `match` scrutinee around `update`: the mutex is not re-entrant and the service hangs» и «Never ask the file system (is a folder there?) with the store locked: a share that went away hangs the service»; `docs/architecture/sequence-numbers.md`, «§5 Invariants» I9: «No file-system call under the store mutex but the state write, no `update` under a held guard, waiters before counting. The test flag sees only the places that ask it (`no_guard`, `held`)»; `docs/architecture/memory.md`, «Locks and the disk»: «The memory-only locks (`state`, `meta`, `names`, `unkept`, `tools`, `away`, `look`, `writer`) are never held across a vault, disk or network call. `refreshing` and `keeping` are, by design».
- **Механизм**: порядок захвата и правила `update` в `harness.rs`/`harness_seq.rs`; в `memory.rs` — явный порядок lock'ов и правило «the disk never decides who waits» (R3).
- **Verified-by**: `harness_seq.rs::publication_comes_before_the_wake_and_nothing_runs_under_the_guard`, `harness_seq.rs::a_frozen_run_writes_no_mark_and_the_epoch_continues`; для store-замка в доке (I9) упомянуты тестовые флаги (`no_guard`, `held`) — отдельного теста с таким именем не найдено; memory: `memory.rs::a_held_read_of_the_description_holds_up_no_later_sign_in`, `memory.rs::a_call_that_got_through_does_not_wait_for_a_held_token_being_written`.
- **Метки**: D-статус: n/a (CLAUDE.md «Never» + доки) | реализация: built.

## G. Принадлежность сервисам и их поверхности

### INV-12 — Slack и память принадлежат harness-сервису, никогда раннеру или приложению; политика/соединения меняет только приложение
- **Источник**: `CLAUDE.md`, «Never»: «Slack and memory belong to the harness service, never to the runner or the app. Only the app changes Slack policies or decides, and connects or disconnects memory; no agent or supervisor tool»; D14 (signed 2026-11-17): «Slack is connected natively by the harness service»; D16 (**proposed**): «Memory reaches sessions as a local MCP server, `mcr-memory`, that the harness service serves and registers for every session it starts, next to `mcr`… the tokens are held on this Mac, in the macOS Keychain, by the service alone. No token reaches a session's configuration or environment»; `docs/architecture/memory.md`: «Only the app connects, disconnects and switches… No agent or supervisor tool changes the connection»; `docs/architecture/slack.md`: «Only the app, over `control`, changes policies or decides».
- **Механизм**: весь код коннекторов в контуре `--harness`; app-команды (`slack_decide`, connect/disconnect memory) с нативными диалогами.
- **Verified-by**: специфичного теста «принадлежность» нет (структурное); смежные: `slack.rs::a_post_waits_for_the_operator_and_is_sent_once`, `harness.rs::plugin_links_ops_are_app_only_and_survive_unreadable_or_invalid_files` (та же app-only-схема для plugin links).
- **Метки**: D-статус: signed (D14) / proposed (D16) — смешанное | реализация: built (память: «D16 is unsigned; no live sign-in run» — `docs/FEATURES.md`).

### INV-13 — Сообщение доходит до сессии только от sender'а из списка канала, один раз, как inbox-данные; пост выходит только по одобрению (`allowed_by`), максимум один раз, никогда не ретраится
- **Источник**: `CLAUDE.md`, «Never»: «Slack: a message reaches a session only from a sender on that channel's list, once, as inbox data; a post goes out only when approved (`allowed_by`), at most once, never retried (D14)»; `docs/architecture/slack.md`, «Rules that must hold»: «A post goes out only in the state `approved` with `allowed_by` set… A post is sent at most once. An unanswered call leaves it `unknown`; it is then looked up in the channel's history and never sent again».
- **Механизм**: state-машина постов в `slack.rs`; «Every change is written to `slack-state.json` before it is acted on».
- **Verified-by**: `slack.rs::a_post_waits_for_the_operator_and_is_sent_once`, `slack.rs::nothing_is_sent_while_the_tokens_cannot_be_read_and_nothing_is_lost`, `slack.rs::a_store_that_locks_after_the_precheck_leaves_an_approved_post_to_go_out_later`. Тест именно «sender не из списка» в выборке не найден.
- **Метки**: D-статус: signed (D14) | реализация: built (preview; «Many paths have not been run live» — `docs/FEATURES.md`, Slack).

### INV-14 — Имя MCP-сервера памяти остаётся `mcr-memory`, никогда `memory`
- **Источник**: `CLAUDE.md`, «Never»: «Keep the MCP server name `mcr-memory`, never `memory`»; D16 (proposed; owner 2026-11-19, MCR-80): «The server is not called `memory`, a common name for a person's own MCP server that ours would replace or share its pre-approval with»; `docs/architecture/memory.md`: «The server's name stays `mcr-memory`, never `memory`».
- **Механизм**: `memory.rs`: `pub const SERVER: &str = "mcr-memory";`; pre-approval только `mcp__mcr-memory` (D16).
- **Verified-by**: специфичного теста на имя не найдено; константа + `agents.rs::only_the_harness_servers_are_pre_approved`.
- **Метки**: D-статус: proposed (D16) | реализация: built.

### INV-15 — Disconnect памяти не берёт `refreshing`, список инструментов или mutex сессии (дедлок в прошлом); состояние sign-in меняется через одну дверь; каждый кэш несёт номер sign-in
- **Источник**: `CLAUDE.md`, «Never»: «Memory: do not make `disconnect` take `refreshing`, the tool list or the session mutex (it deadlocked)»; `docs/architecture/memory.md`: «**R1, one door.** The state changes only through `Link::change`, which applies a change only under the sign-in it was made for; a clear also needs the problem to be the one it looked at» и «**R2, every cache carries its sign-in**, looked at when used, under the cache's own lock… Nothing is reset at a sign-in's end».
- **Механизм**: `Link` (`memory.rs`): одна дверь `Link::change` (R1); `Link.keeping` — «makes keeping or removing tokens one step with the look at that number. It is never held across the network» (`memory.md`); кэши (tool list, MCP session, failed start, description, vault names, unkept token) несут номер sign-in и проверяют его при использовании (R2).
- **Verified-by**: `memory.rs::the_state_changes_through_one_door` (R1), `memory.rs::a_late_answer_under_one_sign_in_leaves_the_next_ones_status_alone`, `memory.rs::a_failed_start_of_one_sign_in_is_not_given_to_the_next`, `memory.rs::a_description_held_for_one_sign_in_is_not_given_under_the_next`, `memory.rs::a_disconnect_while_the_code_is_exchanged_leaves_no_grant_behind` (R2/disconnect).
- **Метки**: D-статус: n/a (CLAUDE.md «Never» + док memory.md R1/R2) | реализация: built.

### INV-16 — Session analysis: порядок блокировок grant→index; отзыв grant'а закрывает подключённые сокеты; bridge спрашивает имя сервера до relay
- **Источник**: `CLAUDE.md`, «Never»: «Session analysis MCP: keep the grant→index lock order; revocation closes connected sockets»; `docs/architecture/session-analysis.md`: «Keep the lock order: grant, then index» и «`analysis_handshake` asks for the server's name before any line of the client's goes out, under one deadline. Otherwise a harness service could take a relayed line as a launch…»; `docs/architecture/sessions-workspace.md`: «A revoke raises `session_epoch`… Lock the grant, then the index».
- **Механизм**: `session_mcp.rs` `analysis_handshake` (один дедлайн; relay только JSON-RPC 2.0 без `op`); `session_analysis.rs` `Grant`; epoch-сброс чтений при revoke.
- **Verified-by**: `session_mcp.rs::revoke_blocks_queries_and_audits_failures_without_arguments`, `session_mcp.rs::live_socket_protocol_and_revocation`, `session_mcp.rs::service_start_enforces_socket_hygiene_and_concurrent_revocation`, `session_mcp.rs::the_bridges_question_has_one_deadline`, `session_mcp.rs::the_bridge_relays_nothing_to_a_socket_that_is_not_the_analysis_service`, `sessions.rs::event_reads_do_not_wait_for_a_writer`.
- **Метки**: D-статус: n/a (CLAUDE.md «Never» + доки) | реализация: built.

## H. Флаги фич

### INV-17 — Флаг решает, что приложение *предлагает*; он никогда не решает, что сервис *разрешает*
- **Источник**: `docs/FEATURES.md`: «A flag decides what the app **offers**: menus, tabs, rows and defaults. It never decides what the service **allows**»; `docs/architecture/features.md`, «Offers, not allows»: «A flag decides what the app offers, never what the service allows. The service still checks every profile id it gets… Any same-user program can write `features.json`. It grants no authority»; шапка `features.rs`: «Feature channels: what the app offers of a feature that is not stable yet».
- **Механизм**: `features.rs` `on`/`resolve` (порядок: previews.json → in-use → личный switch → preset); сервис независимо валидирует profile id; функция «in use» stays on под любым preset'ом.
- **Verified-by**: `features.rs::set_refuses_an_unknown_feature_and_switching_off_one_in_use`, `features.rs::what_is_in_use_stays_on_under_any_preset`, `features.rs::previews_json_still_turns_supervision_off`, `features.rs::read_capped_refuses_links_and_what_is_too_large`, `features.rs::a_file_that_cannot_be_read_is_never_written_over`.
- **Метки**: D-статус: n/a (решение owner 10 Dec 2026 в FEATURES.md) | реализация: built. Оговорка (замечание F карты): реестр формально читает чужие настройки (`crate::inference::Settings::present`, `crate::reference_links::Settings::present`, `crate::agents::adapter(adapter).envelope().channel` в `features.rs`) — это допустимо, потому что channel/badge только «предлагает» (`agents/envelope.rs`: «Its maturity, for its badge only: every installed agent is offered»); зависимость ограничена `Settings::present`/`Channel`, никогда разрешающей логикой.

## I. Контракт агента

### INV-21 — Контракт агента — данные: общий код спрашивает Envelope/`adapter(profile)`, никогда не сравнивает имена агентов
- **Источник**: `docs/architecture/agent-contract.md`, «What it does»: «Every agent program the harness hosts is one adapter (`agents.rs`, `agents/plugins/`) that declares its contract as data, one static `Envelope` (`agents/envelope.rs`). Shared code asks the envelope and never an agent's name»; `CLAUDE.md`, «Never»: «Ask `adapter(profile)`, never compare profile names; load a profile by id only, from `roles.yaml` (MCR-400)»; D7 (signed; rewritten 2026-12-10): «Each agent names its rungs in its own words; shared code compares rungs, never words»; §10 R8: «Works with any coding agent | adapter trait, terminal as the minimum | conformance test with a scripted fake CLI».
- **Механизм**: `agents/envelope.rs` `pub struct Envelope` (поля: `inventory, id, label, command, kind, screen, install, channel, signals, intake, surface, inference, history, stop`) + `pub trait Facts`; `conform`-тест со списком gaps `KNOWN`; golden record (`agents/golden.rs`).
- **Verified-by**: `agents/envelope.rs::every_adapter_meets_the_contract_but_for_its_known_gaps` (conform), `agents/envelope.rs::what_was_asked_by_name_is_a_fact_of_the_envelope`, `agents/envelope.rs::every_agent_has_the_ladder_and_no_bypass_word`, `agents/golden.rs::golden_record_of_every_adapter_is_unchanged`, `agents.rs::registry_describes_built_ins_and_plugins`.
- **Метки**: D-статус: signed (D7) | реализация: built; оговорка: «Agent contract E1–E9 … in progress (MCR-405)» (`docs/FEATURES.md`) и замечание B карты — `agents.rs` импортирует константы `harness` (`use crate::harness::{…, AGENT_SERVER, PEER_NOTE}`); граница держится данными Envelope/Launch, не изоляцией кода.

### INV-22 — Каждый запуск идёт через профиль; guard config-папки никогда не выбрасывается молча; обходных слов-runge нет; Auto отклонён до D18a; `--dangerously-bypass-hook-trust` не передаётся
- **Источник**: D7 (signed; rewritten 2026-12-10): «Every launch goes through a profile… Wherever the agent can express them, every launch carries the config folder's guard and the delivery denies, and pre-approves only the `mcr` and `mcr-memory` servers, never `supervisor` or `terminal_write`. No bypass or yolo word is ever a rung; Auto is refused in every profile until D18a»; `docs/architecture/agent-contract.md`: «A guard that can't be written refuses the launch; it's never left out in silence»; `CLAUDE.md`, «Never»: «Never pass `--dangerously-bypass-hook-trust`: it would run a project's untrusted hooks»; `agents/envelope.rs` `pub const NEVER` (`"bypassPermissions"`, `"--yolo"`, …).
- **Механизм**: `Launch::line_profile` (рендеринг из профиля, bare — из bare-профиля адаптера); `profiles::check` отклоняет `envelope::NEVER` по имени и Auto; `guarded_dir`/`launch_path`.
- **Verified-by**: `agents.rs::every_bare_launch_carries_its_guard`, `profiles.rs::check_refuses_auto_and_every_bypass_word_for_every_adapter`, `profiles.rs::auto_is_never_for_the_supervisor_or_validator_and_needs_the_app_elsewhere`, `agents/golden.rs::golden_record_of_every_adapter_is_unchanged`.
- **Метки**: D-статус: signed (D7) | реализация: built. **Флаг**: «D18a» цитируется в D7/D18 как решение, которое разрешит Auto, — строки D18a в D-таблице `AGENT_HARNESS_DESIGN.md` НЕТ (не найдено); ссылка висячая.

### INV-23 — Сервис, чей `hello` не называет `ladder`, не получает ни одного запроса, запускающего сессию
- **Источник**: `docs/architecture/agent-contract.md`, «The launch gate (`launch_gate.rs`)»: «A service whose `hello` doesn't name `ladder` gets no request that starts or restarts a session, whatever the agent, Pi and a shell included… The client works out no role or adapter for it»; `docs/AGENT_HARNESS_DESIGN.md` D7 (MCR-407).
- **Механизм**: `launch_gate.rs`: hello на том же соединении, что и запуск, и заново на каждом reconnect; один дедлайн `HELLO_WAIT` покрывает connect и всё до ответа; `runner_restart` не гейтится: «that would take away the way out of a stuck runner» (`agent-contract.md`).
- **Verified-by**: `launch_gate.rs::a_service_before_the_ladder_is_sent_no_launch_at_all`, `launch_gate.rs::a_service_that_stalls_before_its_hello_holds_no_caller`, `launch_gate.rs::a_service_that_declines_the_channel_is_refused`; hello сервиса действительно несёт `ladder` (`agents/envelope.rs`: `pub const LADDER: u32 = 1;`; `harness.rs`: комментарий «The app's gate reads this (MCR-407 P1-1): additive, never removed»).
- **Метки**: D-статус: n/a (модульный док, MCR-407; связано с D7 signed) | реализация: built. Принятый лимит: «The gate is best-effort and no wall between same-user programs (owner, 11 Dec 2026)».

### INV-29 — Запуск на endpoint никогда не уносит credentials владельца: изолированный home + allowlist-окружение + проверка конфигов выше папки сессии
- **Источник**: `docs/architecture/inference.md`, «The guarantee: transport and the starting environment (owner, 10 Dec 2026)»: «Agent MCR never sends the person's credentials to an endpoint by itself: no key, auth header or personal agent config is in the session's starting environment or its client config… So an endpoint launch is isolated instead of cleaned»; «Every key and token is the fixed word `KEYLESS`»; «The agent runs under `env -i` after the login shell's files, with the `KEPT` names… It is a list of what is kept; never turn it into a list of what is cleared».
- **Механизм**: изоляция запуска — в `agents.rs` (`Launch`/adapter): `endpoint_home` («An endpoint launch needs its own home»), `home_files`, `exec_words`/`env -i`, `endpoint_refusal`/`held_above`, `launch_line`/`IN_FOLDER` («asks `/bin/pwd -P` where it is»), `KEYLESS`; `inference.rs` — `KEYLESS` и `resolve` (какой endpoint использует запуск).
- **Verified-by**: `agents.rs::no_endpoint_launch_carries_a_credential`, `agents.rs::an_endpoint_session_gets_the_allowlist_and_its_own_home_only`, `agents.rs::a_claude_endpoint_launch_is_refused_while_a_folder_above_holds_mcp_servers_or_agents`, `agents.rs::a_codex_endpoint_launch_is_refused_while_its_project_layers_hold_a_codex_folder`, `agents.rs::an_endpoint_line_starts_in_its_checked_folder`.
- **Метки**: D-статус: n/a (решение owner в inference.md) | реализация: built (Windows отклоняет любой endpoint-запуск: `ENDPOINT_NOT_ON_WINDOWS` (`agents.rs`), MCR-424 — принятый регресс).

## J. Consent и фоновые юниты

### INV-24 — `may_manage` — единственные ворота query/install/start/replace/remove фонового юнита; не ослаблять; никакого `launchctl` в обход
- **Источник**: `CLAUDE.md`, «Never»: «Never weaken `runner::may_manage` or reach `launchctl` around it: on 17 Nov a test rewrote the live runner's LaunchAgent and ended every session»; `docs/architecture/runner.md`: «`may_manage` is the one gate to query, install, start, replace or remove a background unit. It is false in every test and for any folder but the app's own config folder».
- **Механизм**: `runner.rs::may_manage` (private fn); все операции юнитов идут через него; `stop_unit` сверяет строку `pid = N` из `launchctl print` («The `pid = N` line of `launchctl print`, at the service's own level»).
- **Verified-by**: `runner.rs::another_folder_or_a_test_never_touches_the_background_units`, `runner.rs::the_management_check_runs_in_the_bounded_start`, `upgrade.rs::another_copys_service_is_never_stopped`, `upgrade.rs::the_real_units_of_another_folder_are_left_alone`.
- **Метки**: D-статус: n/a (CLAUDE.md «Never») | реализация: built.

### INV-25 — Юнит стартует только пока `background.state` говорит `allowed`; consent никогда не ставится со страницы или по запросу агента
- **Источник**: `CLAUDE.md`, «Never»: «Never start a unit around `runner::consent`, or set the consent from the page or an agent's request»; `docs/architecture/consent.md`: «A unit starts only while `background.state` in the config folder says `allowed` (`runner::consent`). Never start a unit around this gate… The state is written only after a native dialog (`harness_background_allow`) or by the person's own stop».
- **Механизм**: `runner::consent`/`ensure_unit`; запись состояния — только нативный диалог или личный stop; «A stop records the decision first, so that nothing starts a unit meanwhile».
- **Verified-by**: `runner.rs::units_start_only_after_the_person_allowed_them`, `harness_commands.rs::the_background_question_names_where_the_units_are_stopped`, `harness.rs::idle_exit_respects_plugin_links_and_background_consent`.
- **Метки**: D-статус: n/a (CLAUDE.md «Never») | реализация: built.

## K. Сообщения между сессиями

### INV-27 — Никакой имперсонации между агентами и никаких петель: attribution по процессу, rate limits, hop count
- **Источник**: §10 R11: «No impersonation between agents, no loops | peer credentials, rate limits, hop count | impersonation and loop tests»; D5a (signed): «a hook is attributed by its process, not by the id it sends»; `docs/architecture/tools.md`, «Message loops: pair limit and hop count (MCR-296)»: «`Harness::send`, the one path of `send_message`, `ask` and `reply`, checks three limits in this order and stores nothing when one refuses: `MAX_SENT` (40 per session), `MAX_PAIR` (24 between two sessions, both directions together), both per ten minutes, and `MAX_HOPS` (8 replies in a chain)»; `docs/architecture/supervisors.md`: «`Task.by` comes from the caller's process, never from a tool argument: it decides whose inbox gets the outcome».
- **Механизм**: peer credentials (INV-04) + три лимита в `Harness::send` + операторский баннер (`tell_loop`).
- **Verified-by**: `harness.rs::a_chain_of_replies_is_refused_past_the_hop_limit_also_after_a_restart`, `harness.rs::the_loop_banner_fits_the_banner_for_each_reason`, `harness.rs::a_lead_with_executors_and_a_review_of_a_few_rounds_are_not_refused` (граница лимитов). §10-овские «impersonation … tests» как имя не найдены.
- **Метки**: D-статус: signed (D5a; R11 — требование §10) | реализация: built. Пример pair-лимита (`tools.md`, «Known limits»): «A ping-pong is refused at the pair's 25th message, with 12 sent by each side, well before `MAX_SENT`. Through `reply` it is refused at the 9th reply».

### INV-28 — Номера последовательностей ничего не решают; они только зеркалят решения сервиса; «published means written»
- **Источник**: `docs/architecture/sequence-numbers.md`, «§2»: «The numbers decide nothing. `apply_hook`, `apply_look`, `trim`, `pump`, `nudge` and `next` decide as they would without them» и «§3» D5: «Published means written… A waiter never sees a number that is not on disk»; «§5 Invariants» I1: «No decision differs from a service without numbers».
- **Механизм**: `harness_seq.rs` (`harness::seq`); pass `Store::number` после `trim` и перед `write` под guard'ом `update`; вид `seq` строится из projection («What goes out is `seq`, built from the projection (the image last written), never from the live record»); `numbers` никогда не покидает store.
- **Verified-by**: `harness_baseline.rs` (сравнение трейса с написанным до цифр — I1; один тест в файле), `harness_seq.rs::publication_comes_before_the_wake_and_nothing_runs_under_the_guard` + ещё 25 тестов в файле (всего 26).
- **Метки**: D-статус: n/a (модульный док MCR-293) | реализация: built для чисел; **потребитель не построен**: «The waiting itself is not built: `Harness::seq_wait` holds the rules of §4, and only tests call it. MCR-294 gives it a tool».

## L. Git

### INV-30 — Harness и Changes-pane запускают Git только через `git.rs`; confined-Git не стартует другую программу; под замком store — никогда
- **Источник**: `docs/architecture/supervisors.md`, «The Git runner (`git.rs`…)»: «The harness and the Changes pane run Git only through `git.rs`» и «On Unix every Git but two starts no other program: `RLIMIT_NPROC` is 0 (`confine`), and credentials the limit doesn't bind are refused (`may_run_alone`)»; «Every Git starts through `capture_git`, which refuses one without `GIT_OPTIONAL_LOCKS=0`»; «Never hold the store's lock across a call»; контекст: «A repository's configuration can name programs… Git must never start such a program as the operator, outside any sandbox».
- **Механизм**: `git.rs` (`confine`, `may_run_alone`, `capture_git`, `trusted_git` — только `usr/bin/git` из `xcode-select -p`, проверенный что его может менять только root); два unconfined-вызова («every Git but two», `supervisors.md`; один из них назван тестом `the_runners_git_starts_no_program_except_to_remove_a_worktree`).
- **Verified-by**: `git.rs::the_runners_git_starts_no_program_except_to_remove_a_worktree`, `git.rs::no_git_starts_with_optional_locks_on`, `git.rs::a_git_the_user_can_replace_never_runs`, `git.rs::a_filter_named_only_in_the_system_file_does_not_run`, `git.rs::a_hook_registered_after_the_guard_looked_does_not_run`, `changes.rs::the_pane_calls_only_subcommands_the_runner_guards`.
- **Метки**: D-статус: n/a (модульный док, MCR-194/204/243) | реализация: built (Unix confined; **Windows не confined** — принятый лимит MCR-191; «A filter or hook configured between the guard's read and Git's own can still run in the two unconfined calls, and in every call on Windows, where nothing is confined»).

## M. Плагины и поверхность

### INV-31 — Код UI-плагина получает страницу только после одобрения точных байтов, выданного в нативном диалоге из Rust; unapproved-код страницу не покидает
- **Источник**: `docs/architecture/runtime-plugins.md` (MCR-596): «Each plugin needs the person's approval in a native dialog opened from Rust (`ui_plugin_approve`); the page never grants it… An approval is the SHA-256 of the id and exact file bytes… **Rust keeps unapproved code from the page**: `ui_plugin_read` returns code only for the approved digest of the same read».
- **Механизм**: `ui_plugins.rs` (approval-файл `ui-plugin-approvals.json`, lock `ui-plugin-approvals.lock`, digest-проверка на чтение, watcher); доверенный link — отдельно и только из нативного диалога.
- **Verified-by**: `ui_plugins.rs::no_code_leaves_before_the_feature_is_on_and_the_person_approved`, `ui_plugins.rs::a_change_to_any_file_takes_the_code_back_until_it_is_approved_again`, `ui_plugins.rs::unreadable_approvals_approve_nothing_and_are_not_written_over`, `ui_plugins.rs::rejects_symlinks_escaping_plugin_or_plugins_root`.
- **Метки**: D-статус: n/a (модульный док) | реализация: built (Experimental; «A plugin runs in the window with **full app and Tauri IPC access**: no sandbox, no limits» — принятая поверхность риска, плагины работают с полным IPC).

### INV-35 — markdown-it работает с `html: false`; каждое кастомное правило renderer'а экранирует через `escapeHtml`
- **Источник**: `CLAUDE.md`, «Never»: «markdown-it runs with `html: false`; every custom renderer rule escapes with `escapeHtml`»; `docs/architecture/frontend.md`, «Shared packages»: «Markdown (`packages/reader/src/markdown.ts`): `html: false`, and every custom renderer rule escapes what it emits with `escapeHtml`».
- **Механизм**: настройка рендерера в `packages/reader` + правила экранирования; Mermaid `secure`-лист не даёт `themeCSS`/шрифтов тянуть `url()` без consent'а на images.
- **Verified-by**: `packages/reader/src/markdown.test.ts`: «markdown rendering is inert», «escapes raw HTML», «neutralizes script links», «does not load remote images until allowed»; `packages/reader/src/markdown.ts` — `html: false` и `escapeHtml` в правилах.
- **Метки**: D-статус: n/a (CLAUDE.md «Never») | реализация: built.

### INV-36 — `TerminalPane` монтируется только для сессии, которую показывает видимая панель; терминалы никогда не хранятся как сериализованный текст
- **Источник**: `CLAUDE.md`, «Never»: «Mount a `TerminalPane` only for a session a visible pane shows (MCR-139); never keep terminals as serialized text (review 17086)»; `docs/architecture/tools.md`: «Mount a `TerminalPane` only for a session a visible pane shows (MCR-139, MCR-140): one mounted hidden told the agent 80x24» и «The keep (`terminalKeep.ts`): It holds the xterm itself. Rejected: serialized text…».
- **Механизм**: `TerminalPane.tsx`/`terminalKeep.ts` во frontend; скрытая панель detachment'ится от раннера.
- **Verified-by**: `src/utils/terminalKeep.test.ts`: «keeps at most max, dropping the least recently hidden», «drops the terminals of sessions that left the list, and one it is told to forget», «does not spend a slot on a closed terminal when its pane detaches»; `src/components/TerminalPane.real.test.tsx`; прямого теста на правило монтирования (MCR-139) не найдено; rust-сторона: `runner.rs::a_view_whose_client_went_away_ends_on_a_quiet_session` (view уходит при detach).
- **Метки**: D-статус: n/a (CLAUDE.md «Never», MCR-139) | реализация: built.

## N. Сеть

### INV-20 — Сеть приложения: только updater (Homebrew, из приложения, по клику человека); больше никаких запросов кроме разрешённых изображений; никакого сетевого клиента для ticket keys
- **Источник**: `CLAUDE.md`, «Never»: «The updater (MCR-401) only asks Homebrew, from the app, and updates only on the person's click; no other network request but images the user allowed; no network client for ticket keys (MCR-24)»; `docs/architecture/backend.md`: «Other network requests of the app: none but the update check, which Homebrew makes ([consent.md](consent.md)). Don't add one without the owner's decision (MCR-24, MCR-401)»; D3a (signed 2026-11-15): «The app holds no third-party credentials: the Connections dialog (Jira, TEOB memory) is removed, ticket keys found in transcripts are shown as text».
- **Механизм**: `update.rs` (только `brew`; «An install that Homebrew did not make is never offered an update»); CSP/placeholder держит удалённые images; `reference_links` — только открытие браузера, «A click only opens the browser. The app makes no request and holds no credentials (MCR-24, D3a)» (`reference-links.md`).
- **Verified-by**: `update.rs::only_a_later_version_is_newer`, `update.rs::the_taps_notes_are_read_only_as_a_small_utf8_file`; негативный тест «никаких других сетевых запросов» не найден (структурное правило).
- **Метки**: D-статус: signed (D3a) | реализация: built.

## O. Конфигурационные файлы и оператор

### INV-33 — `auto-mode.json` и `roles.yaml` правит только оператор; ни один агентский или supervisor-инструмент не пишет роль
- **Источник**: `CLAUDE.md`, «Owner-only steps»: «Only the operator edits `auto-mode.json` and `roles.yaml` and answers permission prompts»; D18 (**proposed**): «every role is an entry of one file `roles.yaml`… The file is read as it is, with no approval… Every role still passes `profiles::check`, and no agent or supervisor tool writes a role»; `docs/architecture/auto-mode.md`: «Only the operator edits the file; each launch reads it»; `docs/architecture/profiles.md`: «No agent or supervisor tool writes a role. Only Save in the app does, on the person's click».
- **Механизм**: запись только через app-команду на клиок человека; digest последнего save хранится в secret store, не рядом с файлом (`roles::mark_known`: «Where the service keeps the digest of roles.yaml as last saved from Settings → Roles (MCR-400): in the secret store, which an agent cannot…»); `profiles::check` — allow-list, unknown-поля отклоняются.
- **Verified-by**: `roles.rs::unknown_fields_and_a_broken_file_are_refused_with_their_line`, `roles.rs::the_seed_holds_the_built_ins_but_sre_and_each_passes_the_check`, `auto_mode.rs::roots_are_off_by_default_and_canonicalized_on_both_sides`, `auto_mode.rs::rejects_home_its_ancestors_and_the_config_directory_tree`, `auto_mode.rs::a_bad_server_name_refuses_the_file`. Теста «инструмент не пишет роль» нет — отсутствие такого инструментария структурно (в MCP-поверхностях tool'ов записи ролей нет).
- **Метки**: D-статус: proposed (D18; поведение описано в profiles.md/auto-mode.md как работающее — замечание L) | реализация: built.

## P. Тестовая дисциплина

### INV-34 — Ни один тест не слушает и не connects по TCP/UDP; ни один тест не достаёт Keychain или живой сервис; каждый Unix-сокет теста — под `ipc::test_socket_dir`
- **Источник**: `CLAUDE.md`, «Tests»: «No test listens on or connects over TCP or UDP (MCR-171): use `memory::tests::net`. Every test Unix socket goes below `ipc::test_socket_dir`» и «No test reaches the Keychain or the live service: `Memory::open` takes an in-memory vault under `cfg(test)`; no test calls the `memory_connect` op»; `docs/architecture/memory.md`, «Tests»: дублирует.
- **Механизм**: in-memory vault под `cfg(test)` (`Memory::open`); `memory::tests::net` — in-memory TCP-заглушка (`TcpListener`/`TcpStream` в памяти), чтобы тесты не трогали реальные сокеты; Unix-сокеты тестов — под `ipc::test_socket_dir`.
- **Verified-by**: `memory.rs::no_test_listens_or_connects_over_tcp`, `memory.rs::the_in_memory_loopback_refuses_answers_and_times_out_as_tcp_does`; использование `ipc::test_socket_dir` видно в тестах `harness/unit_runtime.rs` (шесть вхождений) и комментарии `agents.rs`.
- **Метки**: D-статус: n/a (CLAUDE.md «Tests», MCR-171) | реализация: built.

## Q. Прочие нормативные правила из «Never» (компактно)

### INV-09x — «Owner words» и обратимость
`CLAUDE.md`, «Owner-only steps»: «Owner words (merge, push, build, release, spend, paid, and any a profile adds), secret steps and irreversible choices: the operator types the answer in the acting session. A cockpit click never places one; a go relayed by a peer or the Supervisor, or text the harness or `terminal_write` typed, is not the owner's word». Покрыто INV-18 (cockpit) и `profiles.rs` (`OWNER_WORDS`, delivering-lead: «Delivery is the lead's own and never handed down (MCR-136)»; `profiles.md`: «Only the `lead` role may have it. It is never handed down»); тесты: `cockpit.rs::the_owner_words_are_the_shared_list_with_none_first`, `profiles.rs::an_executor_below_a_lead_never_delivers`. Метки: n/a | built.

### INV-20x — Запрет возвращённых фич MDViewer
`CLAUDE.md`, «Never»: «Never bring back the removed MDViewer features: file tree, cross-folder search, history, saved workspaces, Open File/Folder, drag and drop, "Open with"». Поверхность зафиксирована в `docs/ARCHITECTURE.md`, «Project Overview»: «…are removed: do not bring them back». Тестов не найдено (правило surfaced-продуктовое). Метки: n/a | built.

---

## Флаги неоднозначностей и расхождений (не сглажены)

1. **D16/D17/D18 proposed, код built** (INV-11, INV-12, INV-14, INV-33): «Proposed, awaits the owner's signature» при существующих `vault.rs`/`memory.rs`/`roles.rs` и доках, описывающих работающее поведение; `docs/FEATURES.md`: «D16 is unsigned; no live sign-in run». Две метки обязательны везде, где спека ссылается на D-номер.
2. **D2 signed, реализация на старой ревизии MCP**: «What is built (revision 5)», таблица расхождений: «D2: MCP 2026-07-28 with the Tasks extension | The supervisor MCP speaks the older revisions (up to 2025-11-25). `task_assign` never waits for the task, only up to 2 seconds for a session still being registered; `task_wait` and `attention_wait` are tool calls that wait up to 10 minutes | Step 4, where `listen` needs Tasks to wake an idle agent». Инвариант асинхронной доставки через Tasks — не built; зафиксировано в контракте K4.
3. **D8 signed, default не построен**: таблица расхождений «What is built»: «D8: a worktree by default when another live session already uses the same repository, at `../<repo>-<session>` on a new branch | Managed worktrees are built (MCR-174; `docs/architecture/supervisors.md`, "Supervisors, executors and managed worktrees"), on request only». После close с сохранённым checkout: «After a close that kept a checkout, nobody manages it: the person removes it with `git worktree remove`» (`supervisors.md`).
4. **D18a висячая ссылка**: цитируется в D7 и D18 как условие разблокировки Auto, строки D18a в D-таблице нет (не найдено).
5. **D9 (groups) not built**: таблица расхождений «What is built»: «D9 groups | Not built | Step 4». Не инвариант — состояние; держим в поле зрения при спеках `harness-service`.
6. **§10 verified-by ≠ найденные тесты**: для R10 («update test»), R16 («zero-tolerance count stays 0»), R11 («impersonation … tests») соответствующих имён тестов в `src-tauri` не найдено; §10 — обещание/метод проверки, не ссылка на файл. В verified-by ниже каждого инварианта это отмечено явно.
7. **Замечание C**: «runner holds no policy» буквально вводит в заблуждение (импорты banner/launch_gate/upgrade) — INV-02 держит оговорку.
8. **Замечание B**: граница `agents`↔`harness` держится данными Envelope, не изоляцией импортов (`agents.rs` тянет `AGENT_SERVER`, `PEER_NOTE`, `hooks_for` из `harness`) — INV-21 с оговоркой.
9. **session-analysis docs**: `docs/FEATURES.md`, «Labels only»: «Session analysis for agents … Beta, because its docs are out of date» — доки поверхности признаны устаревшими самой feature-страницей; `docs/SESSION_ANALYSIS_MCP.md` существует (на него ссылается `session-analysis.md`), в этом проходе не читался.
10. **units/run.rs мёртв в приложении** (замечание H карты): тесты-only; статус спека `units` — built (charter/definition/delivery/skills/local) + proposed (run model). В инварианты не выносилось.

## Пробелы (честно)

- Jira (MCR-*) недоступна: утверждения, опирающиеся только на тело тикета, unverifiable (как и в capability-map §5).
- Live-поведение не проверялось; сборка/тесты не запускались.
- Frontend-тесты инвентаризированы частично: найдены `packages/reader/src/markdown.test.ts`, `src/utils/terminalKeep.test.ts`, `src/components/TerminalPane.real.test.tsx`; полная инвентаризация Vitest не проводилась.
- `docs/TESTING_PLAN.md` (упомянут в CLAUDE.md «Build and gate») не читался — реестр regression--suite за пределами `#[test]`-имён не сверялся.