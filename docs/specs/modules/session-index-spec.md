# session-index — модульный спек (T1, сборка 3/6)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и `docs/architecture/` — в состоянии, сверенном capability-map (HEAD `311675e9`; код не менялся до `9d2c2ab6`). Спеки-основы (`capability-map.md`, `contracts.md`, `invariants.md`) и спеки T0 — новые файлы дерева спеков, прочитаны в текущем HEAD `9d2c2ab6`. Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#10, §2 T1, зам. I, K), `docs/specs/contracts.md` (K6), `docs/specs/invariants.md` (INV-05, INV-16, INV-32).

## Что делает модуль

Инкрементальный индекс локальных транскриптов: Claude Code, Codex, Qwen Code и Antigravity — из JSONL-файлов; OpenCode — из его собственной SQLite-БД (транскрипт-файлов у OpenCode нет). SQLite-чекпойнты и события (`session_db.rs`), grant и команды (`session_commands.rs`), read-only discovery памяти (`session_memory.rs`), общие правила форм и файлов (`transcripts.rs` — переиспользуются адаптерами через re-export в `agents.rs`). Индекс read-only: «No credential/config files, symlinks, or transcript writes». Потребители цифр и списков: Live/Journal/Usage (frontend через backend-commands) и сервер анализа (лан `session-analysis`, K6).

## Файлы и символы

- `src-tauri/src/sessions.rs`:
  - `PARSER_VERSION` (`u32 = 10`), `SCAN_REUSE` (1500 мс), `LARGE_CONTEXT` (200 000);
  - `Usage`, `Event`, `ToolFact`, `Context`, `Listed`, `StartParts`, `Session`, `Indexed`, `Snapshot`, `ScanCounters`, `published`, `digest`;
  - `Index` (`shared`, `counters`, `knows_directory`, `summaries`, `analysis_coverage`, `analysis_events`, `cached_events`, `memory_events`, `detail`, `summary_of`, `stats_of`, `source`, `scan`, `scan_where`, `events_before`, `open_cache`, `clear_cache`);
  - подмодули через `include!`: `pub mod antigravity { include!("sessions/antigravity.rs"); }`, `pub mod opencode { include!("sessions/opencode.rs"); }`, `pub mod live { include!("sessions/live.rs"); }`;
  - `mod tests`.
- `src-tauri/src/sessions/antigravity.rs`: `db_path`, `Summary`, `finished`, `decode_file_uri`, `parse_db_time`, `load_summaries`, `lookup_summary`, `list_subagent_summaries`, `strip_user_request_tags`.
- `src-tauri/src/sessions/opencode.rs`: `PROVIDER` (`"opencode"`), `store_path`, `key`, `is_key`, `Row`, `list`, `Indexed::opencode`, `Indexed::read_opencode`, `test_store`, `mod tests`.
- `src-tauri/src/sessions/live.rs`: `revision_prefix`, `Cursor`, `Page`, `live_page`, `mod tests` (перестроение транскрипта Live-чтения: «Codex v2 inferred exits from stdout and v3 lost pending namespaces»).
- `src-tauri/src/session_db.rs`: `Database` (`open` — readonly/immutable, `batch`, `execute`, `rows`, `transaction`).
- `src-tauri/src/session_commands.rs`: `SessionState`, `session_access`, `SnapshotSince` (`stamp`, `since`), `JournalSince`, `MAX_PICKED` (200), `named`, `session_memory_access`, тестовые модули (`grant_tests`, `memory_window_tests`, `picked_tests`).
- `src-tauri/src/session_memory.rs`: `MemoryItem`, `Catalog`, `MemoryDocument`, `catalog`, `read`, `mod tests`.
- `src-tauri/src/transcripts.rs`: `Records` (`Claude` (default), `Codex`, `Qwen`, `Antigravity`), `is_uuid`, `qwen_conversation`, `qwen_chat_file`, `qwen_chat_id`, `qwen_person`, `antigravity_transcript_rel`, `antigravity_transcript_id`, `antigravity_transcript_file`, `mod tests`.

## Контракт

