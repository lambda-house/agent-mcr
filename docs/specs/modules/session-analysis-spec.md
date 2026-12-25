# session-analysis — модульный спек (T2b, сборка 2/7)

Дата: 2026-12-26. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код — в состоянии HEAD `311675e9` (от него менялись только доки спеков: `9d2c2ab6`, `04c9bf5d`, `98f37ee8`, `e593bfe9` — все в `docs/specs/`); спеки-основы (`capability-map.md`, `contracts.md`, `invariants.md`) и спеки T0+T1+T2a (`docs/specs/modules/`) прочитаны в HEAD `e593bfe9`. Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#22, §2 шаг 21, зам. K), `docs/specs/contracts.md` (K6, K8), `docs/specs/invariants.md` (INV-16, INV-32, INV-05; INV-04, INV-27, INV-34).

## Что делает модуль

Read-only MCP-запросы к индексу conversation: ограниченный query-слой (`session_analysis.rs`), MCP-сервер + Unix-сокет (в том числе на Windows) + stdio-мост `--mcp` (`session_mcp.rs`), grant и сканер (`session_analysis_commands.rs`). Работает поверх того же индекса, что и страница (`session-index`, T1). В scope: query-слой (выборка, evidence, cursor, cohort-сводка, facts), grant (нативный диалог, только этот запуск приложения), revocation, сокет-гигиена и peer-проверка, мост. Не в scope: сам индекс и его скан (`session-index` — T1), идентичность сокета как таковая (`socket-identity` — T0), документация поверхности `docs/SESSION_ANALYSIS_MCP.md` (в этом проходе не читался — флаг ниже).

## Файлы и символы

- `src-tauri/src/session_analysis.rs` (46240 байт, 951 строка): шапка «Shared, bounded read-only query layer for desktop and MCP. Never scans transcripts.»; символы: `Grant` (`permits`, `key`), `Cohort`, `Args`, `select`, `evidence`, `cursor`, `event_window`, `ToolStats`, `Facts`, `facts`, `cohort_summary`, `query`, `tools`; использует `crate::sessions::{digest, Event, Index, Session}`; тесты: `pagination_scope_evidence_and_revocation_are_enforced`, `correlates_deduplicates_and_preserves_unknown_outcomes`, `directories_do_not_leak_sessions_that_moved_outside_scope`, `skill_observations_do_not_claim_causality_or_historical_versions`, `an_append_ends_the_cursor`, `restart_reuses_facts_and_generation_and_event_window_is_not_usage_window`.
- `src-tauri/src/session_analysis_commands.rs` (4175 байт, 109 строк): шапки модуля нет (файл начинается с `use` — флаг ниже); символы: `AnalysisState`, `analysis_access`, `revoke_analysis`, `enable_analysis`, `run_session_analysis`, `start_scanner`.
- `src-tauri/src/session_mcp.rs` (48189 байт, 1037 строк): шапка «Local MCP transport. The bridge never opens the index or starts another app.»; символы: `MAX_MESSAGE`, `read_frame`, `Server`, `Protocol::dispatch`, `Service` (`status`, `ingestion_error`, `revoke`, `call`, `start`, `serve_stream`, `bridge`, `bridge_stream`), `IDENTIFY`, `ANALYSIS_NAME`, `PROBE_ID`, `PROBE_WAIT`, `analysis_handshake`, `mcp_frame`, `not_sent`, `bridge_io`; сокеты: `sockets: Mutex<std::collections::BTreeMap<u64, crate::ipc::Stream>>`; peer-проверка: `crate::peer::accept_time()`, `crate::peer::Peer::open(&stream, accepted_at).is_some_and(|p| p.same_user())`; тесты: `revoke_blocks_queries_and_audits_failures_without_arguments`, `the_bridge_relays_nothing_to_a_socket_that_is_not_the_analysis_service`, `the_bridges_question_has_one_deadline`, `service_start_rejects_symlink_parent`, `live_socket_protocol_and_revocation`, `service_start_enforces_socket_hygiene_and_concurrent_revocation`.

## Контракт

Прямой контракт: **K6** (session-analysis ↔ session-index; стороны — эти три файла ↔ `sessions.rs`). Текут **данные**: read-only запросы к индексу разговоров; relay только строк JSON-RPC 2.0 без `op`. **Управление**: grant (нативный диалог, только на этот запуск приложения), порядок блокировок grant→index, отзыв grant'а поднимает `session_epoch` и закрывает сокеты, handshake спрашивает имя сервера до любой строки клиента. Текст K6 не дублирую. Смежный: **K8** (socket-identity ↔ session-analysis — сторона одного из локальных сокетов): идентичность peer'а из ядра (`Peer::open(...).same_user()`), тестовые сокеты под `ipc::test_socket_dir`. Зависимости по карте: `session-index` (T1), `socket-identity` (T0).

