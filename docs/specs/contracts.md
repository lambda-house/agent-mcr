# SPEC-contracts — Agent MCR: контракты границ между модулями

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream`, HEAD `311675e9` (read-only; `git status --short` — пусто). Сборка/тесты не запускались — анализ статический.

База: `capability-map-draft.md` (32 способности, id стабильны; замечания §4 A–P) и `invariants-draft.md` (INV-xx).

Правила этого документа:
- Контракт **ссылается** на инварианты (INV-xx из SPEC-invariants) и **не дублирует** их текст — несомые инварианты перечислены ссылками.
- Цитаты — дословно, ссылка = путь + заголовок/символ (номера строк не используются).
- У каждого контракта, где применимо, ДВЕ метки: **D-статус** (signed/proposed/n/a) и **реализация** (built/proposed/planned) — ярлык ≠ факт реализации (замечание L карты).
- Неоднозначности не сглаживаются: спорные места вынесены в «Флаги» контракта и в раздел «Флаги» внизу (по замечаниям B, C, D, E, F, H, I, K, N, O карты).
- «Не найдено» говорится прямо.

Принятые ранее решения (не флагуются): `harness_commands.rs` отнесён к `backend-commands` (пользователь подтвердил); владелец спека install-check = `consent-install` (поведение), `agent-contract` цитирует только данные Envelope (`Install`).

## Сводная таблица (контракт → стороны → несомые инварианты)

| K | Контракт | Стороны (способности) | Несомые инварианты |
|---|---------|------------------------|--------------------|
| K1 | Envelope как данные контракта агента | agent-contract ↔ harness-service | INV-21, INV-22, INV-23, INV-29 |
| K2 | Протокол runner ↔ harness | runner ↔ harness-service | INV-01, INV-02, INV-03, INV-08, INV-23 |
| K3 | IPC backend-commands ↔ frontend | backend-commands ↔ frontend | INV-05, INV-18, INV-31, INV-35, INV-36, INV-17 |
| K4 | MCP-поверхность инструментов (`mcr`) ↔ агенты | harness-service ↔ agent-contract, supervision | INV-09, INV-10, INV-27, INV-04 |
| K5 | MCP-поверхность памяти (`mcr-memory`) | memory-service ↔ agent-contract, work-graph | INV-12, INV-14, INV-15, INV-11, INV-07 |
| K6 | MCP-поверхность session-analysis ↔ индекс | session-analysis ↔ session-index | INV-16, INV-32, INV-05 |
| K7 | vault ↔ держатели секретов | secret-store ↔ slack, memory-service, profiles-roles | INV-11, INV-13, INV-33 |
| K8 | Идентичность сокета ↔ все локальные сокеты | socket-identity ↔ harness-service, runner, memory-service, session-analysis | INV-04, INV-27, INV-34 |
| K9 | profiles ↔ inference | profiles-roles ↔ inference | INV-22, INV-29, INV-33 |
| K10 | Реестр фич ↔ потребители | features ↔ agent-contract, inference, reference-links | INV-17 |
| K11 | upgrade/consent ↔ harness-service | consent-install ↔ harness-service | INV-20, INV-24, INV-25 |
| K12 | Клик cockpit / hold баннера ↔ harness | cockpit, banner-hold ↔ harness-service, frontend | INV-18, INV-19, INV-08, INV-09x |
| K13 | typing-holds (doc-only) ↔ harness/runner | typing-holds ↔ harness-service, runner, frontend | INV-08, INV-03, INV-26 |
| K14 | units ↔ harness-service | units ↔ harness-service | INV-24, INV-25 |
| K15 | Git-гейт ↔ supervision/harness | git ↔ supervision, harness-service | INV-30, INV-07 |
| K16 | Slack ↔ harness-service | slack ↔ harness-service, backend-commands | INV-13, INV-11, INV-12 |
| K17 | plan-first (doc-only) ↔ агенты | plan-first ↔ agent-contract, profiles-roles, features | INV-17, INV-22 |

---

## K1 — Envelope как данные контракта агента (замечание B)

- **Стороны**: `agent-contract` (`agents.rs`, `agents/plugins/*`, `agents/envelope.rs`) ↔ `harness-service` (`harness.rs`).
- **Данные vs управление**: текут **данные** — статический `Envelope` (`agents/envelope.rs::pub struct Envelope`; поля `inventory, id, label, command, kind, screen, install, channel, signals, intake, surface, inference, history, stop`) и `Launch` (рендеринг строки запуска); управление (какой ранг, какой guard) выражено **через эти данные**: общий код спрашивает `adapter(profile)`, никогда не сравнивая имена агентов.
- **Несомые инварианты**: INV-21 (контракт = данные), INV-22 (запуск через профиль, без обходных слов), INV-23 (launch gate по `ladder`), INV-29 (изоляция endpoint-запуска).
- **Статус**: D-статус: signed (D7) | реализация: built (оговорка: «Agent contract E1–E9 … in progress (MCR-405)» — `docs/FEATURES.md`).
- **Цитаты**: `docs/architecture/agent-contract.md`, «What it does»: «Every agent program the harness hosts is one adapter (`agents.rs`, `agents/plugins/`) that declares its contract as data, one static `Envelope` (`agents/envelope.rs`). Shared code asks the envelope and never an agent's name»; `CLAUDE.md`, «Never»: «Ask `adapter(profile)`, never compare profile names; load a profile by id only, from `roles.yaml` (MCR-400)».
- **Флаги (замечание B карты)**: граница держится **данными, не изоляцией кода** — взаимные импорты через границу: `agents.rs`: «`use crate::harness::{claude_file_names, claude_mcp, claude_plugin, claude_settings, hooks_for, Resumable, Subagent, AGENT_SERVER, PEER_NOTE};`»; встречно `harness.rs`: «`use crate::agents::{adapter, is_uuid, known_adapter, …, Launch}`». Доки держат их раздельно, код — нет. Кандидат на вынос констант (`AGENT_SERVER`, `PEER_NOTE`) в общий constants-модуль — future-PR, не сейчас (рекомендация карты B). Per-module спек `agent-contract` обязан зафиксировать: единственная точка связности с сервисом — `Envelope`/`Launch` (данные).

## K2 — Протокол runner ↔ harness (замечание C)

- **Стороны**: `runner` (`runner.rs`, `agent-mcr --runner`) ↔ `harness-service` (`harness.rs`).
- **Данные vs управление**: текут **данные протокола** — JSON-строки по `runner.sock` (`hello`, `list`, `attach`, `type`, `look`, `snapshot`, `replay`), кадры не короче `FRAME_MIN` (1024 байта), версия `PROTOCOL` (приложение говорит N−1), счёт входных клавиш (`view_inputs`/`input_mark` → `keys_so_far` в `list`-строке); **управление** (policy, tasks, hooks, launch-решения) раннеру не принадлежит — «Policy is the service's».
- **Несомые инварианты**: INV-01 (агенты переживают приложение), INV-02 (раннер не держит policy/MCP/SQLite), INV-03 (аддитивность PROTOCOL), INV-08 (ввод под hold), INV-23 (launch gate в `hello`).
- **Статус**: D-статус: signed (D1 — разделение процессов; D7 — лестница) | реализация: built.
- **Цитаты**: `docs/architecture/runner.md`, «What it does»: «It runs outside the app's process tree, so agents outlive the app» и «It holds no policy, MCP or SQLite, because its crash or restart ends every hosted session: keep it small and change it rarely. Policy is the service's (`--harness`, harness-service.md)»; `docs/architecture/runner.md`, «The protocol»: «A frame is never shorter than `FRAME_MIN` (1,024 bytes; `frame`, and `unframe` in `utils/harness.ts`)»; `CLAUDE.md`, «Never»: «Change the runner `PROTOCOL` only additively: the app speaks N−1».
- **Флаги (замечание C карты)**: «no policy» означает «нет policy-решений», а не изоляцию импортов: `runner.rs` вызывает `crate::banner::only_reports(bytes)`, `crate::launch_gate::HELLO_WAIT`, `crate::upgrade::version()/build()`; встречно `banner.rs` использует `runner::random_id`. Launch gate (лестница MCR-407/D7) документирован внутри `agent-contract.md` («## The launch gate (`launch_gate.rs`)»), а его код стоит в hello-пути раннера — doc-модуль одного класса касается протокола другого. Спека `runner` должна перечислить легальные утилитарные связи (hello-wait, version strings, only_reports) отдельно от инварианта «no policy», чтобы будущий PR не «чинил» это как нарушение.

## K3 — IPC backend-commands ↔ frontend (замечание O)

- **Стороны**: `backend-commands` (`main.rs`, `harness_commands.rs` — отнесение к `backend-commands` принято пользователем) ↔ `frontend` (`src/utils/harness.ts`, `src/utils/commands.ts`, `src/components/*`).
- **Данные vs управление**: текут **данные команд и событий** Tauri (команды, события вроде `PLUGINS_POLICY_EVENT`, кадры ≥ `FRAME_MIN`); **управление доступом** — grant'ы путей (`Access`/`AccessState`) выдаются только из Rust по действию пользователя; нативные диалоги открываются из Rust; страница путь не grants.
- **Несомые инварианты**: INV-05 (пути только из Rust), INV-18 (клик cockpit — только id), INV-31 (одобрение UI-плагина — нативный диалог из Rust), INV-35 (markdown инертен), INV-36 (монтирование `TerminalPane`), INV-17 (флаги фич только «предлагают»).
- **Статус**: D-статус: n/a (модульные доки `backend.md`, `runner.md`) | реализация: built.
- **Цитаты**: `docs/architecture/backend.md`, «The allowlist (`Access`, `AccessState`)»: «Paths are granted only from Rust, on a user action: the folder picker (`pick_directory`), a link confirmed in a native dialog (`follow_local_link`) and an opened memory. Never grant a path because the page names it»; `docs/ARCHITECTURE.md`, «Module map»: «`src/`: `components/` (`LiveWorkspace`, `TerminalPane`), `utils/harness.ts` (IPC), `utils/commands.ts` (every command and shortcut…)»; `docs/architecture/runner.md`: «`harness_commands.rs` is the app's side; `TerminalPane.tsx` draws».
- **Флаги (замечание O карты)**: `harness_commands.rs` (3473 строки) — по доке «app's side» раннера, по коду вторая командная поверхность после `main.rs`; взаимен с `ui-plugins`: `ui_plugins.rs` вызывает `crate::harness_commands::confirmed(...)`, а `harness_commands.rs` — `crate::ui_plugins::PLUGINS_POLICY_EVENT` и `is_valid_plugin_id`. Выбор владельца (`backend-commands`) зафиксирован решением пользователя; цитата `runner.md` приведена выше для прозрачности.

## K4 — MCP-поверхность инструментов (`mcr`) ↔ агенты

- **Стороны**: `harness-service` (поверхность инструментов: `mcr`-сервер, task-инструменты, `terminal_write`, сообщения) ↔ `agent-contract` (hosted-агенты), `supervision` (супервайзеры).
- **Данные vs управление**: текут **данные tool-вызовов и результатов** (задачи, сообщения, статусы); **управление** (кто и что может запускать/писать) принадлежит сервису: prompts отвечает только человек, `terminal_write` не pre-approved, петли и имперсонация ограничены лимитами.
- **Несомые инварианты**: INV-09 (prompts — только человек), INV-10 (`terminal_write` никогда не pre-approved), INV-27 (нет имперсонации/петель), INV-04 (идентичность вызывающего — из ядра).
- **Статус**: D-статус: signed (D5a, D6, D7) | реализация: built с расхождением по D2 (см. флаг).
- **Цитаты**: `docs/AGENT_HARNESS_DESIGN.md`, «What is built (revision 5)», таблица расхождений: «D2: MCP 2026-07-28 with the Tasks extension | The supervisor MCP speaks the older revisions (up to 2025-11-25). `task_assign` never waits for the task, only up to 2 seconds for a session still being registered; `task_wait` and `attention_wait` are tool calls that wait up to 10 minutes | Step 4, where `listen` needs Tasks to wake an idle agent»; `docs/architecture/tools.md`, «Message loops: pair limit and hop count (MCR-296)»: «`Harness::send`, the one path of `send_message`, `ask` and `reply`, checks three limits in this order and stores nothing when one refuses: `MAX_SENT` (40 per session), `MAX_PAIR` (24 between two sessions, both directions together), both per ten minutes, and `MAX_HOPS` (8 replies in a chain)»; `docs/architecture/runner.md`, «Socket callers (`peer.rs`)»: «`terminal_write` is never pre-approved (MCR-76): only a hosted Supervisor whose agent asks the operator at each call may use it (`Adapter::asks_before_terminal_write`), over MCP, never through the CLI and never as an outside agent (`allows_terminal_write`)».
- **Флаги**: D2 signed, но supervisor MCP говорит старым revision (до 2025-11-25), Tasks-расширение не построено — асинхронная доставка через Tasks в этот контракт не входит (состояние «not built», не инвариант). `tools.md` описывает MCP-поверхности, живущие внутри `harness.rs` (`agent_tools`/`agent_tool`/`tool_cli`) — doc-only нарезка (замечание I карты); цитата «without_terminal_write» в `tools.md` НЕ найдена (использована цитата из `runner.md`).

## K5 — MCP-поверхность памяти (`mcr-memory`) ↔ агенты (замечание D)

- **Стороны**: `memory-service` (`memory.rs`) ↔ `agent-contract` (агенты получают второй MCP-сервер) ↔ `work-graph` (`work.rs` — кэш работ внутри memory-сервера).
- **Данные vs управление**: текут **данные** — инструменты одного удалённого сервиса памяти, «passed through unchanged»; sign-in и токены — в vault, номер sign-in несут все кэши; **управление** (connect/disconnect/switch) принадлежит только приложению; agent/supervisor-инструментconnection не меняет.
- **Несомые инварианты**: INV-12 (память принадлежит сервису), INV-14 (имя `mcr-memory`), INV-15 (одна дверь `Link::change`; кэши несут sign-in), INV-11 (токены только в vault), INV-07 (дисциплина блокировок).
- **Статус**: D-статус: **proposed (D16)** | реализация: **built** — расхождение меток вживую; `docs/FEATURES.md`: «D16 is unsigned; no live sign-in run».
- **Цитаты**: `docs/architecture/memory.md`, «The second MCP server»: «While memory is on, every agent that takes our MCP servers starts with a second one, `mcr-memory`: the tools of one remote memory service, passed through unchanged (`memory.rs`, decision D16, MCR-49). It runs as `agent-mcr --memory-mcp`»; `docs/architecture/memory.md`: «Only the app connects, disconnects and switches… No agent or supervisor tool changes the connection»; код: `src-tauri/src/memory.rs`: «`pub(crate) work: crate::work::Cache,`»; `src-tauri/src/work.rs`: «`use crate::memory::{Fail, Memory, DEFAULT_MEMORY};`».
- **Флаги (замечание D карты)**: взаимная зависимость `memory` ↔ `work` документирована только в одну сторону: `docs/architecture/work.md` говорит «`work.rs` reads memory for the pane», но `docs/architecture/memory.md` про work-кэш не упоминает. Граница «memory-service = MCP-роутер воспоминаний» в коде шире: он несёт кэш работ. Спек `memory-service` без этого поля опишет неполный контракт; вопрос «кэш по замыслу или accident» открыт (доки молчат; owner/future-PR).

## K6 — MCP-поверхность session-analysis ↔ индекс сессий

- **Стороны**: `session-analysis` (`session_mcp.rs`, `session_analysis.rs`, `session_analysis_commands.rs`) ↔ `session-index` (`sessions.rs`).
- **Данные vs управление**: текут **данные** — read-only запросы к индексу разговоров; relay только строк JSON-RPC 2.0 без `op`; **управление** — grant (нативный диалог, только на этот запуск приложения), порядок блокировок grant→index, отзыв grant'а поднимает `session_epoch` и закрывает сокеты; handshake спрашивает имя сервера до любой строки клиента.
- **Несомые инварианты**: INV-16 (порядок блокировок, отзыв закрывает сокеты), INV-32 (статус из файлов ≠ verified liveness), INV-05 (пути — grant'ы из Rust).
- **Статус**: D-статус: n/a (модульные доки + `CLAUDE.md`) | реализация: built; канал — Beta: `docs/FEATURES.md`, «Labels only»: «Session analysis for agents … Beta, because its docs are out of date».
- **Цитаты**: `docs/architecture/session-analysis.md`, «What it does»: «Local MCP clients can query the app's index of conversations, read only. `session_analysis.rs` is the bounded query layer, `session_mcp.rs` the MCP server, its Unix socket (also on Windows) and the `--mcp` stdio bridge, and `session_analysis_commands.rs` the grant…»; `docs/architecture/session-analysis.md`: «`analysis_handshake` asks for the server's name before any line of the client's goes out, under one deadline. Otherwise a harness service could take a relayed line as a launch…»; `CLAUDE.md`, «Never»: «Session analysis MCP: keep the grant→index lock order; revocation closes connected sockets»; `docs/architecture/sessions-workspace.md`: «A revoke raises `session_epoch`… Lock the grant, then the index».
- **Флаги**: доки поверхности признаны устаревшими самой feature-страницей (`docs/FEATURES.md`); `docs/SESSION_ANALYSIS_MCP.md` существует (на него ссылается `session-analysis.md`), в этом проходе не читался — «не найдено»/«не прочитано» прямо.

## K7 — vault ↔ держатели секретов (D17)

- **Стороны**: `secret-store` (`vault.rs`) ↔ `slack` (токены бота), `memory-service` (sign-in), `profiles-roles` (digest `roles.yaml`), `frontend`/приложение (разблокировка по действию человека).
- **Данные vs управление**: текут **данные** — токены/sign-in/digest; чтение секрета из vault никогда не попадает в state-файл, статус, tool-результат или лог; **управление** — приложение разблокирует хранилище только по действию человека и никогда не читает секрет; сервис не разблокирует и не поднимает prompt'ы; заблокированное/отказавшее хранилище ≠ «токена нет» (`Unavailable` — отдельный тип).
- **Несомые инварианты**: INV-11 (токены только в vault; locked ≠ missing), INV-13 (токены никогда в `slack-state.json`), INV-33 (digest ролей в secret store).
- **Статус**: D-статус: **proposed (D17, 2026-11-26)** | реализация: **built** (`vault.rs`, `memory.rs`, `roles.rs` существуют; доки описывают работающее поведение) — замечание L.
- **Цитаты**: `docs/AGENT_HARNESS_DESIGN.md`, «Decisions», D17: «the Slack tokens and the memory sign-in are held by the harness service alone in the system's secret store (`vault.rs`): the macOS Keychain, Windows Credential Manager (built with D13), and on Linux the desktop's Secret Service over D-Bus (gnome-keyring, KWallet, KeePassXC); never in a file. A store that is locked, refuses or does not answer is never taken for a missing token: the sign-in is kept and the reason is shown»; `src-tauri/src/vault.rs`, шапка: «Where the service keeps credentials: the macOS Keychain, Windows…»; `CLAUDE.md`, «Never»: «Tokens live in the vault only: never in a state file, status, tool result, log, audit, or a session's config or environment. Where a token is sent comes from the vault, never from a state file (any process can write it). The app may unlock the vault but never reads a secret; the service never unlocks or raises a prompt».
- **Флаги**: принятый лимит (D17, «Stated plainly»): «Credential Manager and the Secret Service keep no rule per program, so any program that runs as the person, agents included, can read the tokens while the store is unlocked; the Keychain's access list asks first (not verified for these items, MCR-91)». Контракт не должен описывать vault как стену от программ того же пользователя.

## K8 — Идентичность сокета ↔ все локальные сокеты

- **Стороны**: `socket-identity` (`peer.rs`, `ipc.rs`) ↔ `harness-service`, `runner`, `memory-service`, `session-analysis` (все локальные сокеты: `runner.sock`, MCP-сокеты, control).
- **Данные vs управление**: текут **данные** — то, что сообщает ядро о peer-соединении: peer credentials (`getpeereid`, `LOCAL_PEERPID`/`SO_PEERCRED`, обход родословной процессов); **управление** — допуск (`Runner::trusts`, `Harness::who`, «tools that refuse» для всего остального): hook засчитывается сессии, от которой происходит процесс, а не по id, который он шлёт.
- **Несомые инварианты**: INV-04 (идентичность только из ядра), INV-27 (нет имперсонации), INV-34 (тестовые сокеты под `ipc::test_socket_dir`).
- **Статус**: D-статус: signed (D5a, D13) | реализация: built.
- **Цитаты**: `src-tauri/src/peer.rs`, шапка: «Who is on the other end of a local socket, as the kernel reports it»; `docs/AGENT_HARNESS_DESIGN.md`, D5a: «a hook is attributed by its process, not by the id it sends»; `docs/architecture/tools.md`: «Nothing a caller says about itself is believed: `caller` takes the socket's peer pid from the kernel and walks up to a runner child (`peer.rs`). Anything else gets tools that refuse»; `CLAUDE.md`, «Never»: «Never trust an id or path a caller sends: socket identity comes from the kernel (`peer.rs`)».
- **Флаги**: проверки fail-closed, но «are no wall between same-user programs; don't describe them as one» (`CLAUDE.md`) — контракт не заявляет изоляцию; на Windows принят остаточный риск pid-гонки (D13: «the same identity checks as macOS (D5a): local IPC restricted to the user, caller identity from the kernel, failing closed»).

## K9 — profiles ↔ inference (замечание E)

- **Стороны**: `profiles-roles` (`profiles.rs`, `roles.rs`) ↔ `inference` (`inference.rs`).
- **Данные vs управление**: текут **данные** — тип `profiles::Inference` (владелец по коду — `profiles.rs`; `inference.rs` читает его как `Option<&crate::profiles::Inference>`), `endpoint_id`/`model_id`/`MAX_MODEL_ID`; **управление** — `profiles::check` валидирует роли (allow-list, unknown-поля отклоняются), `inference::resolve` решает endpoint запуска.
- **Несомые инварианты**: INV-22 (запуск через профиль), INV-29 (изоляция endpoint), INV-33 (роли правит только оператор).
- **Статус**: D-статус: proposed (D18 — `roles.yaml`) | реализация: built.
- **Цитаты**: код — `profiles.rs` вызывает `crate::inference::endpoint_id(e)`, `crate::inference::model_id(m)`, `crate::inference::MAX_MODEL_ID`; `inference.rs` вызывает `crate::profiles::shown(name)` и держит `Option<&crate::profiles::Inference>`; `docs/architecture/profiles.md`: «No agent or supervisor tool writes a role. Only Save in the app does, on the person's click».
- **Флаги (замечание E карты)**: `profiles.md` и `inference.md` описывают каждое только своё направление; **ни в одном доке не зафиксировано, где живёт тип `Inference` и кто его владелец** — положение определено только кодом (`profiles.rs` пишет, `inference.rs` читает). Кандидат на отдельный doc-абзац (future-PR). Спека не должна выводить владельца типа заново — он зафиксирован здесь как факт кода на HEAD `311675e9`.

## K10 — Реестр фич ↔ потребители (замечание F)

- **Стороны**: `features` (`features.rs`) ↔ `agent-contract` (`agents.rs`: `envelope().channel`), `inference` (`Settings::present(dir)`), `reference-links` (`Settings::present(dir)`, `read_capped`).
- **Данные vs управление**: текут **данные** — флаги фич (`features.json`, previews) и channel-badge (`agents/envelope.rs`: «Its maturity, for its badge only: every installed agent is offered»); **управление** — флаг решает, что приложение *предлагает* (меню, вкладки, строки, defaults), и никогда — что сервис *разрешает*; сервис независимо проверяет каждый profile id.
- **Несомые инварианты**: INV-17 (offers vs allows).
- **Статус**: D-статус: n/a (решение owner 10 Dec 2026, `docs/FEATURES.md`) | реализация: built.
- **Цитаты**: `docs/FEATURES.md`: «A flag decides what the app **offers**: menus, tabs, rows and defaults. It never decides what the service **allows**»; `docs/architecture/features.md`, «Offers, not allows»: «A flag decides what the app offers, never what the service allows. The service still checks every profile id it gets… Any same-user program can write `features.json`. It grants no authority»; `src-tauri/src/features.rs`: `LOCAL_MODEL => crate::inference::Settings::present(dir)`, `REFERENCE_LINKS => crate::reference_links::Settings::present(dir)`, `crate::agents::adapter(adapter).envelope().channel`.
- **Флаги (замечание F карты)**: хаб формально читает чужие настройки, чтобы решить «предлагает ли функция» — это не баг (channel — только badge), но «flag never decides what the service allows» нельзя читать как изоляцию кода. Явное ограничение спека `features`: зависимости только на `Settings::present`/`Channel` («предлагает»), никогда на разрешающую логику.

## K11 — upgrade/consent ↔ harness-service (замечание N)

- **Стороны**: `consent-install` (`upgrade.rs`, `agent_check.rs`, `agent_install.rs`, `runner::consent`/`may_manage`) ↔ `harness-service` (`socket()`/`SERVICE` — владение сокетом сервиса).
- **Данные vs управление**: текут **данные** — пути сокета, service record, version/build/differs; **управление** — consent-гейты жизненного цикла юнитов (`may_manage` — единственные ворота; `background.state` — только после нативного диалога или личного stop); обновление только по клику человека.
- **Несомые инварианты**: INV-20 (сеть — только updater), INV-24 (`may_manage`), INV-25 (consent до старта юнита).
- **Статус**: D-статус: n/a (модульные доки `consent.md`, `runner.md`) | реализация: built.
- **Цитаты**: код — `src-tauri/src/upgrade.rs`: `crate::harness::socket(self.dir)`, `crate::harness::SERVICE`; встречно `src-tauri/src/harness.rs`: `crate::upgrade::version()`, `crate::upgrade::build()`, `crate::upgrade::differs(&unit)`, `crate::upgrade::service_record()`; `docs/architecture/runner.md`: «`may_manage` is the one gate to query, install, start, replace or remove a background unit. It is false in every test and for any folder but the app's own config folder»; `docs/architecture/consent.md`: «A unit starts only while `background.state` in the config folder says `allowed` (`runner::consent`). Never start a unit around this gate».
- **Флаги (замечание N карты)**: upgrade — «consent/обновление» по доке (`consent.md` покрывает `upgrade.rs`), но по коду внутри контура сервиса; `harness-service.md` про version-reporting не говорит. Кто владеет контрактом `socket()`/`SERVICE` — не зафиксировано ни в одном доке; кандидат на doc-абзац в `harness-service.md` (future-PR). Спеки обоих модулей должны согласовать эту зависимость явно. Принятое решение: install-check — поведение специфицирует `consent-install`, `agent-contract` цитирует только данные Envelope (`Install`) (пользователь подтвердил).

## K12 — Клик cockpit / hold баннера ↔ harness

- **Стороны**: `cockpit` (`cockpit.rs`, `task_copy.rs`) + `banner-hold` (`banner.rs`) ↔ `harness-service` (`Harness::place`, `held`) ↔ `frontend` (`TerminalPane.tsx`, `bannerHold.ts`).
- **Данные vs управление**: текут **данные** — stored-действия/строки, клик sends ids only (part, entry, stamp, место опции); **управление** — клик никогда не sends; `place` пишет один bracketed paste без Enter (Enter нажимает оператор); `banner::gate` — единственная проверка; hold живёт только в процессе приложения.
- **Несомые инварианты**: INV-18 (клик — только id, без Enter), INV-19 (hold только в приложении; clears hold — только начавшее его приложение), INV-08 (ввод под hold), INV-09x (слова владельца набирает оператор).
- **Статус**: D-статус: n/a (MCR-97, MCR-148, MCR-180) | реализация: built (hold — macOS only).
- **Цитаты**: `docs/architecture/cockpit.md`, «Clicks (MCR-97)»: «A click sends ids only: part, entry, the `updated` stamp on screen and an option's place in the list. No text, session, link or command comes from the page. No MCP tool can click» и «A click never sends. `Harness::place` writes one bracketed paste without an Enter, and none may be added: the operator presses it»; `docs/architecture/banner-hold.md`: «The hold lives in the app process only (`banner::Hold`). It is never written to a store, and neither the runner's nor the service's protocol carries it»; `CLAUDE.md`, «Never»: «Only the app whose key count started a hold may count it clear; a cockpit placement owns no hold (MCR-148)».

## K13 — typing-holds (doc-only) ↔ harness/runner/frontend

- **Стороны**: `typing-holds` (doc-only способность; поведение внутри `harness.rs`, `runner.rs`, frontend) ↔ `harness-service`, `runner`, `frontend`.
- **Данные vs управление**: текут **данные** — отметки неотправленной строки (`Draft`), счёт клавиш (`keys_so_far`/`inputMark`/`viewInputs`), `Attention.unsaved`; **управление** — ничего не печатается в сессию, пока у оператора есть неотправленная строка или ждёт ответ на вопрос; «In doubt it holds»; временного лимита, который напечатал бы всё равно, нет.
- **Несомые инварианты**: INV-08 (ввод под hold), INV-03 (аддитивность протокола — поля hold'а), INV-26 (unsaved-метки).
- **Статус**: D-статус: n/a (модульный док, MCR-85) | реализация: built (поведение; отдельного файла нет).
- **Цитаты**: `docs/architecture/typing-holds.md`: «When the harness types nothing into a session, because the operator has a line there or a question waits… A mistake here types a task over a person's line (MCR-85) or into a dialog (D6). In doubt it holds»; `docs/architecture/runner.md`, «The protocol»: «`write` with `ifViewInputs` or `ifInputMark` is refused (`INPUT_MOVED`) when input came since. An older runner ignores both and types, so send one only where the `list` row has its value».
- **Флаги (замечание I карты)**: doc-only способность — отдельных файлов `typing_holds.rs` не найдено; поведение живёт в `harness.rs`/`runner.rs`/frontend. Спека должна описывать поведение, а не искать файл.

## K14 — units ↔ harness-service (замечание H)

- **Стороны**: `units` (`units/charter.rs`, `definition.rs`, `delivery.rs`, `skills.rs`, `local.rs`; `harness/unit_runtime.rs` — child-module сервиса) ↔ `harness-service`.
- **Данные vs управление**: текут **данные** — пресет `feature-delivery.json`, charter/definition/snapshot; **управление** — Feature Delivery запускается оператором под утверждённым charter'ом; модель run приложением не объявлена.
- **Несомые инварианты**: INV-24 (`may_manage`), INV-25 (consent).
- **Статус**: D-статус: n/a | реализация: **built (charter/definition/delivery/skills/local) + proposed (run model, tests-only)** — «не писать run store built».
- **Цитаты**: `docs/architecture/units.md`: «The [service](harness-service.md) owns the Claude pilot (flag `work-units`, MCR-501, MCR-482). See `harness/unit_runtime.rs`, `units/delivery.rs`»; `src-tauri/src/units/run.rs`, шапка: «Pure and simulated: nothing here starts a session … and nothing in the app calls it»; `src-tauri/src/units/mod.rs`: `#[allow(dead_code)] // The run store consumes the snapshot accessors. pub mod skills;` и `#[allow(dead_code)] // The run reads the merge gate; deployment and its test stay unrecorded (MCR-666). pub mod delivery;`.
- **Флаги (замечание H карты)**: `units/run.rs` (1268 строк) мёртв в приложении — подключён исключительно через `#[path]` в `src-tauri/tests/unit_run.rs`, шапка которого: «Runs the tests inside `units/run.rs`, and those of the gate it asks, which no part of the app uses yet (MCR-579). Remove this file when the app declares the modules». `docs/FEATURES.md`/`ARCHITECTURE.md` описывают Feature Delivery как работающую Experimental-функцию, а run-модель не подключена — расхождение доков и кода зафиксировано здесь, не сглажено.

## K15 — Git-гейт ↔ supervision/harness

- **Стороны**: `git` (`git.rs`) ↔ `supervision` (`worktrees.rs`, `changes.rs`) ↔ `harness-service`.
- **Данные vs управление**: текут **данные** — guarded-вызовы Git (`capture_git`), результат команд; **управление** — `git.rs` — единственные ворота Git для harness и Changes-pane; каждый запуск с `GIT_OPTIONAL_LOCKS=0` (иначе `git status` при remove пишет индекс и firing `post-index-change`); на Unix confined (`RLIMIT_NPROC` 0, `confine`) + `may_run_alone`; под замком store — никогда.
- **Несомые инварианты**: INV-30 (Git только через `git.rs`), INV-07 (дисциплина блокировок).
- **Статус**: D-статус: n/a (модульный док, MCR-194/204/243) | реализация: built (Unix confined; Windows не confined — принятый лимит MCR-191).
- **Цитаты**: `docs/architecture/supervisors.md`, «The Git runner (`git.rs`…)»: «The harness and the Changes pane run Git only through `git.rs`, whose module and function docs hold most of its reasons»; «Every Git starts through `capture_git`, which refuses one without `GIT_OPTIONAL_LOCKS=0`. Otherwise the `git status` of a remove writes the index and fires `post-index-change`»; «On Unix every Git but two starts no other program: `RLIMIT_NPROC` is 0 (`confine`), and credentials the limit doesn't bind are refused (`may_run_alone`)»; «Never hold the store's lock across a call».
- **Флаги**: accepted limit (там же): «A filter or hook configured between the guard's read and Git's own can still run in the two unconfined calls, and in every call on Windows, where nothing is confined (MCR-191)». Контракт не заявляет confined-Git на Windows.

## K16 — Slack ↔ harness-service

- **Стороны**: `slack` (`slack.rs`) ↔ `harness-service` (владение) ↔ `backend-commands` (app-команды: policies, decide) ↔ `agent-contract` (tool'ы `slack_*` у сессий; у Supervisor только `slack_status`).
- **Данные vs управление**: текут **данные** — посты с состоянием (`approved`/`sending`/`unknown`), `allowed_by`, списки sender'ов каналов; всё изменяется в `slack-state.json` прежде чем подействовано; **управление** — пост выходит только в состоянии `approved` с `allowed_by`; максимум один раз, никогда не ретраится; policies/decide меняет только приложение over `control`; токены — из vault, никогда из state-файла.
- **Несомые инварианты**: INV-13 (правила поста), INV-11 (токены в vault), INV-12 (Slack принадлежит сервису).
- **Статус**: D-статус: signed (D14) | реализация: built (preview: «Many paths have not been run live» — `docs/FEATURES.md`, Slack).
- **Цитаты**: `docs/architecture/slack.md`, «Rules that must hold»: «A post goes out only in the state `approved` with `allowed_by` set… A post is sent at most once. An unanswered call leaves it `unknown`; it is then looked up in the channel's history and never sent again»; «Every change is written to `slack-state.json` before it is acted on. While a write fails, nothing is sent, delivered or acknowledged»; «Only the app, over `control`, changes policies or decides. Sessions ask through the `slack_*` tools; the Supervisor has only `slack_status`»; `CLAUDE.md`, «Never»: «Slack: a message reaches a session only from a sender on that channel's list, once, as inbox data; a post goes out only when approved (`allowed_by`), at most once, never retried (D14)».

## K17 — plan-first (doc-only) ↔ агенты

- **Стороны**: `plan-first` (doc-only способность; поведение внутри `agents.rs`, `profiles.rs`, `features.rs`) ↔ `agent-contract`, `profiles-roles`, `features`.
- **Данные vs управление**: текут **данные** — флаг `plan-first` (`features.rs`: `pub const PLAN_FIRST: &str = "plan-first";`), `Expresses::plan_first` адаптера; **управление** — leads и сессии, запущенные вручную, предполагаются exploratory: Claude Code стартует в plan mode, его план доходит до Reports; implementers стартуют как прежде.
- **Несомые инварианты**: INV-17 (флаг только «предлагает»), INV-22 (запуск через профиль/адаптер).
- **Статус**: D-статус: n/a (решение owner MCR-318, 6 Dec 2026) | реализация: built (поведение; отдельного файла нет).
- **Цитаты**: `docs/architecture/plan-first.md`: «Plan first (MCR-318, owner, 6 Dec 2026): leads and sessions started by hand are assumed to explore, so Claude Code starts in plan mode, and its plan reaches Reports. Implementers start as before»; там же: «Claude Code only (`Expresses::plan_first`). Qwen Code has a plan mode but no hook that gives its plan, and Codex has none».
- **Флаги (замечание I карты)**: doc-only способность — отдельных файлов не найдено; ограничение «Claude Code only» зафиксировано доком и не выводится из кода в этом проходе.

---

## Флаги сквозной неоднозначности (не сглажены)

1. **Замечание B (K1)**: граница `agents`↔`harness` держится данными Envelope, не изоляцией кода; взаимные импорты через границу — факт.
2. **Замечание C (K2)**: «runner holds no policy» vs импорты `banner`/`launch_gate`/`upgrade`; launch gate документирован в `agent-contract.md`, код — в hello-пути раннера.
3. **Замечание D (K5)**: `memory.rs` несёт work-кэш (`pub(crate) work: crate::work::Cache`), `memory.md` о этом молчит; вопрос замысла открыт.
4. **Замечание E (K9)**: владелец типа `profiles::Inference` зафиксирован только кодом, ни в одном доке.
5. **Замечание F (K10)**: реестр фич читает чужие `Settings::present` — «offers vs allows» нельзя читать как изоляцию кода.
6. **Замечание H (K14)**: `units/run.rs` мёртв в приложении (tests-only), доки описывают Feature Delivery как работающую — расхождение зафиксировано.
7. **Замечание K (K6/session-index)**: `sessions.rs` использует `include!` (`pub mod antigravity { include!("sessions/antigravity.rs"); }`, opencode, live) — файловая граница не является обычной mod-границей; спека `session-index` фиксирует структуру как есть.
8. **Замечание N (K11)**: владение `socket()`/`SERVICE`-контрактом между `upgrade` и `harness-service` не зафиксировано в доках.
9. **Замечание O (K3)**: `harness_commands.rs` взаимен с `ui_plugins`; владелец — `backend-commands` (решение пользователя).
10. **D-статус ≠ реализация (замечание L)**: D16/D17/D18 proposed при built-коде (K5, K7, K9); D2/D8 signed с непостроенной частью (K4: Tasks-расширение; worktrees — «on request only», таблица расхождений `AGENT_HARNESS_DESIGN.md`).
11. **D9 (groups)**: «| D9 groups | Not built | Step 4 |» — состояние, не инвариант; в контракты не включён.
12. **K2 список операций ↔ dispatch runner.rs (T1 runner-spec, флаг 2)**: K2 перечисляет протокольные операции `hello, list, attach, type, look, snapshot, replay`; фактический dispatch в `runner.rs`: control `hello, spawn, list, resize, write, signal, forget`, стримы `attach, watch, snapshot`. Операций `type`/`look`/`replay` как команд нет: ввод — это `write`, `look` — сторона harness, `replay` — поле ответа `attach` (`runner.rs`: `"replay": scrollback.len()`). Текст K2 сохранён как есть (документированный протокол); расхождение зафиксировано флагом — вопрос к owner/future-PR (сверить K2 с dispatch или доопределить).

## Пробелы (честно)

- Jira (MCR-*) недоступна: утверждения по телам тикетов unverifiable.
- Live-поведение не проверялось; сборка/тесты не запускались.
- `docs/SESSION_ANALYSIS_MCP.md` и `docs/TESTING_PLAN.md` не читались в этом проходе.
- Цитата «without_terminal_write» в `docs/architecture/tools.md` НЕ найдена — использована эквивалентная цитата из `runner.md` («Socket callers (`peer.rs`)»).
- Контракты K12–K17 опираются на цитаты, проверенные дословно на HEAD `311675e9`; для K17 ограничение «Claude Code only» проверено только по доке.