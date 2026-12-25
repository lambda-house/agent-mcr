# Capability map (Phase 0) — Agent MCR

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream`, HEAD `311675e9` (read-only; `git status --short` — пусто). Сборка/тесты не запускались — анализ статический (текст доков + производный анализ `use crate::` / `crate::` в production-коде, тестовый код и комментарии исключены).

Метод: стартовая точка — «Module map» и «Architecture» в `docs/ARCHITECTURE.md`, модульные доки `docs/architecture/*.md` (32 файла), решения D1–D18 и §10 Traceability (R1–R16) в `docs/AGENT_HARNESS_DESIGN.md`, реестр каналов `docs/FEATURES.md`; границы сверены с фактической структурой `src-tauri/src/*.rs` (57 top-level .rs файлов: 54 `mod`-объявления в `main.rs`, `main.rs` сам, `harness_seq.rs` и `harness_baseline.rs` подключены через `#[path]` внутри `harness.rs`) и `src/`, `packages/`. Id — стабильные kebab-case, один раз выбраны, не переименовывать. Зависимости — архитектурные (границы процессов/данные/контракты), сверенные с импортами кода; там, где код расходится с доками, это вынесено в §4 «Критические замечания».

Статус каждого модуля в спеках нести separately: `built | proposed | planned` (ярлык D-решения ≠ факт реализации — см. замечание L).

---

## 1. Таблица модулей

Уровни (T0–T3) — слои архитектурной сборки: T0 фундамент без внутренних зависимостей, T1 рантайм-основа и данные, T2 функции/сервисы-спутники, T3 интеграция и поверхность. Doc-only модули (31–32) — capacité из доков без собственного файла; их спеки привязаны к модулю-хосту.

| # | id | Зона ответственности (1 строка) | Код | Зависит от | T |
|---|----|----------------------------------|-----|------------|---|
| 1 | `socket-identity` | Кто на другом конце локального сокота — по данным ядра, не по словам вызывающего; UDS-алиасы и приватные файлы | `peer.rs`, `ipc.rs` | — | T0 |
| 2 | `secret-store` | Системное хранилище секретов (Keychain / Credential Manager / Secret Service), ни секрета в файле | `vault.rs` | — | T0 |
| 3 | `bounded-exec` | Запуск программы с дедлайном, покрывающим и вывод (Unix) | `bounded.rs` | — | T0 |
| 4 | `secret-shape` | Эвристика «похоже на учётные данные» в тексте, выданном агентом/терминалом | `secret_shape.rs` | — | T0 |
| 5 | `git` | Локальный Git с дедлайном и лимитом на каждый поток вывода — единственные ворота Git | `git.rs` | — | T0 |
| 6 | `terminal-font` | Список установленных моноширинных шрифтов (скан fontdb/ttf-parser) и выбор гарнитуры/размера терминала | `fonts.rs`, `src/utils/terminalFont.ts`, `TerminalSettings.tsx` | — | T0 |
| 7 | `incidents` | Локальный best-effort журнал приложения без зависимости от сервиса | `incidents.rs` | — | T0 |
| 8 | `runner` | Фоновые PTY-юниты: терминалы агентов, scrollback, коды выхода, протокол N−1; живёт вне дерева процессов приложения; статус программ (OSC 7501) | `runner.rs`, `program.rs` | `socket-identity` | T1 |
| 9 | `features` | Реестр каналов фич (Beta/Experimental): что приложение *предлагает*, никогда — что сервис *разрешает* | `features.rs` | — (взаимные Imports см. зам. F) | T1 |
| 10 | `session-index` | Инкрементальный индекс локальных транскриптов Claude/Codex/Qwen/Antigravity/OpenCode, SQLite-чекпойнты, грант доступа | `sessions.rs`, `sessions/*`, `session_db.rs`, `session_commands.rs`, `session_memory.rs`, `transcripts.rs` | — | T1 |
| 11 | `agent-contract` | Контракт агента как данные: один static `Envelope` на адаптер, лестница разрешений rungs, launch gate, install-check данные, golden record | `agents.rs`, `agents/envelope.rs`, `agents/golden.rs`, `agents/plugins/*`, `launch_gate.rs` | `features`; см. зам. B, M | T1 |
| 12 | `context-figures` | Цифры контекста сессии (размер, кэш, раунды, токены) парсером только для чисел, из транскрипта | `transcript_stats.rs` | `session-index`, `agent-contract` | T1 |
| 13 | `reference-links` | Короткие формы ссылок (`MCR-417`, `#88`, `!42`, hash) в кликабельные ссылки терминала/панелей | `reference_links.rs`, `reference_cases.json`, `src/utils/terminalLinks.ts` | `features`, `secret-shape` | T1 |
| 14 | `profiles-roles` | Роли в `roles.yaml` → `AgentProfile` через `roles::expand`, валидация `profiles::check`, запуск только по профилю | `profiles.rs`, `roles.rs`, `profiles/*.toml`, `roles-seed.yaml` | `agent-contract`, `inference` (взаимно, зам. E), `secret-store` | T2 |
| 15 | `inference` | Эндпоинты моделей владельца (`inference.json`), которые использует каждый говорящий их API агент; изолированный config home | `inference.rs` | `agent-contract`, `profiles-roles` (взаимно, зам. E), `features` | T2 |
| 16 | `auto-mode` | Корни auto-mode (`auto-mode.json`): Claude стартует в `auto`, Codex проходит собственный approval review и сокеты; временная папка Codex-сессии | `auto_mode.rs`, `codex_review.rs`, `codex_review_policy.rs`, `codex_sockets.rs`, `session_tmp.rs` | `agent-contract`, `harness-service` (имена серверов; зам. A), `bounded-exec` | T2 |
| 17 | `cockpit` | Треки/элементы/действия hosted-сессий для оператора, потребности «N need you», Clicks, Copy as task | `cockpit.rs`, `task_copy.rs` | `profiles-roles`, `reference-links`, `secret-shape` | T2 |
| 18 | `memory-service` | MCP-сервер `mcr-memory`: роутер подключённых воспоминаний, один sign-in, токены только в `secret-store` | `memory.rs` | `secret-store`, `socket-identity`; `work-graph` (взаимно, зам. D) | T2 |
| 19 | `slack` | Slack-коннектор: одно Socket Mode-соединение, Web API, посты ботом, одобрение оператором | `slack.rs` | `secret-store` | T2 |
| 20 | `work-graph` | Work pane: чтение граба работ из памяти, грамматика ref-ов, запись work-вызовов | `work.rs`, `refs.rs`, `observed.rs` | `memory-service` (взаимно, зам. D), `reference-links` | T2 |
| 21 | `supervision` | Дерево supervisor/executor: задачи, ожидания, managed worktrees, Changes pane | `worktrees.rs`, `changes.rs` + executor/wait-поверхность внутри `harness.rs` | `git`, `harness-service` (поверхность внутри; зам. J) | T2 |
| 22 | `session-analysis` | Read-only MCP-запросы к индексу conversation: ограниченный query-слой, grant, Unix-сокет и stdio-мост | `session_analysis.rs`, `session_analysis_commands.rs`, `session_mcp.rs` | `session-index`, `socket-identity` | T2 |
| 23 | `app-counters` | Счётчики работы самого процесса приложения через одну команду | `app_counters.rs` | `session-index` | T2 |
| 24 | `units` | Feature Delivery runs: чартер, определение, gate доставки, навыки, локальный пресет; runtime — внутри harness | `units/*`, `harness/unit_runtime.rs` | `harness-service`, `profiles-roles`, `features`, `agent-contract`, `secret-store` | T2 |
| 25 | `consent-install` | Consent до установки runner/сервиса, поиск и установка агентов, plugin Antigravity, обновление приложения (Homebrew), upgrade с сохранением сессий | `agent_check.rs`, `agent_install.rs`, `agent_plugin.rs`, `update.rs`, `upgrade.rs` | `runner`, `harness-service` (взаимно, зам. N), `bounded-exec` | T2 |
| 26 | `banner-hold` | Hold после клика на macOS-баннер: живёт только в процессе приложения, ни в каком протоколе | `banner.rs`, `src/utils/bannerHold.ts` | `runner` (утилиты; взаимно, зам. C) | T2 |
| 27 | `ui-plugins` | Runtime UI-плагины из config folder: consent/approval на плагин, import-map shim'ы, watcher, linked sources, shipped plugins | `ui_plugins.rs`, `plugin_links.rs`, `src/plugins/*`, `plugins/spatial-grid/` | `features`, `backend-commands` (диалоги; взаимно, зам. O), `runner` | T2 |
| 28 | `harness-service` | Сервис `--harness`: launches, сессии, очереди задач, attention, `harness-state.json`, обе tool-поверхности (`mcr`, `supervisor`), sequence numbers | `harness.rs`, `harness_seq.rs`, `harness_baseline.rs`, `harness_perf.rs` | `runner`, `socket-identity`, `agent-contract`, `profiles-roles`, `features`, `auto-mode`, `cockpit`, `memory-service`, `slack`, `units`, `work-graph` (+ импорт 30+ модулей, зам. A) | T3 |
| 29 | `backend-commands` | Tauri-команды, allowlist путей, `localfile://`, navigation guard; «app side» hosted-терминалов и сессий | `main.rs`, `harness_commands.rs` | поверх всех (командная поверхность): прежде всего `harness-service`, `session-index`, `session-analysis`, `consent-install`, `features`, `ui-plugins`, `cockpit`, `work-graph`, `changes`/`supervision`, `reference-links`, `profiles-roles`, `git`, `worktrees`, `secret-store`, `banner`, `task_copy`, `app-counters` | T3 |
| 30 | `frontend` | Одно окно — Sessions: Live/Past/Units/Integrations, панели, reader, stores, shared packages (слои пакетов) | `src/**` (`App.tsx`, `components/*`, `store/*`, `utils/harness.ts`, `utils/commands.ts`), `packages/*` | `backend-commands` (IPC) | T3 |
| 31 | `typing-holds` | Doc-only: когда harness ничего не печатает в сессию (unsent-строка оператора, вопрос ждёт ответа) и какая клавиша отвечает на вопрос | поведение внутри `harness.rs` (marks/holds, `held_told` и др.) + drafts во frontend | `harness-service`, `frontend` | doc-only |
| 32 | `plan-first` | Doc-only: кто стартует в plan mode (MCR-318), план в Reports; флаг `plan-first` задаёт только дефолт страницы | поведение внутри `agent-contract`/`profiles-roles`/`harness-service` + флаг `features.rs` (`PLAN_FIRST`) | `agent-contract`, `profiles-roles`, `harness-service`, `features` | doc-only |

Примечание по `harness_commands.rs` (3473 строки): отнесён к `backend-commands`, потому что это Tauri-командная поверхность; доки описывают его в двух местах — `runner.md` («`harness_commands.rs` is the app's side») и `backend.md` (команды `main.rs`) — см. замечание O.

---

## 2. Порядок сборки (по зависимостям, без циклов на уровне способностей)

Порядок — для написания per-module спеков и проверки границ: каждый шаг опирается только на более ранние. Граф *импортов кода* при этом не ацикличен (один crate; замечание A) — порядок задают архитектурные границы (D1: раннер отделён от сервиса; «Policy is the service's» — `runner.md`; frontend — только через IPC), а не `use crate::`.

**T0 — фундамент (не зависят внутри):**
1. `socket-identity` 2. `secret-store` 3. `bounded-exec` 4. `secret-shape` 5. `git` 6. `terminal-font` 7. `incidents`

**T1 — рантайм-основа и данные:**
8. `runner` ← `socket-identity`
9. `features`
10. `session-index`
11. `agent-contract` ← `features`
12. `context-figures` ← `session-index`, `agent-contract`
13. `reference-links` ← `features`, `secret-shape`

**T2 — функции и сервисы-спутники:**
14. `profiles-roles` ← `agent-contract`, `inference`*, `secret-store`
15. `inference` ← `agent-contract`, `profiles-roles`*, `features` (*— взаимная пара, зам. E; в порядке спеков profiles раньше)
16. `auto-mode` ← `agent-contract`, `bounded-exec` (+ константы `harness-service`)
17. `cockpit` ← `profiles-roles`, `reference-links`, `secret-shape`
18. `memory-service` ← `secret-store`, `socket-identity` (+ `work-graph` Cache — зам. D)
19. `slack` ← `secret-store`
20. `work-graph` ← `memory-service`, `reference-links`
21. `session-analysis` ← `session-index`, `socket-identity`
22. `app-counters` ← `session-index`
23. `supervision` ← `git` (executor-поверхность внутри `harness-service` — зам. J)
24. `units` ← `profiles-roles`, `features`, `agent-contract`, `secret-store` (runtime внутри `harness-service`)
25. `consent-install` ← `runner`, `bounded-exec` (+ `harness-service` — зам. N)
26. `banner-hold` ← `runner` (утилиты)
27. `ui-plugins` ← `features`, `runner` (+ диалоги `backend-commands` — зам. O)

**T3 — интеграция и поверхность:**
28. `harness-service` ← 8, 1, 11, 14, 9, 16, 17, 18, 19, 24 (+ остальное через импорты, зам. A)
29. `backend-commands` ← 28 и команды T2
30. `frontend` ← 29

**Doc-only (спеки привязать к хостам):**
31. `typing-holds` (хост: `harness-service`, `frontend`)
32. `plan-first` (хосты: `agent-contract`, `profiles-roles`, `harness-service`, `features`)

---

## 3. Grounding каждого модуля (цитата + путь)

Формат: путь → заголовок/символ → цитата. Цитируется символ/заголовок, не номер строки (номера дрейфуют между коммитами — дрейф #12 в grounding-отчёте).

1. **`socket-identity`** — `docs/ARCHITECTURE.md`, «Agent harness»: «runner.md: … Socket callers (`peer.rs`)»; `src-tauri/src/peer.rs`, шапка модуля: «Who is on the other end of a local socket, as the kernel reports it»; `CLAUDE.md`, «Never» (через grounding-отчёт §2): «Never trust an id or path a caller sends: socket identity comes from the kernel (`peer.rs`)».
2. **`secret-store`** — `docs/AGENT_HARNESS_DESIGN.md`, D17: «the Slack tokens and the memory sign-in are held by the harness service alone in the system's secret store (`vault.rs`): the macOS Keychain, Windows Credential Manager … never in a file» (Proposed, awaits the owner's signature).
3. **`bounded-exec`** — доков нет (не найдено). `src-tauri/src/bounded.rs`, шапка: «A program run with a deadline that covers its output too (Unix only). The Codex socket check (MCR-162) and the welcome card's agent check …».
4. **`secret-shape`** — выделенного дока нет; упомянут в `docs/architecture/cockpit.md`. `src-tauri/src/secret_shape.rs`, шапка: «What looks like a credential in text an agent or a terminal produced (MCR-124 M9, MCR-125). Defence in depth beside "no secrets" …».
5. **`git`** — `docs/architecture/supervisors.md`, «What it does»: «The harness and the Changes pane run Git only through `git.rs`, whose module and function docs hold most of its reasons».
6. **`terminal-font`** — `docs/architecture/terminal-font.md`: «`terminal_fonts` (`fonts.rs`) scans the font folders with `fontdb`, one scan at a time, and keeps the faces whose digits, letters and space `ttf-parser` finds equally wide».
7. **`incidents`** — `src-tauri/src/incidents.rs`, шапка: «MCR-566. A local, best-effort app log. No dependency on the service …»; исторический контекст — `docs/MCR-566-incidents.md` (инцидент-док, не модульный).
8. **`runner`** — `docs/architecture/runner.md`, «What it does»: «`agent-mcr --runner` (`runner.rs`) owns the agents' terminals, 4 MB of scrollback per session and the exit codes, on `runner.sock` … It runs outside the app's process tree, so agents outlive the app» и «It holds no policy, MCP or SQLite … Policy is the service's»; `docs/AGENT_HARNESS_DESIGN.md`, D1: «Agents survive quitting or updating the app. The part that runs agents is separate from the view and controls» (Signed 2026-11-13); §10: R5, R10.
9. **`features`** — `docs/architecture/features.md`: «`features.rs` lists every feature that is not stable (`FEATURES`), each on the Beta or the Alpha channel»; `docs/FEATURES.md`: «A flag decides what the app **offers**: menus, tabs, rows and defaults. It never decides what the service **allows**»; дублируется в шапке `src-tauri/src/features.rs`.
10. **`session-index`** — `docs/architecture/sessions-workspace.md`, «What it does»: «`sessions.rs` is the incremental index of the local transcripts of Claude Code, Codex and Qwen Code, with OpenCode's sessions read from its database (`sessions/opencode.rs`). `session_db.rs` keeps checkpoints and events in SQLite. `session_commands.rs` holds the grant and the commands».
11. **`agent-contract`** — `docs/architecture/agent-contract.md`, «What it does»: «Every agent program the harness hosts is one adapter (`agents.rs`, `agents/plugins/`) that declares its contract as data, one static `Envelope` (`agents/envelope.rs`). Shared code asks the envelope and never an agent's name»; раздел «The launch gate (`launch_gate.rs`)»; `docs/AGENT_HARNESS_DESIGN.md`, D7 (лестница rungs, rewritten 2026-12-10); §10: R8 («adapter trait, terminal as the minimum»).
12. **`context-figures`** — `docs/architecture/context.md`: «The harness service reads the transcripts itself, with a parser for numbers only (`transcript_stats.rs`). It never uses the app's index or its parser».
13. **`reference-links`** — `docs/architecture/reference-links.md`: «`Rules::resolve` (`reference_links.rs`) and `referenceFor` (`utils/terminalLinks.ts`) are the same function twice. Both run the table in `src-tauri/src/reference_cases.json`».
14. **`profiles-roles`** — `docs/architecture/profiles.md`, «What it does»: «Settings → Roles edits `<config dir>/roles.yaml` (MCR-400) … `roles::expand` turns each role into an `AgentProfile` (MCR-126). `profiles::check` validates it»; `docs/AGENT_HARNESS_DESIGN.md`, D18 (Proposed): «every role is an entry of one file `roles.yaml` … Every role still passes `profiles::check`».
15. **`inference`** — `docs/architecture/inference.md`: «The owner's model servers (Ollama, LM Studio, llama.cpp, vLLM, a gateway) are kept once and used by every agent that speaks their API … `inference.rs` reads `inference.json` and decides which endpoint a launch uses».
16. **`auto-mode`** — `docs/architecture/auto-mode.md`: «`auto_mode.rs` finds the root and writes Claude's trust record; `Launch` in `agents.rs` decides what a root does to a line; `codex_sockets.rs` and `codex_review.rs` check Codex before it starts»; `docs/AGENT_HARNESS_DESIGN.md`, D6 exception (owner, 2026-12-15, MCR-518).
17. **`cockpit`** — `docs/architecture/cockpit.md`, «What it does»: «Hosted sessions publish tracks, items and actions for the operator (`cockpit_publish`) … `cockpit.rs` checks and stores it and joins it, at every read, with what the harness knows (epic MCR-94)».
18. **`memory-service`** — `docs/architecture/memory.md`: «While memory is on, every agent that takes our MCP servers starts with a second one, `mcr-memory` … (`memory.rs`, decision D16, MCR-49) … `Memory` is the router, `RemoteMcp` the client of the memory service, `Link` the only holder of the sign-in»; D16 (Proposed): «The server is not called `memory` …»; `src-tauri/src/memory.rs`: `pub const SERVER: &str = "mcr-memory";`.
19. **`slack`** — `docs/architecture/slack.md`: «Slack connector (`slack.rs`, D14) … Part of the harness service, never of the runner or the app. It holds one Socket Mode connection and calls Slack's Web API»; D14 (Signed 2026-11-17).
20. **`work-graph`** — `docs/architecture/work.md`, «What it does»: «`work.rs` reads memory for the pane, `refs.rs` holds the grammar of a ref, `observed.rs` keeps the calls, `WorkPane.tsx` and `utils/work.ts` show them» (MCR-426, MCR-427).
21. **`supervision`** — `docs/architecture/supervisors.md`: «A session can work for another: `Tracked.supervisor` names the session it works for … An executor, or a session the operator starts, can get a Git worktree of its own that the harness makes and later removes (`worktrees.rs`, MCR-174, MCR-233)»; `docs/AGENT_HARNESS_DESIGN.md`, D15 (Signed 2026-11-17), D8 (worktree; «The default of D8 is not built»).
22. **`session-analysis`** — `docs/architecture/session-analysis.md`: «`session_analysis.rs` is the bounded query layer, `session_mcp.rs` the MCP server, its Unix socket (also on Windows) and the `--mcp` stdio bridge, and `session_analysis_commands.rs` the grant and the scanner».
23. **`app-counters`** — выделенного дока нет (не найдено; упоминания в `docs/architecture/tools.md`, `session-analysis.md`). `src-tauri/src/app_counters.rs`, шапка: «Counts the app process keeps about its own work (MCR-155, performance round MCR-329), read through the one command `app_counters`».
24. **`units`** — `docs/architecture/units.md`: «The [service](harness-service.md) owns the Claude pilot (flag `work-units`, MCR-501, MCR-482). See `harness/unit_runtime.rs`, `units/delivery.rs`»; `src-tauri/src/harness/unit_runtime.rs`, шапка: «Feature Delivery under an approved charter (MCR-666)»; `docs/ARCHITECTURE.md`, «Configuration»: «Units stores the checked Claude Feature Delivery YAML and a fresh revision together in `feature-delivery.json`».
25. **`consent-install`** — `docs/architecture/consent.md`, «What it does»: «Asks the person before the runner and the harness service are installed, stops them again, and restarts them after an update of the app (`runner::ensure_unit`, `runner::consent`, `upgrade.rs`) … finds the installed agents (`agent_check.rs`) and helps to install a missing one (`agent_install.rs`, `AgentInstall.tsx`)»; `docs/ARCHITECTURE.md`: «the in-app update (`update.rs`, MCR-401)».
26. **`banner-hold`** — `docs/architecture/banner-hold.md` (MCR-180): «The hold lives in the app process only (`banner::Hold`). It is never written to a store, and neither the runner's nor the service's protocol carries it».
27. **`ui-plugins`** — `docs/architecture/runtime-plugins.md` (MCR-596): «UI plugins load from `<config_dir>/plugins/<id>/` without rebuilding the app … A plugin runs in the window with **full app and Tauri IPC access**: no sandbox, no limits»; `docs/architecture/shipped-plugins.md` (MCR-686): «Spatial Grid Mode (`plugins/spatial-grid/`) is part of the app, off by default»; `src-tauri/src/ui_plugins.rs`, шапка: «Runtime UI plugins (MCR-596): reads them from the config folder, watches them, and decides which may run».
28. **`harness-service`** — `docs/architecture/harness-service.md`, «What it does»: «The service (`harness.rs`, `--harness`) owns launches, sessions, task queues, `harness-state.json` and both [tool surfaces](tools.md). Terminal bytes go straight to the [runner](runner.md)»; `docs/AGENT_HARNESS_DESIGN.md`, §10 «Coupling findings»: «The **harness service** is named by R1, R3, R7, R9, R11, R12, R13, R14, R15 and R16: ten requirements»; `docs/architecture/sequence-numbers.md`: «Code: `harness_seq.rs` (`harness::seq`, a child module so that it reads the store's own fields)»; §10: R1, R7, R13–R16.
29. **`backend-commands`** — `docs/architecture/backend.md`, «Backend (src-tauri/)»: «`main.rs` holds the Tauri commands, the allowlist of paths, the `localfile://` protocol for a document's images, and the navigation guard. `agent.rs` finds and watches the agents' own documents»; `docs/architecture/runner.md`: «`harness_commands.rs` is the app's side».
30. **`frontend`** — `docs/architecture/frontend.md`, «What it does»: «React 19 and TypeScript in `src/`. `App.tsx` assembles the window from plugins … A window has one surface. The main window is Sessions»; `docs/architecture/sessions-workspace.md`: «`SessionWorkspace.tsx` is the main window's one surface: Live, Past (the Journal), Units (Experimental), Integrations and the plugins' tabs»; `docs/ARCHITECTURE.md`, «Module map»: «`src/`: `components/` (`LiveWorkspace`, `TerminalPane`), `utils/harness.ts` (IPC), `utils/commands.ts`»; `packages/README.md`: «A package imports only packages of a lower layer».
31. **`typing-holds`** — `docs/architecture/typing-holds.md`: «When the harness types nothing into a session, because the operator has a line there or a question waits, and which key is the answer to a question. A mistake here types a task over a person's line (MCR-85) or into a dialog (D6). In doubt it holds». Отдельного файла нет (не найдено) — поведение внутри `harness.rs`.
32. **`plan-first`** — `docs/architecture/plan-first.md`: «Plan first (MCR-318, owner, 6 Dec 2026): leads and sessions started by hand are assumed to explore, so Claude Code starts in plan mode, and its plan reaches Reports. Implementers start as before»; флаг — `src-tauri/src/features.rs`: `pub const PLAN_FIRST: &str = "plan-first";`. Отдельного файла нет (не найдено).

---

## 4. Критические замечания по границам (ревьюеру — только этот раздел)

Каждое: что нашли → доказательство → почему важно → рекомендация. Нумерация A–O стабильна для ссылок в §1–§2.

**A. Граф импортов кода не ацикличен — 32 top-level модуля образуют одну сильную связную компоненту.**
Доказательство: производный анализ production-импортов (`use crate::…`, тесты и комментарии исключены) — Tarjan даёт одну SCC из 32 модулей. Причина структурна: `harness.rs` (39 156 строк) импортирует 30+ модулей (`use crate::{agents, auto_mode, cockpit, ipc, peer, memory, slack, harness_perf, launch_gate, runner, session_mcp, …}`), а почти каждый модуль тянет из `harness` константы (`AGENT_SERVER`, `MAX_EXECUTORS`, `PLAN_TOOL`, `SUPERVISOR_SERVER`, `socket()`, `SERVICE`).
Почему важно: правило «взаимная зависимость = один модуль» применительно к импортам схлопнуло бы всё в один модуль — это ловушка. В одном Rust-crate взаимный `use` между модулями нормален и не означает общую зону ответственности.
Рекомендация: порядок сборки (§2) задают архитектурные границы (разделение процессов D1, «Policy is the service's» — `runner.md`, IPC-поверхность), а не граф импортов. В спеках фиксировать: «модуль» = doc-граница + процесс/данные, а не файловая изоляция.

**B. `agents` ↔ `harness` — настоящая взаимная зависимость через границу, которую доки разводят.**
Доказательство: `src-tauri/src/agents.rs`: `use crate::harness::{claude_file_names, claude_mcp, claude_plugin, claude_settings, hooks_for, Resumable, Subagent, AGENT_SERVER, PEER_NOTE};`; обратное — `src-tauri/src/harness.rs`: `use crate::agents::{adapter, is_uuid, known_adapter, …, Launch}`.
Почему важно: доки держат их раздельно (`agent-contract.md`: «Shared code asks the envelope and never an agent's name»), но адаптеры зависят от констант сервиса, а сервис — от адаптеров. Граница — контракт `Envelope` как данные, а не изоляция кода.
Рекомендация: не объединять; в спеках `agent-contract` явно зафиксировать, что единственная точка связности с сервисом — `Envelope`/`Launch` (данные), и всё остальное (имена серверов и пр.) — кандидат на вынос в общий constants-модуль (future-PR, не сейчас).

**C. `runner` «holds no policy», но импортирует `banner`, `launch_gate`, `upgrade`.**
Доказательство: `docs/architecture/runner.md`: «It holds no policy, MCP or SQLite»; при этом `src-tauri/src/runner.rs` вызывает `crate::banner::only_reports(bytes)`, `crate::launch_gate::HELLO_WAIT`, `crate::upgrade::version()/build()`; встречно `banner.rs` использует `runner::random_id`, `launch_gate` — `runner`-путь hello.
Почему важно: launch gate (лестница MCR-407/D7) документирован внутри `agent-contract.md` («## The launch gate (`launch_gate.rs`)»), а его код стоит в hello-пути раннера — то есть doc-модуль одного класса касается протокола другого. «No policy» в доке означает «нет policy-решений», но буквальное чтение вводит в заблуждение.
Рекомендация: в спеке `runner` зафиксировать инвариант точно по доке (нет policy-решений, MCP, SQLite) и отдельно перечислить легальные утилитарные связи (hello-wait, version strings, only_reports) — чтобы будущий PR не «чинил» это как нарушение.

**D. `memory` ↔ `work` — взаимная зависимость, документированная только в одну сторону.**
Доказательство: `src-tauri/src/memory.rs`: `pub(crate) work: crate::work::Cache,` (поле кэша work-графа внутри memory-сервера); `src-tauri/src/work.rs`: `use crate::memory::{Fail, Memory, DEFAULT_MEMORY};`. `docs/architecture/work.md` говорит «`work.rs` reads memory for the pane», но `docs/architecture/memory.md` про work-кэш не упоминает.
Почему важно: граница «memory-service = MCP-роутер воспоминаний» в коде шире: он несёт кэш работ. Спек `memory-service` без этогополя опишет неполный контракт.
Рекомендация: в спеки оба модуля внести факт кэша с цитатой на `memory.rs`; решить (owner/future-PR), кэш это по замыслу или accident — доки молчат.

**E. `profiles` ↔ `inference` — взаимная зависимость без единого doc-раздела о границе.**
Доказательство: `src-tauri/src/profiles.rs`: `crate::inference::endpoint_id(e)`, `crate::inference::model_id(m)`, `crate::inference::MAX_MODEL_ID`; `src-tauri/src/inference.rs`: `crate::profiles::shown(name)`, `Option<&crate::profiles::Inference>`.
Почему важно: `profiles.md` и `inference.md` описывают каждый только своё направление; тип `profiles::Inference` — общий, и его положение не зафиксировано ни в одном доке.
Рекомендация: в спеках явно указать, где живёт тип `Inference` и кто его владелец (по коду — `profiles.rs`, читает `inference.rs`); кандидат на отдельный doc-абзац.

**F. `features` — хаб с взаимными импортами с `agents`, `inference`, `reference_links`.**
Доказательство: `src-tauri/src/features.rs`: `crate::agents::adapter(adapter).envelope().channel`, `crate::inference::Settings::present(dir)`, `crate::reference_links::Settings::present(dir)`; обратно — `agents.rs`: `use crate::features::Channel;`, `reference_links.rs`: `crate::features::read_capped(...)`.
Почему важно: семантический контракт «offers vs allows» (`FEATURES.md`) в коде нарушается формально: реестр каналов читает чужие настройки, чтобы решить «предlagает ли функция». Это не баг (channel — только badge), но спека `features` должна это оговорить, иначе «flag never decides what the service allows» будут читать как изоляцию кода.
Рекомендация: в спеке `features` — явное ограничение: зависимости только на `Settings::present`/`Channel` (предlagает), никогда на разрешающую логику.

**G. `codex_review` ↔ `codex_review_policy` — взаимная пара файлов на один док; policy-файл без упоминаний в доках.**
Доказательство: `src-tauri/src/codex_review_policy.rs`: `use crate::codex_review::{…}`; `src-tauri/src/codex_review.rs`: `crate::codex_review_policy::probe()`, `crate::codex_review_policy::FLAG`. grep `codex_review_policy` по `docs/` — 0 совпадений; `docs/architecture/auto-mode.md` упоминает только `codex_review.rs` и `codex_sockets.rs`.
Почему важно: два файла — один doc-модуль; спека `auto-mode` должна покрывать оба, иначе policy-логика останется неописанной (и это один из ~24 rust-модулей без доков из grounding-отчёта).
Рекомендация: в спеке `auto-mode` явно включить `codex_review_policy.rs` как часть границы; пометить «doc-gap».

**H. `units/run.rs` (1268 строк) — мёртв в приложении: не объявлен ни одним `mod` в src.**
Доказательство: в `src-tauri/src/units/mod.rs` объявлены только `charter`, `definition`, `delivery`, `skills`, `local`; `run.rs` подключён исключительно через `#[path]` в `src-tauri/tests/unit_run.rs`, шапка которого: «Runs the tests inside `units/run.rs`, and those of the gate it asks, which no part of the app uses yet (MCR-579). Remove this file when the app declares the modules». Сам `run.rs`: «Pure and simulated: nothing here starts a session … and nothing in the app calls it».
Почему важно: `docs/architecture/units.md` и `ARCHITECTURE.md` описывают Feature Delivery как работающую Experimental-функцию, а модель run-а в приложении не подключена; `delivery`/`skills` помечены `#[allow(dead_code)]` («The run store consumes the snapshot accessors»).
Рекомендация: статус спека `units` — `built (charter/definition/delivery/skills/local) + proposed (run model, tests-only)`; не писать «run store built».

**I. Doc-модули без собственного файла и код-модули без доков — асимметрия 32 доков vs 57 файлов.**
Доказательство: (1) doc-only способности: `typing-holds.md`, `plan-first.md` — поведение внутри `harness.rs`/`agents.rs`/`profiles.rs`/`features.rs` (отдельных файлов не найдено); `tools.md` описывает MCP-поверхности, живущие внутри `harness.rs` (`agent_tools`/`agent_tool`/`tool_cli`). (2) Код-модули без выделенных доков (0 прямых упоминаний или только incidental): `codex_review_policy` (0), `agent_plugin` (0 прямых; косвенно `antigravity.md`: «Settings → Agents installs the global plugin for hooks and MCP»), `app_counters`, `secret_shape`, `incidents` (только incident-док), `bounded`, `session_tmp` (1 упоминание в `auto-mode.md`), `harness_baseline` (только I1 в `sequence-numbers.md`), `harness_perf` (1 упоминание в `harness-service.md`), `plugin_links` (1 в `runtime-plugins.md`), `transcripts`, `session_db`, `session_memory` — подтверждает инвентарь grounding-отчёта «~24 из 56 rust-модулей без доков».
Почему важно: спеки «по докам» покроют только описанное; для остатка нужен статус `proposed (reverse-engineered)` и привязка к SHA.
Рекомендация: в дереве спеков для каждого такого модуля — явная пометка doc-gap; доки сознательно не покрывают всё (`docs/ARCHITECTURE.md`: «A change updates that file … only when it changes a decision, a rule or a known limit»).

**J. `harness.rs` — 39 156 строк, один файл под 6+ доками; «модуль» в доках ≠ файл в коде.**
Доказательство: доки `harness-service.md`, `tools.md`, `sequence-numbers.md`, `units.md` (через `harness/unit_runtime.rs`), `typing-holds.md`, `plan-first.md`, частично `supervisors.md` описывают разные способности одного файла; `harness.rs` сам объявляет `pub(crate) mod unit_runtime;`, `#[path = "harness_seq.rs"] mod seq;`, `#[cfg(test)] #[path = "harness_baseline.rs"] mod baseline;`.
Почему важно: per-module спеки не могут повторять файловую нарезку; `unit_runtime` — «модуль» по доке (`units.md`: «See `harness/unit_runtime.rs`»), но по коду — child-module сервиса.
Рекомендация: в спеках использовать doc-нарезку способностей с явной колонкой «фактический файл»; кандидат на Future-PR — вынос `unit_runtime`-логики из `harness.rs` (не выполнять в этом слайсе).

**K. `sessions.rs` использует `include!` вместо обычных модулей.**
Доказательство: `src-tauri/src/sessions.rs`: `pub mod antigravity { include!("sessions/antigravity.rs"); }`, `pub mod opencode { include!("sessions/opencode.rs"); }`, `pub mod live { include!("sessions/live.rs"); }`.
Почему важно: файловая граница (`sessions/antigravity.rs`) не является обычной rust-модульной границей; инструменты (и спеки), ориентированные на `mod`-декларации, разойдутся с реальностью.
Рекомендация: в спеке `session-index` зафиксировать структуру как есть (`include!`), не описывать подмодули как независимые crates-модули.

**L. Статус D-решений ≠ факт реализации (D16/D17/D18 «Proposed», код написан).**
Доказательство: `docs/AGENT_HARNESS_DESIGN.md`: D16/D17/D18 — «**Proposed, awaits the owner's signature**»; при этом `memory.rs`, `vault.rs`, `roles.rs` существуют и описаны в доках как работающие (`memory.md`, `slack.md`, `profiles.md`); `docs/FEATURES.md` фиксирует: «D16 is unsigned; no live sign-in run» (дрейф #5 grounding-отчёта).
Почему важно: спеки, цитирующие D-номер, обязаны не читать ярлык как факт реализации и наоборот.
Рекомендация: во всех спеках две независимые метки: «D-статус: signed/proposed» и «реализация: built/proposed/planned» (правило уже зафиксировано в локальных `docs/specs/README.md` «Conventions»).

**M. Install-check Span'ит два doc-модуля: данные — в `agent-contract`, поведение — в `consent-install`.**
Доказательство: `agent-contract.md`: «This file holds what all agents share: the envelope, the permission ladder, the launch gate, the install check and the Supervisor's seat» и раздел «## The install check (`agent_check.rs`)»; при этом `consent.md`: «finds the installed agents (`agent_check.rs`) and helps to install a missing one (`agent_install.rs`)». Код: `agents.rs` использует `crate::agent_install::CLAUDE_DOCS` и `crate::agent_check::kept_versions()`; `agent_check.rs` использует `agent_install::{Install, Needs, System}`.
Почему важно: один код (`agent_check.rs`, `agent_install.rs`) описан в двух доках с разных сторон; риск двойного специфицирования и противоречий.
Решение (пользователь, 25.12.26): владелец спека — `consent-install` (поведение); `agent-contract` цитирует только данные envelope (`Install`). Зафиксировано в SPEC-contracts (K11) и SPEC-invariants.

**N. `upgrade` ↔ `harness` — взаимная зависимость, доки разводят их по разным модулям.**
Доказательство: `src-tauri/src/upgrade.rs`: `crate::harness::socket(self.dir)`, `crate::harness::SERVICE`; `src-tauri/src/harness.rs`: `crate::upgrade::version()`, `crate::upgrade::build()`, `crate::upgrade::differs(&unit)`, `crate::upgrade::service_record()`. `consent.md` покрывает `upgrade.rs`; `harness-service.md` про version-reporting не говорит.
Почему важно: upgrade — это «consent/обновление» по доке, но по коду он внутри контура сервиса; спеки оба модуля должны согласовать, кто владеет `socket()/SERVICE`-контрактом.
Рекомендация: в спеке `consent-install` описать зависимость от `harness-service` явно; кандидат на doc-абзац в `harness-service.md` (future-PR).

**O. `harness_commands.rs` (3473 строки) — «app's side» раннера по доке, по коду — вторая командная поверхность после `main.rs`; взаимен с `ui_plugins`.**
Доказательство: `runner.md`: «`harness_commands.rs` is the app's side»; `backend.md` описывает команды в `main.rs`; код: `ui_plugins.rs` вызывает `crate::harness_commands::confirmed(...)`, а `harness_commands.rs` — `crate::ui_plugins::PLUGINS_POLICY_EVENT` и `is_valid_plugin_id`.
Почему важно: не obvious, какой doc-модуль владеет `harness_commands.rs`; в capability-map он отнесён к `backend-commands` (командная поверхность), решение подтверждено пользователем (25.12.26).
Решение: владелец — `backend-commands` (вариант (а)); в specc-шапке зафиксировать выбор и цитату `runner.md`.

**P. Мелкие расхождения учёта (для полноты, не блокируют).**
- Grounding-отчёт говорит «56 top-level .rs»; при HEAD `311675e9` в `src-tauri/src/` лежит 57 top-level .rs файлов (54 `mod` в `main.rs` + `main.rs` + `harness_seq.rs` + `harness_baseline.rs` через `#[path]`). Расхождение, вероятно, в методе подсчёта; на существование модулей не влияет.
- `docs/WINDOWS_PORT.md` — план момента 32afc4a, реализован (дрейф #13 grounding-отчёта): в спеки не брать как описание текущего состояния.
- `agents/plugins/pi.rs` (Pi — терминал) выделенного дока не имеет, но покрыт `agent-contract.md` («## Pi and other terminals») и `AGENT_HARNESS_DESIGN.md` («Pi is a terminal: no tasks, roles or seat») — дOK-косвенно, doc-gap не объявлять.

---

## 5. Пробелы и «не найдено» (честно)

- Дерева `specs/` в upstream нет (включая историю git) — подтверждено grounding-отчётом §1.2; этот артефакт — первый элемент будущего дерева.
- Выделенных модульных доков нет у: `bounded`, `secret_shape`, `app_counters`, `incidents` (архитектурного), `codex_review_policy`, `agent_plugin` (прямых), `session_tmp`, `harness_perf`, `harness_baseline`, `plugin_links`, `transcripts`, `session_db`, `session_memory`, `ipc` (частично через `WINDOWS_PORT.md`/`runner.md`). Для них grounding в §3 — только шапки кода; статус спеков — `proposed (reverse-engineered)`.
- Doc-only способности без кода-файла: `typing-holds`, `plan-first` (поведение внутри других модулей).
- Jira (MCR-*) недоступна; утверждения, опирающиеся только на тело тикета, unverifiable.
- Live-поведение не проверялось (статический анализ); сборка не запускалась.

## 6. Контроль

- `/home/sfss/agent-mcr-upstream` не изменён: `git status --short` — пусто (проверено после анализа).
- Файлы проекта (код) не менялись; спек закоммичен в `docs/specs/capability-map.md` (ветка `docs/specs-tree`).
- Источники: `docs/ARCHITECTURE.md`, `docs/AGENT_HARNESS_DESIGN.md` (D1–D18, §10), `docs/FEATURES.md`, `docs/architecture/*.md` (32), `src-tauri/src/*.rs` (+ `agents/`, `units/`, `sessions/`, `harness/`), `src/`, `packages/`; дополнительный контекст — `/home/sfss/roles-data/td/slices/agent-mcr-spec-grounding/report.md`.