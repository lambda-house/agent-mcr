# socket-identity — модульный спек (T0, сборка 1/7)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и доки в состоянии, сверенном в capability-map (HEAD `311675e9`). Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#1, §2 T0), `docs/specs/contracts.md` (K8), `docs/specs/invariants.md` (INV-04, INV-27, INV-34).

## Что делает модуль

Определяет, кто стоит по другую сторону локального сокота, по данным ядра, а не по словам вызывающего; плюс общий IPC-пластинг: UDS-алиасы (Listener/Stream), deadline-ограниченный построчный ввод-вывод и приватные файлы/каталоги для всех локальных сокетов приложения.

## Файлы и символы

- `src-tauri/src/peer.rs`:
  - `Peer` (`open`, `same_user`, `is_this_program`, `ancestor_among`/`ancestry`);
  - `Ancestry` (`Found`/`Outside`/`Unknown`), `Unreadable` (`Foreign`/`Failed`);
  - `walk_depth` (обход родословной, глубина `0..32`), `walk_ancestry` (cfg(test));
  - `credentials` — macOS: `getpeereid` + `LOCAL_PEERPID`; другие Unix: `SO_PEERCRED`/`ucred`;
  - `same_user`, `pid`, `parent`, `program`, `current_exe`, `is_this_program`;
  - `created_before`/`accept_time` (FILETIME, защита от PID-reuse — Windows), `parse_peer_pid` (разбор `WSAIoctl(SIO_AF_UNIX_GETPEERPID)`);
  - Windows-модуль `win` (`Peer`, `open_error`, `Owner`).
- `src-tauri/src/ipc.rs`:
  - `Listener`/`Stream` — алиасы: `std::os::unix::net` на Unix, `uds_windows` на Windows;
  - `write_line` (MCR-337), `LATE`;
  - `TimedRead` (+ impl для `Stream`), `read_line_by`, `read_buffered_line_by`;
  - `connect_by` (неблокирующий connect с повтором по дедлайну), `write_by`, `write_line_by`, `no_time_limit`;
  - `private_dir`/`private_file` (Unix: права; Windows: DACL), `is_socket`;
  - `FullListener`, `test_full_listener`;
  - тестовые хелперы: `TEST_SOCKETS`, `test_socket_base`, `test_socket_dir`, `test_pair`.

## Контракт

Прямой контракт: **K8** («Идентичность сокета ↔ все локальные сокеты», contracts.md). Стороны: socket-identity ↔ harness-service, runner, memory-service, session-analysis (все локальные сокеты: `runner.sock`, MCP-сокеты, control). Текут **данные** — то, что ядро сообщает о peer-соединении (peer credentials, обход родословной); **управление** (допуск) остаётся потребителям: `Runner::trusts`, `Harness::who`, «tools that refuse». Текст K8 не дублирую.

## Инварианты

Несёт: **INV-04** (идентичность сокета только из ядра; id и пути вызывающего не believed), **INV-27** (нет имперсонации; attribution по процессу), **INV-34** (каждый Unix-сокет теста — под `ipc::test_socket_dir`). Только ссылки, текст не дублирую.

## Поведение (доки + код)

