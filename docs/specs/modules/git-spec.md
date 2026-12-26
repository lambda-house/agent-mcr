# git — модульный спек (T0, сборка 5/7)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и доки в состоянии, сверенном в capability-map (HEAD `311675e9`). Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#5, §2 T0), `docs/specs/contracts.md` (K15), `docs/specs/invariants.md` (INV-30, INV-07).

## Что делает модуль

Локальный Git с дедлайном и лимитом на каждый поток вывода; единственные ворота Git для harness и Changes-pane. На Unix большинство операций только читают и идут «alone» (не могут запустить ни одной программы); два исключения (`worktree remove`, `worktree add` на Git <2.44) идут под `-c`/`GIT_CONFIG_*` guard'ами.

## Файлы и символы

- `src-tauri/src/git.rs`:
  - `Error` — `OutputLimit { limit }`, `Other(io::Error)`;
  - `run(cwd, args, timeout, max_output)` / `run_from(cwd, config_from, args, timeout, max_output)` — требуют абсолютный cwd («requires an absolute working directory»); один дедлайн на весь вызов, taken once как instant;
  - `version(cwd, timeout)`, `parse_version`;
  - `capture_git(command, deadline, max_output)` — «the one place every Git process starts»; отказывает без `GIT_OPTIONAL_LOCKS=0`;
  - `capture` — дедлайн проверяется прямо перед spawn;
  - `runs_alone(args, git, deadline)`, `writes_head_in_a_child` (Git <2.44), `version_of`;
  - `confine` (Unix: `RLIMIT_NPROC=0`; на Linux ещё `no_new_privs`), `may_run_alone` (отказ uid 0 / capabilities), `privileged`;
  - `trusted_git` (macOS: `usr/bin/git` папки `xcode-select -p`, только root может менять; никогда системный `/usr/bin/git`), `git_program`, `XCODE_SELECT`, `ADMIN_GID`, трейт `Files`;
  - `OPTIONAL_LOCKS`, `ALONE` (`core.preloadIndex=false`, `index.threads=1`, `checkout.workers=1`).

## Контракт

Прямой контракт: **K15** («Git-гейт ↔ supervision/harness», contracts.md). Стороны: git ↔ supervision (`worktrees.rs`, `changes.rs`) ↔ harness-service. Текут **данные** — guarded-вызовы Git (`capture_git`), результат команд; **управление** — `git.rs` единственные ворота Git для harness и Changes-pane; каждый запуск с `GIT_OPTIONAL_LOCKS=0`; на Unix confined (`RLIMIT_NPROC` 0, `confine`) + `may_run_alone`; под замком store — никогда. Текст K15 не дублирую.

## Инварианты

Несёт: **INV-30** (harness и Changes-pane запускают Git только через `git.rs`; confined-Git не стартует другую программу; под замком store — никогда), **INV-07** (дисциплина блокировок). Только ссылки, текст не дублирую.

## Поведение (доки + код)