## Инварианты

По K6: **INV-16** (порядок блокировок grant→index; отзыв grant'а закрывает подключённые сокеты; bridge спрашивает имя сервера до relay), **INV-32** (статус, выведенный из файлов, не показывать как verified liveness), **INV-05** (пути — grant'ы из Rust по действию пользователя). По K8: **INV-04** (идентичность сокета только из ядра), **INV-27** (нет имперсонации), **INV-34** (тестовый Unix-сокет — под `ipc::test_socket_dir`). Только ссылки, текст не дублирую.

## Поведение (доки + код)

- `docs/specs/capability-map.md` §3 #22, `docs/architecture/session-analysis.md`: «`session_analysis.rs` is the bounded query layer, `session_mcp.rs` the MCP server, its Unix socket (also on Windows) and the `--mcp` stdio bridge, and `session_analysis_commands.rs` the grant and the scanner».
- `docs/specs/contracts.md`, K6 (цитаты сверены на HEAD `311675e9`), `docs/architecture/session-analysis.md`: «Local MCP clients can query the app's index of conversations, read only.» и «`analysis_handshake` asks for the server's name before any line of the client's goes out, under one deadline. Otherwise a harness service could take a relayed line as a launch…».
- `CLAUDE.md`, «Never» (через K6): «Session analysis MCP: keep the grant→index lock order; revocation closes connected sockets»; `docs/architecture/sessions-workspace.md`: «A revoke raises `session_epoch`… Lock the grant, then the index».
- `src-tauri/src/session_analysis.rs`, шапка: «Never scans transcripts» — query-слой отвечает из опубликованного индекса, транскрипты не открывает.
- `src-tauri/src/session_mcp.rs`, шапка: «The bridge never opens the index or starts another app» — мост ретранслирует байты между stdio-клиентом и Unix-сокетом, сам индекс не открывает и приложение не запускает.
- `docs/architecture/session-analysis.md`, скан индекса (MCR-332): «The counters for `app_counters` are published after each scan and read without the index lock.» — мост к спеку app-counters.
- `docs/FEATURES.md`, «Labels only»: «Session analysis for agents (Settings → Session access → Agent access): Beta, because its docs are out of date. Its switch is in the shared journal package, which is changed upstream first.»
- `src-tauri/src/session_mcp.rs`, тесты: `the_bridge_relays_nothing_to_a_socket_that_is_not_the_analysis_service` — мост не ретранслирует ничего на сокет, который не сервис анализа; `the_bridges_question_has_one_deadline` — вопрос handshake под одним дедлайном.

## Метки

- D-статус: **n/a** (K6: модульные доки + `CLAUDE.md`; решений D-таблицы контракт не цитирует).
- Реализация: **built**; канал — **Beta** (`docs/FEATURES.md`: «Beta, because its docs are out of date» — ярлык ≠ факт реализации, зам. L).

## Флаги и пробелы

1. **`docs/SESSION_ANALYSIS_MCP.md` не читался в этом проходе** — существует (на него ссылается `session-analysis.md`), «не прочитано» говорится прямо (флаг K6 в contracts.md; раздел «Пробелы» contracts.md).
2. **Доки поверхности признаны устаревшими самой feature-страницей** (`docs/FEATURES.md`: «Beta, because its docs are out of date») — цитаты доков о поведении поверхности читать как doc-состояние на HEAD, не как verified live.
3. **Зам. K (сторона session-index)**: `sessions.rs` использует `include!` (`sessions/antigravity.rs`, `sessions/opencode.rs`, `sessions/live.rs`) — файловая граница не обычная mod-граница; этот спек фиксирует только сторону session-analysis, структура индекса — в спеке session-index (T1).
4. **Мост может вести на другой сервер**: `--mcp <path>` accepts any socket path; защитой служит `analysis_handshake` (имя сервера до первой строки клиента, один дедлайн) — код и тесты выше; доки это описывают, live не проверялось.
5. **K8-оговорка**: peer-проверки fail-closed, но «are no wall between same-user programs» (CLAUDE.md через K8) — контракт не заявляет изоляцию.
6. **Известные лимиты (session-analysis.md, не построено)**: «Live can miss in-place edits outside the first 4,096 and last 256 indexed bytes even if the file also grows (MCR-500).»; «An analysis cursor stays valid in three cases where it shouldn't: … (MCR-373).»; «ReFS has 128-bit file ids, so the 64-bit index isn't guaranteed to be unique there.»; «`sessions_snapshot_since` has no caller in the page.»
7. **`session_analysis_commands.rs` без шапки модуля** — grounding по символам и doc-строкам команд; расхождение с конвенцией «шапка описывает модуль» зафиксировано как есть.
8. Jira (MCR-*) недоступна; live-поведение не проверялось; сборка/тесты не запускались.