- `src-tauri/src/peer.rs`, шапка модуля: «Who is on the other end of a local socket, as the kernel reports it.» и «Every process here runs as the same user, so these checks are not a wall between that user's programs: a program that sets out to pass them can (it can hand a connection to a process that does pass). They keep a hosted agent from reaching the sockets with one plain command, and they are the only source of a caller's identity: nothing a caller says about itself is believed.»
- `docs/architecture/runner.md`, «Socket callers (`peer.rs`)»: «Identity comes from the kernel only: the peer's process, its program file and its parent chain. Never trust an id a caller sends. These checks fail closed and are no wall between programs of the same user; don't describe them as one.» и «The runner answers anything but `hello` only to this program outside every live session (`Runner::trusts`): typing into a terminal answers its prompts, and `spawn` runs a command outside every sandbox.»
- `CLAUDE.md`, «Never»: «Never trust an id or path a caller sends: socket identity comes from the kernel (`peer.rs`); paths are granted only from Rust on a user action. These checks fail closed and are no wall between same-user programs; don't describe them as one.»
- `src-tauri/src/runner.rs`, doc-комментарий перед `Runner::trusts`: «Terminals are driven only by Agent MCR itself: the app and the harness service. A hosted session, or any other program, gets nothing but `hello`…» — доверие = `peer.is_this_program()` + `peer.ancestor_among(&children) == Ancestry::Outside` (вне живых сессий).
- `src-tauri/src/ipc.rs`, шапка: «Cross-platform Unix-domain socket aliases and private-file helpers.»
- `src-tauri/src/ipc.rs`, `write_line`: «Write `value` as one JSON line, compact JSON and `\n`, in ONE `write_all` (MCR-337).» — один syscall на строку вместо тысяч (причина: runner `list`-replyWas тысячи системных вызовов при `writeln!` на unbuffered-сокете).
- `src-tauri/src/ipc.rs`, `read_line_by`: «One line from `stream`, read byte by byte so nothing after it is taken, at most `most` bytes, and whole by `deadline`.» — дедлайн покрывает и медленный поток ответа; `LATE` = «no answer in time».
- `src-tauri/src/ipc.rs`, `connect_by`: «A blocking connect has no time limit of its own: on Linux it waits on a listener whose queue is full for as long as that listener stays (MCR-407 review rounds 8 to 10, P2). This one does not block: one that has to wait is asked again, each time by the path, until the deadline, so a service that takes the path's place is reached by the next ask.»
- `src-tauri/src/ipc.rs`, `private_dir` (Unix): «Create `path` if needed and restrict it to the current user» (режим `0o700`); `private_file` (Unix): «Restrict an existing file or socket to the current user» (`0o600`); Windows-ветка `private_file`: «Verify an existing file or socket has a protected user-only DACL, without repairing» — проверяет, не чинит.
- `src-tauri/src/ipc.rs`, `test_pair`: пара создаётся через listener в папке теста, «so no test socket is named outside the test's own folder: on Windows `Stream::pair` names one in the system's temp folder (MCR-407 review round 7, P3-9)».
- Потребители (код): `runner.rs::Runner::trusts` (всё кроме `hello` — только этой программе вне сессий), `harness.rs::Harness::who` (hook засчитывается сессии, от которой происходит процесс), `session_mcp.rs` (`Peer::open(...).is_some_and(|p| p.same_user())`), `harness.rs` (supervise-путь: `peer::Peer::open`).

## Метки

- D-статус: **signed** (D5a, D13 — через K8).
- Реализация: **built**.

## Флаги и пробелы

1. **ipc.rs шире имени способности**: модуль несёт не только идентичность, но и общий IPC-пластинг (алиасы Listener/Stream, `write_line` MCR-337, deadline-чтения, приватные файлы, тестовые сокеты). Capability-map (#1) относит к socket-identity оба файла; спек фиксирует этот scope как есть, не сглаживает.
2. **Выделенного модульного дока нет**: grounding — шапки кода + раздел «Socket callers» в `runner.md` + `CLAUDE.md` (capability-map §3.1, §5: ipc частично через WINDOWS_PORT.md/runner.md). `docs/WINDOWS_PORT.md` — план, реализованный (замечание P карты); как описание текущего состояния не брал.
3. **Не стена между программами одного пользователя**: проверки fail-closed, но «are no wall between same-user programs; don't describe them as one» (CLAUDE.md; шапка peer.rs). Контракт K8 этого и не заявляет.
4. **Windows**: принят остаточный риск pid-гонки (D13, через K8); `created_before`/`accept_time` — защита от PID-reuse; `parse_peer_pid` обрабатывает quirks `afunix.sys` (`rc = 0` при `bytes_returned = 0`).
5. **INV-34 в коде**: `TEST_SOCKETS = "/tmp/agent-mcr-sockets"` (cfg(test, unix)) — «short, because a socket path holds about 100 bytes», и та же папка, где Codex-сессия под auto-mode root может биндить сокеты (`agents::CODEX_SOCKETS`).
6. **Прямого doc-раздела о границе peer/ipc нет**: владение `socket()`/`SERVICE`-контрактом между upgrade и harness-service не зафиксировано в доках (замечание N карты, K11) — к socket-identity напрямую не относится, но соседний пробел, упоминаю для полноты.
