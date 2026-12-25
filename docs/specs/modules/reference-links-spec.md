# reference-links — модульный спек (T1, сборка 6/6)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и `docs/architecture/` — в состоянии, сверенном capability-map (HEAD `311675e9`; код не менялся до `9d2c2ab6`). Спеки-основы (`capability-map.md`, `contracts.md`, `invariants.md`) и спеки T0 — новые файлы дерева спеков, прочитаны в текущем HEAD `9d2c2ab6`. Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#13, §2 T1, зам. F), `docs/specs/contracts.md` (K10 — сторона), `docs/specs/invariants.md` (INV-17, INV-20), спек T0 `docs/specs/modules/secret-shape-spec.md`.

## Что делает модуль

Короткие формы ссылок — тикеты (`MCR-417`), issues (`#88`), pull/merge requests (`!42`), commit-хэши — в кликабельные адреса, которые человек открывает в браузере. Одна функция, написанная дважды: Rust (`Rules::resolve` в `reference_links.rs` — для terminal output и панелей) и TS (`referenceFor` в `src/utils/terminalLinks.ts` — для web view); обе исполняют таблицу кейсов `src-tauri/src/reference_cases.json`. Настройка — `reference-links.json` в конфиг-папке (Jira-сайты с project-ключами; на папку — репозиторий его сессий; самый длинный folder wins). Сетевых запросов нет: «a click opens the browser (MCR-24)». Не стена: файл может писать любая программа того же пользователя.

## Файлы и символы

- `src-tauri/src/reference_links.rs`:
  - `FILE` (`reference-links.json`), `MAX_FILE`;
  - типы: `Kind` (`Jira`, `Repo`), `JiraSite`, `RepoKind` (`github`, `gitlab`), `FolderRepo`, `Settings` (`jira`, `repos`), `Rules`, `Link`, `Unreadable` (импорт из `crate::inference`);
  - валидация и чтение: `validate` (fail closed), `load`, `read`, `save` (приватный temp + rename), `found`, `present` («in use»);
  - резолв: `Rules::resolve`, `rules` (по `cwd`), `rules_for_path`, `describe`, `remotes` (`git remote -v`), `project_path`, `number`, `issue_page`, `plain_path`, `names_repo`, `below_jira`;
  - защита: `address` (приватная fn; отказ «it looks like it holds a credential: an address here holds none» — через `crate::secret_shape::looks_secret`);
  - `mod tests`.
- `src-tauri/src/reference_cases.json`: общая таблица — `about` (правила игры), `rules` (4: gitlab-merge-request, gitlab-project-issue, github-issue, jira), `tokens` (61 кейс резолва), `lines` (22: какие токены в строке), `folders` (10: longest-folder), `conflicts` (19: что отклоняется в настройке).
- `src/utils/terminalLinks.ts`: `webLinks`/`webTarget` (web-адреса: `href`/`host`/`why`), `referenceFor`, `referenceMatcher`, `rulesFor`, `cockpitOpens`, `components`; типы `RepoKind`/`JiraSite`/`FolderRepo`/`ReferenceSettings`/`ReferenceRules`/`ReferenceLink`/`ReferenceMatcher`; `MAX_SEGMENT` (100) / `MAX_PARTS` (20) — лимиты, зеркалящие Rust; `mod tests` → `describe`/`it` (vitest-стиль).

## Контракт

Прямой контракт: **K10** («Реестр фич ↔ потребители», сторона reference-links): `reference-links` потребляет `Settings::present(dir)` (статус «in use» для флага) и `features::read_capped` (чтение файла). Текст K10 не дублирую.
Второй зафиксированный факт: **INV-20** (сетевого клиента для ticket keys нет — «никакого сетевого клиента для ticket keys»; механизм в SPEC-invariants прямо цитирует `reference-links.md`: «A click only opens the browser. The app makes no request and holds no credentials (MCR-24, D3a)»).
Зависимость T0: `secret-shape` — приватная `address()` отказывает адресам, похожим на credentials («it looks like it holds a credential: an address here holds none»); спек T0 `secret-shape` фиксирует это место re-экспорта. Поведение cockpit/Live/Journal-поверхностей (кто и когда кликабельность показывает) — ланы `cockpit`/`work-graph` (T2); здесь только резолвер и настройка.

## Инварианты

Несёт: **INV-17** (флаг `REFERENCE_LINKS` — только «предлагает»: канал Beta; «in use» — когда что-то настроено) и **INV-20** (только открытие браузера; никаких сетевых клиентов для ticket keys). Только ссылки, текст не дублирую.

## Поведение (доки + код)