- `src-tauri/src/git.rs`, шапка: «Run local Git operations with a deadline and a cap on each output stream.» и «On Unix most operations here only read: plumbing, `config`, `status`, `diff`, `log`. Their Git runs alone (`runs_alone`): it may start no program at all, no filter driver, textconv, external diff, gpg, fsmonitor, hook, alias or Git subcommand, whatever the configuration says when Git reads it. So a driver written into a shared `.git/config` or `info/attributes` after the guards below looked at the configuration cannot run there (MCR-194).»
- `docs/architecture/supervisors.md`, «The Git runner (`git.rs`, MCR-194, MCR-204, MCR-243)»: «The harness and the Changes pane run Git only through `git.rs`, whose module and function docs hold most of its reasons»; «Every Git starts through `capture_git`, which refuses one without `GIT_OPTIONAL_LOCKS=0`. Otherwise the `git status` of a remove writes the index and fires `post-index-change`.»; «On Unix every Git but two starts no other program: `RLIMIT_NPROC` is 0 (`confine`), and credentials the limit doesn't bind are refused (`may_run_alone`).»; «One deadline per call, taken once and passed on as an instant, never as a duration: a call held up between two steps must not get a second budget.»; «Never hold the store's lock across a call.»
- `src-tauri/src/git.rs`, `capture_git`: «Starts a Git of the runner (`local_command`): the one place every Git process starts, its scans and version reads included. It refuses one whose optional locks are not off (review 18100): an unconfined Git (`worktree remove`, every Git on Windows) must not write the index unasked, as an unforced remove's `git status` would and so fire `post-index-change` for a hook registered after the scan (MCR-204).»
- `src-tauri/src/git.rs`, `run_from`: «One deadline for the whole call, taken once: the lookup of Git, its check and every Git start get this instant, never a duration, and `capture` checks it right before each spawn.»; «Even the guard's own config reads run alone» (вызов `may_run_alone` до всего остального).
- `src-tauri/src/git.rs`, шапка про Windows: «Windows confines nothing: every operation runs as with the guards only, through Git for Windows' launcher (`git.exe` on PATH), as before. Its confinement and the race above, for filters and hooks, are MCR-191.»
- `src-tauri/src/git.rs`, шапка про system config: «The system configuration is read as Git reads it (MCR-194: Git for Windows keeps `core.autocrlf=true` there). Whoever can write it can replace Git itself; the name scan sees its filters too, and on Unix the operations that run alone start no program it names.»
- `src-tauri/src/git.rs`, `trusted_git`: «`developer`'s `usr/bin/git`, if only root can change what runs there (MCR-243): with every link resolved it is still `usr/bin/git` of that folder, it is a regular file, and it and every folder above it are owned by root, writable by neither group nor others, and carry no ACL.» и «Invariant: never the system's `/usr/bin/git`, Apple's stub, which runs what xcrun's per-user cache names.»
- `src-tauri/src/git.rs`, шапка, known limit: «Known limit, failing closed: on Linux, with `core.ignorecase=true` and 4,000 index entries or more, Git builds its name hash with worker threads, which the process limit refuses, and a confined `status` fails (the worktree is kept, the pane shows an error). Tracked on MCR-191.»
- Потребители (код/тесты): `worktrees.rs`, `changes.rs` ( Changes pane — «the_pane_calls_only_subcommands_the_runner_guards», INV-30 verified-by), `harness.rs` (executor-поверхность, замечание J карты).

## Метки

- D-статус: n/a (модульный док `supervisors.md`; MCR-194/204/243 — через K15).
- Реализация: **built** (Unix confined; Windows не confined — принятый лимит MCR-191).

## Флаги и пробелы

1. **Принятый лимит (не баг)**: «A filter or hook configured between the guard's read and Git's own can still run in the two unconfined calls, and in every call on Windows, where nothing is confined» (K15 flag; шапка git.rs: «A driver configured between that read and Git's own can still run for them, at a session's end (tracked on MCR-191)»). Контракт не заявляет confined-Git на Windows.
2. **Linux known limit, failing closed**: `core.ignorecase=true` + ≥4000 index entries → confined `status` fails; worktree kept, pane shows error (шапка; MCR-191).
3. **trusted_git доверяет локальной установке инструмента**: «This trusts the local tool installation: nothing pins the file until exec, so root and an unsandboxed admin are trusted through every later spawn, and the stub is known by its canonical path only, not by device and inode» (doc `trusted_git`). `/Applications` writable by `admin` group — единственное исключение (там живёт Xcode).
4. **Модульный док живёт в `supervisors.md`**, а не в отдельном файле: «whose module and function docs hold most of its reasons» — большинство причин в шапках/доках самого `git.rs`; спек намеренно их не дублирует, а ссылается.
5. **Два unconfined-вызова на Unix**: `worktree remove` (запускает `git status` для своей dirty-проверки) и `worktree add` на Git <2.44 (пишет новый HEAD через child) — задокументировано в шапке и `supervisors.md`; гонка guard-read → Git-read для них открыта (MCR-191).
