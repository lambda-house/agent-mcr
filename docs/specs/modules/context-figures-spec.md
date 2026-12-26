# context-figures — модульный спек (T1, сборка 5/6)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и `docs/architecture/` — в состоянии, сверенном capability-map (HEAD `311675e9`; код не менялся до `9d2c2ab6`). Спеки-основы (`capability-map.md`, `contracts.md`, `invariants.md`) и спеки T0 — новые файлы дерева спеков, прочитаны в текущем HEAD `9d2c2ab6`. Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#12, §2 T1), `docs/architecture/context.md`, `docs/specs/contracts.md` (прямого K нет — см. флаги), `docs/specs/invariants.md` (прямого INV нет — см. флаги).

## Что делает модуль

Цифры контекста сессии — размер, кэш, раунды, токены — из транскрипта, парсером только для чисел: «numbers only, in memory only». Читает транскрипты сам harness-сервис (свой парсер, `transcript_stats.rs`), не использует индекс приложения и его парсер (`sessions.rs`). Файловый confinement: пути открываются только как regular files, через дескрипторы, никогда не следующий symlink (`open_confined`); путь считается годным только если файл называет conversation сессии и лежит внутри реальной транскрипт-папки агента (`locate`, `real_root`). Один воркер (`Contexts`) читает по срезу, least-recently-served first; запрос ждёт не дольше бюджета, никогда не на файловом I/O под мьютексом.

## Файлы и символы

