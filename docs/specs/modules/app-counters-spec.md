# app-counters — модульный спек (T2b, сборка 3/7)

Дата: 2026-12-26. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код — в состоянии HEAD `311675e9` (от него менялись только доки спеков: `9d2c2ab6`, `04c9bf5d`, `98f37ee8`, `e593bfe9` — все в `docs/specs/`); спеки-основы (`capability-map.md`, `contracts.md`, `invariants.md`) и спеки T0+T1+T2a (`docs/specs/modules/`) прочитаны в HEAD `e593bfe9`. Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#23, §2 шаг 22, §5 «Пробелы», зам. I), `docs/specs/contracts.md` (отдельного K нет — флаг; командная поверхность — K3), `docs/specs/invariants.md` (прямого INV нет — флаг).

## Что делает модуль

Счётчики работы самого процесса приложения (MCR-155, performance round MCR-329), читаемые через одну команду `app_counters`. Числа только: ни id сессии, ни имени, ни терминального текста; никогда никуда не отправляются, не пишутся в store и не логируются; живут столько, сколько живёт процесс. В scope: `app_counters.rs` целиком (структуры счётчиков, сборка ответа, команда). Не в scope: скан индекса и его счётчики (`session-index` — T1; здесь только чтение опубликованных чисел), frontend-потребитель (`AppCountersList` — лан frontend #30), командная поверхность Tauri (`backend-commands` #29 — K3).

## Файлы и символы

- `src-tauri/src/app_counters.rs` (9431 байт, 222 строки): шапка модуля (полностью в разделе «Поведение»); символы: `ListCounts` (`record`, `read`), `AttachCounts`, `LIVE_LIST`, `ATTACH`, `parts`, `part`, `answer`, `[tauri::command] pub fn app_counters() -> Value`; тест-хелпер `ScanLike`; тесты: `the_live_list_counts_full_answers_with_their_bytes_and_unchanged_ones`, `an_attach_is_fresh_since_or_fell_back_and_its_replay_said_or_not`, `the_profiling_build_is_never_the_default_or_a_release`, `a_struct_of_plain_numbers_fills_a_part`, `the_index_part_is_the_app_index_counters`, `the_answer_has_one_key_per_part_and_a_slot_for_the_index`.
- Связь с session-index (код): part `index` собирается как `("index", crate::sessions::published().map_or(Value::Null, |c| part(&c)))` — `Null`, пока индекс приложения не отсканировал.

## Контракт

Отдельного контракта K для модуля в `contracts.md` **нет** — честный флаг (см. «Флаги»). Командная поверхность — Tauri IPC (`backend-commands` #29, **K3**: команды и события, grant'ы путей из Rust); здесь модуль только поставляет числа одной команды. Текут **данные**: счётчики (числа). **Управление** отсутствует: модуль ничего не запускает, не grants, не пишет. Зависимость по карте: `session-index` (T1) — чтение `crate::sessions::published()`.

## Инварианты

Прямого INV модуль не несёт (честный флаг). Правила модуля — в шапке кода: «Numbers only: no session id, name or terminal text. They are never sent anywhere, written to a store or logged; they live as long as the process.» — это правило модуля, не инвариант спека-дерева. Ближайшие по духу INV (`INV-26` — unsaved-метки, `INV-11` — токены в vault) к счётчикам отношения не имеют и не цитируются. Только ссылки на K3 (командная поверхность) без дублирования текста.

## Поведение (доки + код)

- `src-tauri/src/app_counters.rs`, шапка модуля (полностью): «Counts the app process keeps about its own work (MCR-155, performance round MCR-329), read through the one command `app_counters`. Numbers only: no session id, name or terminal text. They are never sent anywhere, written to a store or logged; they live as long as the process.» и «Each part of the answer is one entry of `parts`. A part another module keeps is one more entry there: the sessions index's scan counts (MCR-332) are the `index` part, null until the app's index has scanned.»
- `docs/specs/capability-map.md` §3 #23: «выделенного дока нет (не найдено; упоминания в `docs/architecture/tools.md`, `session-analysis.md`)» — grounding по шапке кода.
- `docs/architecture/session-analysis.md`, скан индекса (MCR-332): «The counters for `app_counters` are published after each scan and read without the index lock.» — счётчики индекса публикуются после каждого скана и читаются без блокировки индекса (сторона session-index; здесь только потребитель).
- `docs/ARCHITECTURE.md`/`docs/architecture/tools.md` — упоминания incidental (по §3 #23 карты); выделенного модульного дока нет.

## Метки

- D-статус: **n/a** (MCR-155, MCR-329 — тикеты, не строки D-таблицы; модульного дока нет).
- Реализация: **built** (`app_counters.rs` существует; ярлык ≠ факт реализации — зам. L).

## Флаги и пробелы

1. **Doc-gap (§5 карты, зам. I)**: выделенного модульного дока нет — grounding только шапка кода и два incidental-упоминания; по конвенции §5 статус doc-покрытия — `proposed (reverse-engineered)`, реализация при этом built (метки не сливаю).
2. **Отдельного K и прямого INV нет** — способность тонкая: один файл, одна команда, 222 строки. По правилам слайса («если способность слишком тонкая, флагать») флагирую: спека фиксирует модуль целиком, но contract-полей у него минимум.
3. **Part `index` — `Null` до первого скана** индекса приложения (шапка: «null until the app's index has scanned») — ответ команды всегда содержит слот под `index`, но не всегда число.
4. **Тест `the_profiling_build_is_never_the_default_or_a_release`** — название говорит, что profiling-сборка не дефолт и не release; beyond названия не интерпретирую (тела тестов в этом проходе не разбирались).
5. **Frontend-потребитель вне scope**: `AppCountersList` (`src/components/AllSessionStats`, импортируется в `src/plugins/host.ts`) — лан frontend (#30); этот спек описывает только backend-сторону.
6. Jira (MCR-*) недоступна: MCR-155/MCR-329/MCR-332 по телам unverifiable. Live-поведение не проверялось; сборка/тесты не запускались.