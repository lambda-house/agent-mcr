# features — модульный спек (T1, сборка 2/6)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и `docs/architecture/` — в состоянии, сверенном capability-map (HEAD `311675e9`; код не менялся до `9d2c2ab6`). Спеки-основы (`capability-map.md`, `contracts.md`, `invariants.md`) и спеки T0 — новые файлы дерева спеков, прочитаны в текущем HEAD `9d2c2ab6`. Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#9, §2 T1, зам. F), `docs/specs/contracts.md` (K10), `docs/specs/invariants.md` (INV-17).

## Что делает модуль

Реестр каналов фич: список всех функций, не являющихся стабильными (`FEATURES`, 14 записей), каждая на канале Stable/Beta/Alpha; пресеты welcome-карты (Stable, Beta, Experimental) с переопределениями; хранение выбора в `features.json` конфиг-папки (+ наследие `previews.json`, MCR-251). Семантический контракт: флаг решает, что приложение «предлагает» (меню, вкладки, строки, defaults), и никогда — что сервис «разрешает». Агенты — не флаги: каждый установленный агент предлагается; канал агента — только badge из его Envelope.

## Файлы и символы

- `src-tauri/src/features.rs`:
  - `Channel` (`Stable`, `Beta`, `Alpha`; parse из строк); `Feature` (id, channel, label, summary);
  - id-константы (14): `SUPERVISION`, `PLAN_FIRST`, `MEMORY`, `SLACK`, `LOCAL_MODEL`, `CODEX_HOOKS`, `PROGRAM_STATUS`, `OUTSIDE_AGENTS`, `DELIVERING_LEAD`, `REFERENCE_LINKS`, `ASK_IN_SESSION`, `WORK_UNITS`, `CONVERSATION_VIEW`, `RUNTIME_PLUGINS`;
  - `FEATURES` (14 записей: Beta — SUPERVISION, PLAN_FIRST, REFERENCE_LINKS, ASK_IN_SESSION, CONVERSATION_VIEW; Alpha — остальные 9);
  - файлы: `FILE` (`features.json`), `PREVIEWS` (`previews.json`), `MAX_BYTES` (64 КБ), `STATE_MAX_BYTES` (64 МБ — состояние фичи, Slack хранит историю там);
  - `agent_channel`, `Choice`, `read_capped` (pub(crate)), `read`, `resolve`, `in_use`, `on`, `status`, `Change`, `set`;
  - `mod tests`.

## Контракт

Прямой контракт: **K10** («Реестр фич ↔ потребители», contracts.md, зам. F карты). Стороны: `features` ↔ `agent-contract` (`agents.rs`: `envelope().channel`), `inference` (`Settings::present(dir)`), `reference-links` (`Settings::present(dir)`, `read_capped`). Текут **данные** — флаги фич (`features.json`, previews) и channel-badge (`agents/envelope.rs`: «Its maturity, for its badge only: every installed agent is offered»); **управление** — флаг решает, что приложение *предлагает*, и никогда — что сервис *разрешает*; сервис независимо проверяет каждый profile id. Текст K10 не дублирую.
Командная поверхность (`features_status`/`features_set` — Tauri-команды) — лан `backend-commands` (K3); здесь только реестр и его разрешение.

## Инварианты

Несёт: **INV-17** («Флаг решает, что приложение *предлагает*; он никогда не решает, что сервис *разрешает*»). Только ссылка, текст не дублирую. Замечание в SPEC-invariants (к INV-17) фиксирует оговорку зам. F: зависимость реестра ограничена `Settings::present`/`Channel`, никогда разрешающей логикой.

## Поведение (доки + код)