- `src-tauri/src/reference_links.rs`, шапка модуля: «Reference links (MCR-455): the short forms agents write for a ticket, a pull or merge request, an issue and a commit (`MCR-417`, `#88`, `!42`, `be6884b`), and the addresses they open in the person's browser.»
- `src-tauri/src/reference_links.rs`, шапка: «- **No request.** Nothing here contacts a site, and no field holds a key: a click opens the browser (MCR-24).» и «- **No wall.** The file is the person's, like `features.json`: any program of theirs can write it. What it can do is bounded by what a terminal already does for an address an agent prints.»
- `src-tauri/src/reference_links.rs`, doc `validate`: «Fails closed: one entry that is not right refuses the whole setting»; doc `read`: «a file that cannot be read (`Io`: its content unknown, never written over) or one that was read and is not valid (shown, and a save replaces it). Through `features::read_capped`: never through a link, never past `MAX_FILE`, never held by a FIFO. No file: nothing is set»; doc `present`: «A file that cannot be read counts as in use, so the switch is not turned off under it».
- `src-tauri/src/reference_links.rs`, doc `resolve`: «The address a whole token opens, or none: `KEY-N` of a configured project; `#N` and, on GitLab, `!N` in the folder's repository; `owner/repo#N` on the repository's host; a commit hash of 7 to 10 or 40 lower-case hex characters with a letter and a digit among them. Only the token's digits, key, hex and path parts enter the address»; doc `remotes`: «An ssh or `git@host:path` remote is read as the https page of the same host; a user name, password or token in a remote is never passed on.»; doc `below_jira`: «Jira's own pages are not a repository, and a repo on a Jira host isn't either»; doc `names_repo`: «A path part with a `.` is a host, so that `gitlab.com/group/app` reads as GitLab's page for that project, not as an owner/repo on the Jira host»; doc `save`: «through a private temp file and a rename».
- `docs/architecture/reference-links.md`, «What it does»: «`Rules::resolve` (`reference_links.rs`) and `referenceFor` (`utils/terminalLinks.ts`) are the same function twice. Both run the table in `src-tauri/src/reference_cases.json`: add a case there when you change one.» и «A click only opens the browser. The app makes no request and holds no credentials (MCR-24, D3a).» и «Agents learn the forms from `guide` and `whoami`. Nothing is typed into a terminal or added to a launch prompt.» и «Settings → Links stands behind the Beta feature `reference-links`, which counts as in use while something is set.»
- `docs/architecture/reference-links.md`, «The setting»: «The repository is that of the longest folder that is the session's or above it, compared by path parts (`Settings::rules`, `rulesFor`). The file system is asked nothing.» и «The file is the person's, like `features.json`: any program of theirs can write it, agents included. It is no wall and must not be described as one.» и «A folder's repository holds for the folder and everything below it, and the longest folder wins.»
- `docs/architecture/reference-links.md`, «What an agent's text may do»: «The text an agent prints never chooses the host. Only digits, a key that the setting names, hex and path parts enter the address, after the setting's own text.»
- `docs/architecture/reference-links.md`, «Keeping the pattern fast»: «A path part has at most 100 characters and a path at most 20 parts. An unbounded part tried every split of a long line: one hover over 32,000 characters took 15 s in the web view.»; код — комментарий `src/utils/terminalLinks.ts` (константы): «A path part has at most 100 characters and a path at most 20 parts, as `MAX_SEGMENT` and `MAX_PARTS` in Rust: an unbounded part made the pattern try every split of a long line, which took seconds on one hover».
- `docs/architecture/reference-links.md`, «Where they show» / «The cockpit»: «Links work in hosted terminals, Conversation (MCR-506), the cockpit, Live rows (MCR-457) and the Work pane. Journal support awaits MCR-458 in mdviewer-mj.» и «A click sends ids, the `updated` stamp and an index, never its text or an address.» и «`cockpitOpens` on the page only saves a click that would be refused. It is no check: the service decides.»
- `src/utils/terminalLinks.ts`, doc `referenceFor`: «The address a whole token opens under `rules`, or null (as `Rules::resolve` in reference_links.rs).»
- Код зависимостей: `reference_links.rs`: «`use crate::features::read_capped`» (чтение файла), «`use crate::secret_shape::looks_secret`» (приватная `address`), «`use crate::inference::Unreadable`» (тип ошибки).

## Метки

- D-статус: **n/a** (решение owner 11 Dec 2026 — MCR-455, через `reference-links.md`; D-статус D3a в scope этого слайса не сверялся — см. флаг 5).
- Реализация: **built**.

## Флаги и пробелы

1. **Дополнительная зависимость кода от `inference`**: `reference_links.rs` импортирует `Unreadable` из `crate::inference` (тип ошибки чтения), тогда как capability-map (#13) перечисляет зависимости features + secret-shape. Это тип-зависимость (не контракт), но в карте она не отражена — флагую.
2. **Одна функция дважды (Rust + TS) — риск расходимости по построению**: страховка — общая таблица `reference_cases.json` («add a case there when you change one») и зеркальные лимиты (`MAX_SEGMENT`/`MAX_PARTS` в обоих языках, комментарии ссылаются друг на друга). Спек фиксирует механизм; гарантия одинаковости — тесты обоих резолверов по одной таблице (в этом слайсе не запускались).
3. **Не стена (зафиксировано в доке и коде)**: настройку может писать любая программа того же пользователя; «It is no wall and must not be described as one» (`reference-links.md`); известный лимит cockpit: «any program of the person's can write the setting, so it can make a site look known» (`reference-links.md`, «The cockpit»). Спек не заявляет изоляцию файла.
4. **Прямого K-контракта для этой границы нет (честно)**: K10 покрывает только сторону реестра фич; сетевое правило — INV-20; граница «терминал/панели ↔ резолвер» отдельным контрактом в contracts.md не зафиксирована.
5. **D3a не сверена**: `reference-links.md` цитирует «(MCR-24, D3a)»; статус D3a в capability-map §3/§4 не дан — метка D для модуля оставлена «n/a», статус D3а — пробел scope (не выводить, не сглаживать).
6. **Внешние поверхности — не этот модуль**: Journal-поддержка awaits MCR-458 (внешний репозиторий mdviewer-mj); `cockpitOpens` — только экономит отказ, «the service decides» (поведение cockpit — лан T2); Live-строки (MCR-457) — `work-graph`. Здесь только резолвер, настройка и TS-матчинг.