- `src-tauri/src/transcript_stats.rs` (единственный файл модуля):
  - `MAX_TURNS` (10 000), `MAX_MODEL`;
  - `Stats` (`new(records)`, `row`, `input_equivalent`, `figures`) — figures на запись: токены, cache, время; `input_equivalent` — для Claude/Codex («Tokens in Claude Code's units»);
  - `Figures` (`new`, `add`);
  - `Follow` (чтение по срезу: `next`, `take`, `more`);
  - `Want`/`Found`/`Answer` (запрос/ответ/итог), `Contexts` (`new`, `ask`, `follows`, `real_root`, `below`, `open_confined`, `open_regular`, `jsonl_files_until`), `locate`;
  - `mod tests`.
- Зависимости от данных (не кода индекса): `crate::agents::Records` (реэкспорт `transcripts.rs` — файлы модуля `session-index`), `crate::agents::is_uuid`, `crate::transcripts::{qwen_chat_id, antigravity_transcript_id, antigravity_transcript_rel}`. `use crate::sessions` в файле нет.

## Контракт

**Прямого контракта в `contracts.md` для границы context-figures нет (честно)** — K1–K17 не покрывают эту границу; consumer — `harness-service` (цифры несут `whoami`/`session_status`/`overview`), но спецификация consumer-стороны — лан harness-service. Близжайший зафиксированный факт — правило чтения файлов: файл открывается только как regular file, confinement через `open_confined`; это правило модуля, не INV.
Зависимости (карта #12: session-index, agent-contract) реализованы **через данные, а не через код**: формат записей — `Adapter::records`/`Records` (правилы shared-файлов — `transcripts.rs`, re-export в `agents.rs`) и `is_uuid`; индекс приложения (`sessions.rs`) не используется («It never uses the app's index or its parser»).

## Инварианты

**Прямого INV у модуля нет (честно).** Правила минимизации данных («Numbers, in memory only. Never keep a prompt, title, folder, ticket key, or the name of a tool, skill or agent…») — правила модуля в `context.md`, не инвариант SPEC-invariants. Смежный принцип — INV-32 (статус из файлов ≠ verified liveness) — относится к стороне анализа/Live; этот модуль показывает только цифры, не liveness-статус (проверка: в коде и доке нет liveness-утверждений). Только ссылка.

## Поведение (доки + код)

- `src-tauri/src/transcript_stats.rs`, шапка модуля: «What the harness service reads of a hosted session's transcript for its context figures (MCR-149): numbers only, in memory only. It is not the app's index (`sessions.rs`), whose parser and stored history it leaves alone. Files are opened only as regular files, through descriptors that never follow a symlink (`open_confined`), because a hosted agent can report any path, a named pipe or a linked folder included.»
- `docs/architecture/context.md`, «What it does»: «The harness service reads the transcripts itself, with a parser for numbers only (`transcript_stats.rs`). It never uses the app's index or its parser, so a change here doesn't reset the app's history.» и «The record format is the adapter's (`Adapter::records`): Claude Code, Codex and Qwen Code … Sessions of other agents have no figures.» и «Figures are shown per session in the panel header, as part of who the service is in `whoami`, on the Live rows (`context_parts.ts`) and in the cockpit's own context card.»
- `docs/architecture/context.md`, «What is kept»: «Numbers, in memory only. Never keep a prompt, title, folder, ticket key, or the name of a tool, skill or agent. The one string is the latest model name, cut to `MAX_MODEL`; response ids are kept as hashes.»
- `docs/architecture/context.md`, «How it's read»: «No file is read on a request's thread. One worker (`Contexts`) reads what was asked for in slices, the least recently served first, so one long transcript keeps no other waiting. A request waits at most `CONTEXT_BUDGET`, on a condition variable and never on a file. Never hold the map's lock across file I/O.» и «A hosted agent can report any path, so a path counts only when the file names the session's conversation and lies inside the agent's real transcript folder (`locate`). `open_confined` opens each folder from the root down without following a link, so neither a swapped link nor a named pipe leads anywhere.»
- `docs/architecture/context.md`, «What is counted»: «A response counts once, though it is recorded in several rows; a repeated row moves no time. Cached tokens are part of the input and reasoning is part of the output: never add them again.» и «Token counts are the agent's own, read from the transcript, never estimated (MCR-149). A session that reports none has no token figures.»
- `docs/architecture/context.md`, «Known limit»: «a person whose `~/.claude` is a link gets `context: null` (`real_root`). Ended and forgotten sessions have none either.»
- `src-tauri/src/transcript_stats.rs`, doc `open_confined`: «on unix every folder from `/` down, the root included, is opened with `O_DIRECTORY | O_NOFOLLOW` from the one before it, and the file with `O_NOFOLLOW | O_NONBLOCK`, then checked with `fstat` to be a regular file. A symlink anywhere on the way, also one swapped in after the path was looked at, fails the open; a named pipe never makes it wait.»; doc `open_regular`: «no symlink, named pipe or device, whose opening or reading could wait for good.»; doc `locate`: «It must name the session's conversation (its file name ends with the conversation id) and lie inside the real location of its agent's transcript folder… in a walk that follows no symlink and stops at `deadline`. `open_confined` looks again, through the descriptors.»
- `src-tauri/src/transcript_stats.rs`, doc `MAX_TURNS`: «Response times and deduplication keys kept per session: a response's repeated rows (its content blocks, a repeated `token_count`) come within a few rows of each other, so dropping old keys loses no deduplication in practice»; doc `Contexts`: «read by one background thread and never on a request's thread: a request says what it wants, waits at most its budget for the worker (on a condition variable, never on a file) and takes the last figures read to the end, saying whether they are current. The map's lock is never held across file I/O.»
- `docs/architecture/context.md`, «Fresh recommendations»: «For an executor (a session with a supervisor that leads none), it lists the limits of rules 11 and 13 of the comms contract that the session breaks: `REUSE_ROUNDS`, `REUSE_IDLE_MS`, `ROUND_TURNS`, `ROUND_MS` and any compaction. It is null for other sessions, and while the figures aren't complete.» и «Not built (MCR-150): limits in the profiles, rule 13's 3 hours of work, and the same answer at `task_assign`.»

## Метки

- D-статус: **n/a** (MCR-149; модульный док `context.md`; D-решения, привязанного к модулю, нет).
- Реализация: **built**.

## Флаги и пробелы

1. **Расхождение док↔код по списку агентов**: `context.md` говорит «Claude Code, Codex and Qwen Code… Sessions of other agents have no figures», но в коде есть `Records::Antigravity` и `antigravity_row` (`transcript_stats.rs`), и правила Antigravity в `transcripts.rs`; кроме того, `input_equivalent` null'ится и для Antigravity (`!matches!(self.records, crate::agents::Records::Qwen | crate::agents::Records::Antigravity)`), а док говорит только «It is null for Qwen Code, whose models were not studied». Док отстает от кода — флагую, не сглаживаю.
2. **Зависимости карты vs реальность кода**: capability-map (#12) перечисляет зависимости session-index и agent-contract; док — «It never uses the app's index or its parser». Расхождения нет: зависимость идет через shared-данные (`Records`/`is_uuid`/правила `transcripts.rs` — файлы лана session-index, re-export в `agents.rs`), а не через код индекса; `use crate::sessions` в `transcript_stats.rs` отсутствует (проверено grep). Формулировка «зависит от session-index» верна только на уровне формата данных — фиксирую явно.
3. **Прямого K/INV нет (честно)**: contracts.md не содержит контракта для этой границы; invariants.md — прямого INV. Правила модуля (numbers only, never keep prompt/title/…, confinement) — из `context.md`, не из SPEC-invariants. Дублировать их как «инварианты» нельзя — это правила доки.
4. **OpenCode/Pi/Shell цифр не имеют** (нет варианта `Records`) — согласуется с «Sessions of other agents have no figures», кроме Antigravity (см. флаг 1).
5. **`freshRecommended` — правила 11 и 13 comms-контракта**, не построено полностью (MCR-150) — состояние зафиксировано как факт, не как дефект спеки.
6. **Выделенного модульного дока у `transcript_stats.rs` как файла нет** — модуль покрыт `docs/architecture/context.md` (модульный док capability-map §3 #12). Doc-gap не объявляю; `transcripts.rs` (зависимость) — в списке без доков карты §5, см. спек session-index, флаг 3.