Граница с потребителем: **K6** («MCP-поверхность session-analysis ↔ индекс сессий», contracts.md). Стороны: `session-analysis` ↔ `session-index` (`sessions.rs`). Текут **данные** — read-only запросы к индексу разговоров; **управление** — grant (нативный диалог, только на этот запуск приложения), порядок блокировок grant→index, отзыв grant'а закрывает сокеты. Текст K6 не дублирую; сторона session-analysis — лан T2, её спек отдельный.
Вторая сторона границ — grant'ы путей (`Access.session_workspace` — нативный grant, indep. от `agent_workspace`/`session_memories`): выдача путей — лан `backend-commands` (K3, INV-05); здесь индекс — получатель и потребитель grant-состояния (`session_access`, `session_memory_access`).

## Инварианты

По K6 несёт: **INV-16** (порядок блокировок grant→index; отзыв grant'а закрывает подключённые сокеты), **INV-32** (генеральных document-reads для транскриптов не давать; статус, выведенный из файлов, не показывать как verified liveness), **INV-05** (пути выдаются только из Rust по действию пользователя; страница путь не grants). Только ссылки, текст не дублирую. Прямого собственного INV у модуля в SPEC-invariants нет (честно) — правила индекса (не выбрасывать историю, дедупликация, транзакция чекпойнта) зафиксированы в `sessions-workspace.md` как правила доки, не как INV.

## Поведение (доки + код)

- `src-tauri/src/sessions.rs`, шапка модуля: «Local transcript index. No credential/config files, symlinks, or transcript writes.»
- `docs/architecture/sessions-workspace.md`, «What it does»: «`sessions.rs` is the incremental index of the local transcripts of Claude Code, Codex and Qwen Code, with OpenCode's sessions read from its database (`sessions/opencode.rs`). `session_db.rs` keeps checkpoints and events in SQLite.» и «`session_commands.rs` holds the grant and the commands. The same figures feed Live's rows … and the analysis server».
- `docs/architecture/sessions-workspace.md`, «Access»: «`Access.session_workspace` is a native grant of its own, independent of `agent_workspace` and of `session_memories`. Never grant general document reads for transcripts.» и «`session_memory.rs` finds memory only in fixed places and checks each read again.» и «An agent's status inferred from its files is never shown as verified liveness.»
- `docs/architecture/sessions-workspace.md`, «The index»: «Never discard history when a folder can't be listed: any error in the walk keeps it from pruning and from being reused (MCR-370). Only a folder or a store that is absent has no sessions.»; «Deduplicate usage by response, also over a restart. Cache tokens are part of the input and reasoning is part of the output, never extra totals.»; «Checkpoint and events are committed in one transaction. Events and parser maps stay in SQLite and load on demand; a summary carries no activity text.»; «Database work runs on blocking threads only.»; «`PARSER_VERSION` is raised only when a second read repairs stored figures: it reads every user's whole history again.»
- `src-tauri/src/sessions.rs`, doc `PARSER_VERSION`: «10 separates message mentions from tool output for Profile, including earlier messages outside the recent event window. Bumping this rebuilds the stored figures from every transcript once.»; doc `SCAN_REUSE`: «How long a complete walk of the transcript folders answers the scans after it (MCR-332): the Journal, the Live list, the stats pane and the analysis scanner each ask for a walk on their own timers.»; doc `shared`: «The app's index: scans within `SCAN_REUSE` of a complete walk reuse it, and it publishes its counters (MCR-332).»
- `docs/architecture/sessions-workspace.md`, «The index»: «`opencode.rs` is taken in with `include!`, because the examples take `sessions.rs` by `#[path]`, where a child module's file is looked for elsewhere.» — код: три `include!` (см. «Файлы и символы»); doc-комментарий к `pub mod opencode`: «Included, not a file module: the examples take this file by `#[path]`, where a child module's file would be looked for elsewhere».
- `src-tauri/src/sessions/antigravity.rs`, шапка: «Antigravity's session metadata and transcripts (`~/.gemini/antigravity-cli`). Each conversation writes JSONL records at `brain/<uuid>/.system_generated/logs/transcript_full.jsonl`, while titles, workspace URIs, parent links and live run state sit in `conversation_summaries.db`. Both are read-only here.»; doc `load_summaries`: «Missing or unreadable databases return an empty map so file-only indexing still works.»
- `src-tauri/src/sessions/opencode.rs`, шапка: «OpenCode's sessions in the index. OpenCode writes no transcript file: its conversations, token counts and tool calls are rows of its own SQLite store (`~/.local/share/opencode/opencode.db`, OpenCode 2.4.5). Each of its sessions is one `Indexed` entry like a transcript's, so History, the Live list's pick and the Usage pane read the same `Session` for every agent.» и «The entry's key (its `source`) is the store's path and the session's id, `<store>#<id>`: a row of a database, not a file.» и «The store is opened read-only and is never written.»; doc `store_path`: «`XDG_DATA_HOME` and `OPENCODE_DB` move it for OpenCode; the index does not follow them».
- `docs/architecture/sessions-workspace.md`, «OpenCode»: «A store that can't be read, or a symlink, is an error that keeps OpenCode's indexed sessions and no others. One without this reader's tables (before 2.x) has no sessions and is no error.» и «A message still being written ends the read, unless a complete response follows it.»
- `src-tauri/src/session_db.rs`, шапка: «Synchronous facade for the SQLite worker, called only on blocking threads.»
- `src-tauri/src/session_memory.rs`, шапка: «Read-only memory discovery. Every file read is revalidated against fixed memory locations.»
- `src-tauri/src/transcripts.rs`, шапка: «The transcript formats the parsers read, and the file rules they share (MCR-287). Kept apart from `agents.rs` so the index examples can include it without the harness: `agents.rs` re-exports it, and the app's index (`sessions.rs`) reads the same rules the adapters do.»; код — `sessions.rs`: `use crate::transcripts::{antigravity_transcript_id, qwen_chat_id, qwen_person, Records};`
- `docs/specs/contracts.md`, K6 (сторона индекса): «grant (нативный диалог, только на этот запуск приложения), порядок блокировок grant→index, отзыв grant'а поднимает `session_epoch` и закрывает сокеты»; `docs/architecture/sessions-workspace.md`, «Live conversation»: «A revoke raises `session_epoch`, so that a quick new grant can't revive a read that was under way. Lock the grant, then the index.»

## Метки

- D-статус: **n/a** (модульный док `sessions-workspace.md`; D-решения, привязанного к модулю, нет).
- Реализация: **built**.

## Флаги и пробелы

1. **Зам. K карты подтверждена кодом**: `sessions.rs` использует `include!` вместо обычных mod-модулей (три вхождения: `sessions/antigravity.rs`, `sessions/opencode.rs`, `sessions/live.rs`); файловая граница не является обычной rust-модульной. Причина в коде и доке: примеры берут `sessions.rs` через `#[path]`. Структура зафиксирована как есть; спеки/инструменты, ориентированные на mod-декларации, с реальностью разойдутся.
2. **Расхождение док↔код по списку агентов**: grounding-цитата `sessions-workspace.md` называет «Claude Code, Codex and Qwen Code» + OpenCode, но в коде полноценный ридер Antigravity (`sessions/antigravity.rs`, `Records::Antigravity`, правила `antigravity_transcript_*` в `transcripts.rs`), и capability-map (#10) перечисляет «Claude/Codex/Qwen/Antigravity/OpenCode». Док отстает от кода — флагую, не сглаживаю.
3. **`transcripts.rs`, `session_db.rs`, `session_memory.rs` — без выделенных модульных доков** (capability-map §5 — в списке без доков; зам. I). Grounding: шапки кода + `sessions-workspace.md`. Статус этих трёх файлов как частей границы — built по коду, но doc-покрытие косвенное.
4. **OpenCode — известные лимиты зафиксированы**: `XDG_DATA_HOME`/`OPENCODE_DB` индекс не отслеживает (док + doc `store_path`); ключ `<store>#<id>` — строка БД, не файл («nothing may open it as a path», `sessions-workspace.md`); валидность до 2.x БД («before 2.x has no sessions and is no error»).
5. **Сторона K6 (session-analysis) — лан T2**: grant/lock-order/revocation-pоведение специфицирует спек `session-analysis`; здесь зафиксирована только сторона индекса (поверхности `analysis_coverage`/`analysis_events`/`cached_events`, `session_epoch` — через цитату доки).
6. **`PARSER_VERSION = *** при bump'е перестраивает figures всей истории каждого пользователя** (doc + правило доки) — это дороговизна, зашитая в контракт версии; не дефект, но факт, который спека фиксирует явно.