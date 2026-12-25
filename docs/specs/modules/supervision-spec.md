# supervision — модульный спек (T2b, сборка 1/7)

Дата: 2026-12-26. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код — в состоянии HEAD `311675e9` (от него менялись только доки спеков: `9d2c2ab6`, `04c9bf5d`, `98f37ee8`, `e593bfe9` — все в `docs/specs/`); спеки-основы (`capability-map.md`, `contracts.md`, `invariants.md`) и спеки T0+T1+T2a (`docs/specs/modules/`) прочитаны в HEAD `e593bfe9`. Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#21, §2 шаг 23, зам. J, A), `docs/specs/contracts.md` (K15, K4), `docs/specs/invariants.md` (INV-30, INV-07; INV-09, INV-10, INV-27, INV-04).

## Что делает модуль

Дерево supervisor/executor для hosted-сессий: отношения сессий (`Tracked.supervisor`), задачи и ожидания (executor/wait/task-поверхность внутри `harness.rs`), managed Git worktrees (`worktrees.rs` — создаёт только по запросу и удаляет только те, что может опознать своими), Changes pane (`changes.rs` — read-only чтение Git-рабочего дерева одной сессии). В scope: `worktrees.rs`, `changes.rs`, executor/wait/task-поверхность внутри `harness.rs` (bind/drop_dangling/escalate_waits/executor_create/mine/under + dispatch-операции), команда `harness_changes`. Не в scope: сам Git-гейт (`git.rs` — T0, K15), harness-service целиком (T3 — поверхность живёт внутри, зам. J), policy запусков и задач (harness-service).

## Файлы и символы

- `src-tauri/src/worktrees.rs` (90465 байт, 2023 строки): шапка модуля «The harness creates linked worktrees and only removes ones it can identify as its own.»; символы: `OWNER_FILE`, `NOT_A_REQUEST`, `Request`, `Branch`, `Scratch`, `Managed`, `Fault`, `Checkout`, `Pending`, `Kept`, `MAX_DISPOSABLE`, `disposable_paths`, `NOT_A_ROOT` («worktree.repo must be the root of a Git checkout»), `operator_request`, `folder_text`, `create`, `kept_branch_note`, `REFUSES_DANGLING` (Git 2.52), `cleanup`, `remove`, `check_checkout`, `verify_owner`, `run`/`checked`; тесты: `creates_branch_at_base_and_removes_build_output_after_base_merges`, `keeps_an_unpushed_head_until_local_origin_contains_it`, `a_new_branch_needs_git_2_52`, `the_operators_request_takes_the_checked_folder_and_checks_the_pages_text`, `refuses_ambiguous_requests_paths_outside_scope_and_option_operands`.
- `src-tauri/src/changes.rs` (107403 байта, 2210 строк): шапка «The Changes pane of a hosted session (MCR-176)…»; символы: `PATCH_LIMIT`, `MAX_FILES`, `MAX_COMMITS`, `SNIFF`, `HIDDEN`, trait `Git`, `SharedGit` (`started`), `DEADLINE`, `Changes`/`Tree`/`Repo`/`Track`/`Commit`/`Side`/`File`/`Reader`, `hide`, `mark_keys`, `base64ish`, `key_body`; тесты: `the_pane_calls_only_subcommands_the_runner_guards`, `credential_lines_are_hidden_and_counted_and_the_rest_is_shown`, `a_repositorys_config_runs_no_program_while_it_is_read`, `an_untracked_link_is_listed_and_never_followed`, `a_path_swapped_after_git_listed_it_is_not_followed_and_never_waited_on`, `reading_changes_nothing_in_the_repository`.
- `src-tauri/src/harness.rs` (поверхность внутри; зам. J): `const MAX_DEPTH: usize = 5;`, `pub(crate) const MAX_EXECUTORS: usize = 12;`; `Store::bind`/`Harness::bind`, `Store::drop_dangling`, `escalate_waits`, `executor_create`, `executor_folder`, `mine`, `Store::under`; dispatch-операции: `task_assign`, `task_wait`, `task_status`, `session_status`, `session_result`, `wait_register`, `wait_resolve`, `executor_create`, `executor_end`, `session_forget`; поле `Tracked.supervisor: Option<String>`.
- `src-tauri/src/harness_commands.rs`: команда `harness_changes` (MCR-176); диалог New agent — `worktrees::operator_request` (MCR-233).

## Контракт

Прямой контракт: **K15** (Git-гейт ↔ supervision/harness; стороны `git` ↔ `supervision` ↔ `harness-service`). Текут **данные**: guarded-вызовы Git (`capture_git`), результаты команд; **управление**: `git.rs` — единственные ворота Git для harness и Changes-pane. Этот модуль — потребитель ворот: Changes pane вызывает только guarded-подинструкции (`rev-parse`, `symbolic-ref`, `merge-base`, `log`, `status`, `diff`). Смежный: **K4** (MCP-поверхность — сторона `supervision`: task-инструменты `task_assign`/`task_wait`/`task_status` для супервайзеров). Текст K15/K4 не дублирую. Зависимости по карте: `git` (T0), `harness-service` (T3, поверхность внутри; зам. J).

## Инварианты

