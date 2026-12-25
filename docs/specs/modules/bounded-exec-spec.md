# bounded-exec — модульный спек (T0, сборка 3/7)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и доки в состоянии, сверенном в capability-map (HEAD `311675e9`). Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#3, §2 T0), `docs/specs/contracts.md`, `docs/specs/invariants.md`.

## Что делает модуль

Запуск программы с дедлайном, который покрывает и вывод (Unix only): программа идёт в собственную группу процессов, которая убивается, когда закончился лидер или вышло время; ни один поток не остаётся ждать на трубе, которую держит потомок.

## Файлы и символы

- `src-tauri/src/bounded.rs`:
  - `Fault` — `NotStarted`, `Timeout { out }` (out — что stdout дал до дедлайна);
  - `Ran` — `success`, `out` (не более `max_output` байт);
  - `run(argv, cwd, env, until, max_output) -> Result<Ran, Fault>` — `process_group(0)`, stdin/stderr null, stdout piped + `O_NONBLOCK` + poll; `killpg` при завершении лидера и по дедлайну;
  - `leader_ended(pid)` — pub(crate), `waitid` с `WEXITED | WNOHANG | WNOWAIT` (без reap); платформа-зависимый доступ к pid (`si_pid()` на Linux, поле на других);
  - тесты: `the_deadline_covers_output_and_the_whole_group`, `output_past_the_limit_is_cut`.
- `src-tauri/src/main.rs`: `#[cfg(unix)] mod bounded;` — модуль объявлен только на Unix.

## Контракт

Прямого контракта в `contracts.md` **нет** (честно: K1–K17 не покрывают bounded-exec). Это библиотека-утилита; контракт с потребителями — тип `Result<Ran, Fault>` и фиксированные слова каждого потребителя. Потребители (capability-map §2 + код): `auto-mode` (#16: `codex_sockets.rs` — MCR-162, `codex_review.rs`), `consent-install` (#25: `agent_check.rs`), плюс `plugin_links.rs` (`probe_login_shell_env`) и `ui-plugins` контур. Пример: `codex_sockets.rs` — «`bounded::run` with this check's fixed words for its two faults» (`Timeout` → `TIMEOUT`, `NotStarted` → `NOT_STARTED`).

## Инварианты

Прямого INV в `invariants.md` нет (честно). `git.rs` (INV-30) имеет свой `capture` с дедлайном — это отдельный модуль, не потребитель bounded.rs; смешивать нельзя.

## Поведение (доки + код)

- `src-tauri/src/bounded.rs`, шапка: «A program run with a deadline that covers its output too (Unix only). The Codex socket check (MCR-162) and the welcome card's agent check (MCR-251 S2) both run the person's login shell, whose startup files may leave a child behind that holds the pipe open or never ends: here the program runs in a process group of its own, which is killed when the leader ends or the time is up, and no thread is left waiting on a pipe.»
- `src-tauri/src/bounded.rs`, `run`: «Runs `argv` in a process group of its own and gives up at `until`, output included: the group is killed when the leader ends or the time is up, and nothing is left waiting on a pipe a descendant keeps open».
- `src-tauri/src/bounded.rs`, `Fault::Timeout`: «The deadline came first; the whole group was killed. `out` is what stdout gave before that: a caller that trusts only whole lines it can recognise may still use them, any other caller ignores it» — частичный вывод на усмотрение потребителя: `agent_check.rs::check_in` — «The PATH line may have come before the deadline, from a shell whose startup left a process holding stdout: a whole line with this nonce counts».
- `src-tauri/src/bounded.rs`, `leader_ended`: «Whether the process `pid` has ended, without reaping it» — после завершения лидера группа убивается («What it left behind goes with it, so the pipe closes»).
- Тест `the_deadline_covers_output_and_the_whole_group`: потомок, держащий трубу после лидера, убивается с группой; тот, что переживает дедлайн, отрезается по нему; «The environment and folder are the session's» (env/cwd — сессионные).
- Тест `output_past_the_limit_is_cut`: «Output past the limit is not kept, and the run still ends».

## Метки

- D-статус: n/a (решения D-таблицы не касаются; модульного дока нет).
- Реализация: **built** (Unix only; на Windows модуль не объявлен).

## Флаги и пробелы

1. **Выделенного дока нет** (capability-map §3.3: «доков нет (не найдено)»; §5 — bounded в списке модулей без доков). Grounding — только шапка кода и тесты; статус спека — built по коду, doc-gap по докам.
2. **Unix only**: `#[cfg(unix)] mod bounded;` — на Windows способности нет; Windows-ветки потребителей (например, `#[cfg(windows)]` в `codex_review.rs`) её не используют. Scope фиксирую честно.
3. **max_output режет сбор, не запуск**: при переполнении чтение останавливается (`eof = true`), но группа всё равно убивается по дедлайну/лидеру — лимит не сокращает время жизни программы. Наблюдаемая семантика кода, не дефект.
4. **No INV/K** — честно; способность тонкая (один pub fn + два типа), без собственной security-границы.
5. **`Fault::Timeout { out }` — lossy UTF-8** (`String::from_utf8_lossy`): потребитель, trusts only whole lines, должен сам проверять целостность (дока этого не обещает).