- `src-tauri/src/features.rs`, шапка модуля: «Feature channels: what the app offers of a feature that is not stable yet (owner's decision of 10 Dec 2026; docs/FEATURES.md has every feature's stage and channel). The person picks a preset on the welcome card (Stable, Beta or Experimental) and may switch a feature on or off by itself in Settings → Features. Takes over `previews.json` (MCR-251), whose `{"supervision": false}` still turns supervision off.»
- `src-tauri/src/features.rs`, шапка: «A flag decides what the app *offers*: menus, tabs, rows and defaults. It never decides what the service *allows*: a profile id the service gets is checked by the service as before, and a feature that changes what the service does (memory, Slack, Codex hooks, program status, outside agents) keeps its own native confirmation. Any program of the person can write `features.json`, agents included; that is fine while it only shapes what the app shows.»
- `src-tauri/src/features.rs`, шапка: «Agents are never flags (owner's agent-contract decision of 10 Dec 2026: every installed agent is offered). They carry a channel for their badge only: `agent_channel`.»
- `docs/architecture/features.md`, «What it does»: «`features.rs` lists every feature that is not stable (`FEATURES`), each on the Beta or the Alpha channel. Presets allow overrides (owner, 10 Dec 2026). Stable features are unlisted and always on.»
- `docs/architecture/features.md`, «Offers, not allows»: «A flag decides what the app offers, never what the service allows. The service still checks every profile id it gets.» и «Any same-user program can write `features.json`. It grants no authority.» и «Agents are not flags: every installed agent is offered (owner, 10 Dec 2026). An agent's channel is for its badge only (`agent_channel`, from its envelope).»
- `docs/architecture/features.md`, «How a feature resolves» (порядок `on`/`resolve`): previews-выключенный supervision → «A feature in use is on, so that nothing the person uses disappears» → «The person's own switch wins» → «The preset decides». Код — doc `resolve`: «In order: a feature in use is on, so nothing the person uses disappears; a switch of the person's own wins; else the preset decides. A stable or unknown id is on.»
- `docs/architecture/features.md`, «The file»: «Every read goes through `read_capped`: never through a link, the opened handle checked again, a bounded size.» и «`set` merges into what is there, so a later build's keys stay. One `set` runs at a time and answers the status before it lets the lock go… So answers come in the order of the writes.»; код — doc `read_capped`: «the path is refused when it is a link, the opened handle is checked again (on Unix opened with `O_NOFOLLOW`, on Windows the reparse point itself), and at most `max + 1` bytes are read from it, so a file that grows or is replaced between the looks is still bounded».
- `src-tauri/src/features.rs`, doc `FEATURES`: «Every feature that is not offered to everyone. A stable feature has no entry: it is always on. Keep docs/FEATURES.md in step.»; doc `agent_channel`: «An agent's maturity, for its badge only: every installed agent is offered. Its envelope says it (MCR-406)».
- Взаимные импорты (код, зам. F): `features.rs`: `crate::agents::adapter(adapter).envelope().channel` (строка `agent_channel`), `LOCAL_MODEL => crate::inference::Settings::present(dir)`, `REFERENCE_LINKS => crate::reference_links::Settings::present(dir)`; встречно `reference_links.rs`: `crate::features::read_capped(...)`; `agents/envelope.rs`: поле `pub channel: crate::features::Channel`.
- `docs/specs/contracts.md`, K10: «Any same-user program can write `features.json`. It grants no authority» (цитата features.md в K10) — канал и флаги не дают власти.

## Метки

- D-статус: **n/a** (решение owner 10 Dec 2026 — через K10 и capability-map §3 #9; отдельного D-решения нет).
- Реализация: **built**.

## Флаги и пробелы

1. **Зам. F карты подтверждена кодом**: реестр формально читает чужие настройки (`crate::inference::Settings::present`, `crate::reference_links::Settings::present`, `crate::agents::adapter(adapter).envelope().channel` в `features.rs`; встречно `reference_links.rs` использует `crate::features::read_capped`, а `agents/envelope.rs` несёт поле `channel: crate::features::Channel`). Это не баг (channel — только badge), но «flag never decides what the service allows» нельзя читать как изоляцию кода. Явное ограничение (по K10 и прим. к INV-17): зависимости только на `Settings::present`/`Channel` («предлагает»), никогда на разрешающую логику.
2. **Расхождение формулировок «канал» vs «пресет»**: capability-map (#9) говорит «Реестр каналов фич (Beta/Experimental)»; код — `Channel = Stable | Beta | Alpha` (в FEATURES: 5 Beta, 9 Alpha), а «Stable, Beta or Experimental» — пресеты welcome-карты (`features.rs`, шапка). `features.md` согласуется с кодом («each on the Beta or the Alpha channel. Presets allow overrides»). Формулировка карты смешивает пресет и канал — флагую, не сглаживаю.
3. **`docs/FEATURES.md` — внешний реестр, в этом слайсе не читался** (вне scope: stage/channel/gate-points каждой фичи). Grounding по нему — через цитаты в capability-map §3 #9 и K10. Правило «Keep docs/FEATURES.md in step» (doc `FEATURES`) зафиксировано; актуальность записей FEATURES против кода не сверялась.
4. **Не стена**: `features.json`/`previews.json` может писать любая программа того же пользователя, «It grants no authority» (features.md). Спек не заявляет изоляцию файла; «in use»-защита (`present`: «A file that cannot be read counts as in use, so the switch is not turned off under it» — у `reference-links`) показывает направление: ошибка чтения трактует как «включено», а не «выключено».
5. **Поверхность команд** (`features_status`/`features_set`) — лан `backend-commands`/frontend (K3, INV-17 там же); этот спек описывает только реестр и его разрешение, команды не дублирует.