По K15: **INV-30** (harness и Changes-pane запускают Git только через `git.rs`; confined-Git не стартует другую программу; под замком store — никогда), **INV-07** (дисциплина блокировок: ни файловой системы под замком store, ни `update` под удержанным guard'ом). По K4: **INV-09** (prompts отвечает только человек), **INV-10** (`terminal_write` никогда не pre-approved), **INV-27** (нет имперсонации/петель), **INV-04** (идентичность из ядра). Только ссылки, текст не дублирую.

## Поведение (доки + код)

- `docs/architecture/supervisors.md`, `Store::bind`: «`Store::bind` sets the relation of a session that exists: no self, no circle, at most `MAX_DEPTH` levels and `MAX_EXECUTORS` each. A launch sets it in the new record and repeats the depth and width checks, and a restart carries the relation over to the new id: change the checks in both places.»
- `docs/architecture/supervisors.md`, `canBeEnded`: «`canBeEnded` is a hint (MCR-702): never a need, and nothing ends by it.»
- `docs/specs/capability-map.md` §3 #21, `docs/architecture/supervisors.md`: «A session can work for another: `Tracked.supervisor` names the session it works for … An executor, or a session the operator starts, can get a Git worktree of its own that the harness makes and later removes (`worktrees.rs`, MCR-174, MCR-233)».
- `docs/AGENT_HARNESS_DESIGN.md`: D15 (Signed 2026-11-17); D8 (worktree) — таблица расхождений: «The default of D8 is not built» (цитата по §3 #21 карты).
- `src-tauri/src/changes.rs`, шапка модуля: «The Changes pane of a hosted session (MCR-176): its branch and head, the commits ahead of and behind the base, what is not committed, and a diff per file. Read only: nothing here stages, commits, discards or fetches.» и «Git runs as the operator and outside any agent's sandbox, in a repository an agent can write to.» и «One read describes one head: HEAD, the base and the upstream are resolved to shas once, and every later call names those shas, so an agent that commits during the read cannot mix two heads in one answer.»
- `src-tauri/src/harness_commands.rs`, doc `harness_changes`: «The Changes pane of a session (MCR-176): what its git work tree holds against the base, read only (`changes::read`). The folder is the runner's record of the session. … The runner is asked without being started: with no runner there is no session.»
- `src-tauri/src/worktrees.rs`, doc `operator_request`: «The operator's request from the New agent dialog (MCR-233), in the shape `create` takes from an agent. `repo` is the folder the app checked, never a path the page names.»
- `src-tauri/src/worktrees.rs`, комментарий перед созданием ветки: «A new branch is created here, not by `worktree add -b`, which runs `git branch` as a child: so every step that updates a ref or the index runs alone on Unix and starts no hook registered in configuration» — ветка через `update-ref`, не через `worktree add -b` (MCR-243).
- `docs/specs/contracts.md`, K15 (цитаты сверены на HEAD `311675e9`): «The harness and the Changes pane run Git only through `git.rs`, whose module and function docs hold most of its reasons»; «Every Git starts through `capture_git`, which refuses one without `GIT_OPTIONAL_LOCKS=0`.»; «Never hold the store's lock across a call.»
- `docs/architecture/supervisors.md`, примечание к D8: «D8 ("a human or supervisor action, never automatic") is read narrowly: the removal follows the person's click on Close session, without a second question. It covers sessions an agent started, because their creator can't end them once they are forgotten.»

## Метки

- D-статус: **signed** (D15 — Signed 2026-11-17; D8 — Signed 2026-11-13, но «The default of D8 is not built» — таблица расхождений; флаг ниже).
- Реализация: **built** (`worktrees.rs`, `changes.rs`, executor/wait/task-поверхность в `harness.rs` существуют; ярлык ≠ факт реализации — зам. L).

## Флаги и пробелы

1. **Зам. J (карта)**: executor/wait/task-поверхность живёт внутри `harness.rs` (39 156 строк, один файл под 6+ доками) — «модуль» здесь doc-граница, не файловая; кандидат на Future-PR — вынос (не выполнять в этом слайсе).
2. **Двойная нумерация карты**: §1/§3 дают #21 модулю `supervision`, а §2 порядок сборки шаг 21 — `session-analysis` (шаг 22 — `app-counters`, шаг 23 — `supervision`). Зафиксировано как есть; этот спек использует # из §1 для id и шаг из §2 для порядка.
3. **D8 default not built**: таблица расхождений «The default of D8 is not built»; worktrees создаются только по запросу (MCR-233, диалог New agent).
4. **Принятый лимит K15**: на Windows ничего не confined — «A filter or hook configured between the guard's read and Git's own can still run in the two unconfined calls, and in every call on Windows, where nothing is confined (MCR-191)» (contracts.md K15). Контракт не заявляет confined-Git на Windows.
5. **Changes pane read-only**: «Read only: nothing here stages, commits, discards or fetches» (шапка `changes.rs`); строки диффа в форме учётных данных скрываются через `secret_shape` — правило модуля, не INV.
6. **canBeEnded — подсказка** (MCR-702), никогда не требование — `supervisors.md`.
7. Jira (MCR-*) недоступна: утверждения по телам тикетов unverifiable. Live-поведение не проверялось; сборка/тесты не запускались.