# banner-hold — модульный спек (T2b, сборка 6/7)

Дата: 2026-12-26. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код — в состоянии HEAD `311675e9` (от него менялись только доки спеков: `9d2c2ab6`, `04c9bf5d`, `98f37ee8`, `e593bfe9` — все в `docs/specs/`); спеки-основы (`capability-map.md`, `contracts.md`, `invariants.md`) и спеки T0+T1+T2a (`docs/specs/modules/`) прочитаны в HEAD `e593bfe9`. Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#26, §2 шаг 26, зам. C), `docs/specs/contracts.md` (K12), `docs/specs/invariants.md` (INV-19, INV-18, INV-08, INV-09x).

## Что делает модуль

Hold после клика на macOS-баннер: `banner::Hold` живёт только в процессе приложения; токен выдаётся notification-delegate'ом при клике macOS; пока токен стоит, `banner::gate` отклоняет команды страницы, отправленные без участия оператора (`harness_ack` — ack; `terminal_input` — presence-репорты); hold снимается только собственным вводом оператора (NSEvent-монитор). Фронтенд-сторона — `bannerHold.ts`: «holds nothing back for safety», решает только что показать и куда идёт клавиатура. В scope: `banner.rs`, `src/utils/bannerHold.ts`, общая тестовая таблица `banner_cases.json`. Не в scope: runner (`type_in_if` — лан T1; здесь только утилитарная связь), cockpit click (сторона K12 — лан cockpit, T2a), лан frontend в целом (#30).

## Файлы и символы

- `src-tauri/src/banner.rs` (35812 байт, 787 строк): шапка «macOS banners under the app's own name, and the banner hold (MCR-180)»; символы: `HELD`, `CLICK_FIRST`, `SESSION_PREFIX`, `identifier`, `session_of`, `Report::only_reports`/`report_kind`, `Input::input_of`, `State` (`Unclicked`/`Scrolled`), `Snapshot`, `Hold` (`arm`/`click`/`input`/`held`/`snapshot`/`check`), `HOLD`, `gate`, `current`, `present`, `Watch::watched`, `NO_MONITOR`, `listen_in_app`, `ask`, `TEXT_MAX`, `post`, `Delegate` (`did_receive`, `will_present`); `mod platform`; тесты: `a_click_issues_nothing_without_the_monitor_so_no_hold_stands_that_nothing_can_end`, `the_hold_follows_the_shared_cases`, `a_banner_about_a_session_names_it_in_its_identifier`, `asking_for_notifications_leaves_the_hold_as_it_was`, `a_token_stands_until_the_monitors_operator_input`.
- `src/utils/bannerHold.ts` (5643 байта, 121 строка): шапка «The banner hold as the page knows it (MCR-180; banner.rs is the hold)»; экспорты: `BannerSnapshot`, `BANNER_EVENT`, `useBannerHold`, `applyBanner`, `isHeldRefusal`, `isBannerRefusal`, `madeByTerminal`, `installBannerHold`.
- `src-tauri/src/banner_cases.json` — общая тестовая таблица (Rust-тесты + page fake hold `src/test/bannerGate.ts`).

## Контракт

Прямой контракт: **K12** (клик cockpit / banner hold ↔ harness-service, frontend). Текут **данные**: сохранённые действия и строки; клик шлёт только id сессии (INV-18). **Управление**: `banner::gate` — единственная проверка на exits (`harness_ack`, `terminal_input`); hold живёт только в процессе приложения. Текст K12 не дублирую. Смежная: утилитарные импорты с runner — `runner.rs` вызывает `crate::banner::only_reports(bytes)`; `banner.rs` использует `crate::runner::random_id()` (зам. C; флаг K2 — «no policy» не значит изоляция импортов). Зависимость по карте: `runner` (T1, утилиты; взаимно — зам. C).

## Инварианты

По K12: **INV-19** (hold баннера — только в процессе приложения; hold снимается только тем приложением, чей подсчёт начат), **INV-18** (клик cockpit шлёт только id — сторона cockpit), **INV-08** (ничего не печатается при неотправленной строке; hold без лимита), **INV-09x** (owner words и обратимость). Только ссылки, текст не дублирую.

## Поведение (доки + код)

- `docs/specs/capability-map.md` §3 #26, `docs/architecture/banner-hold.md`, `docs/specs/contracts.md` K12: «The hold lives in the app process only (`banner::Hold`). It is never written to a store, and neither the runner's nor the service's protocol carries it».
- `CLAUDE.md`, «Never» (через K12): «Only the app whose key count started a hold may count it clear; a cockpit placement owns no hold (MCR-148)».
- `src-tauri/src/banner.rs`, шапка: «Posting (the harness service, `post`): a banner about a session names it in its request identifier, `session/<id>/<random>`, and groups by it. No prompt or command text is in the identifier.» и «The hold (the app, `Hold`): a click on a banner that macOS hands to the app issues a token, stamped with a monotonic clock. While it stands, the two commands the page sends without the operator doing anything ask it before anything leaves (`gate`): `harness_ack` is refused, and `terminal_input` refuses the reports that speak for the operator's presence (focus and mouse reports).» и «Everything here but the AppKit and notification calls (`platform`) is compiled and tested on every platform; elsewhere there is no monitor, so the hold is never armed and the gate lets everything through.»
- `src-tauri/src/banner.rs`, шапка: «The token is the app process's memory only: it is never written to a store, and neither the runner's nor the service's protocol carries it.» — дублирует doc-цитату K12 (код и доки согласованы).
- `src/utils/bannerHold.ts`, шапка: «What leaves on the operator's behalf is decided there, at the exits (`harness_ack`, `terminal_input`): the page holds nothing back for safety. It only chooses what to show and where the keyboard goes: …» — страница не является местом решения; решение — в нативном gate.
- `docs/architecture/banner-hold.md`, «Known limits»: «The service's own delegate and fallback are not built: MCR-185 must first record which process macOS hands a click to. Until then, an activation that reaches the page before the delegate runs can let an acknowledgement and a report leave before the token exists.» и «Keys queued in a pane that the banner replaces are dropped, as at every pane switch (MCR-224).» и «Answers to queries that are replayed from the scrollback at mount still go out, and a refused focus report isn't sent again.»
- `docs/architecture/banner-hold.md`: «The body does show the attention text, an approval command included, although Notification Centre keeps it on disk (owner, 26 Nov, MCR-184).» — принятое решение владельца.
- Взаимная утилитарная связь (код, зам. C): `src-tauri/src/banner.rs`: `let id = identifier(session, &crate::runner::random_id());` — `banner.rs` использует `random_id()` из runner; встречно `src-tauri/src/runner.rs`: `self.type_in_if(bytes, !crate::banner::only_reports(bytes), None, None)` — runner использует `only_reports()` из banner.
- `src-tauri/src/banner.rs`, doc-комментарий: «The shared table (banner_cases.json): the page's fake hold runs the same events, writes and cases» — `include_str!("banner_cases.json")`; новая проверка hold'а добавляется в эту таблицу (правило из doc-комментария кода).

## Метки

- D-статус: **n/a** (K12: MCR-97, MCR-148, MCR-180; решений D-таблицы контракт не цитирует).
- Реализация: **built** (hold — macOS only; статус K12 в contracts.md: «built (hold — macOS only)»).

## Флаги и пробелы

1. **Зам. C / флаг K2**: взаимные утилитарные импорты `runner` ↔ `banner` (`random_id`, `only_reports`) — легальные по runner-spec (K2: «no policy» ≠ изоляция импортов); этот спек фиксирует их как утилитарные связи, не как policy.
2. **Известные лимиты (banner-hold.md, не построено)**: сервисный delegate и fallback не построены — MCR-185 сначала должен записать, какому процессу macOS передаёт клик; keys в заменённой панели дропаются (MCR-224); ответы на replayed-запросы из scrollback при mount уходят.
3. **Hold — macOS only**: «elsewhere there is no monitor, so the hold is never armed and the gate lets everything through» (шапка `banner.rs`) — на других платформах hold никогда не армится и gate пропускает всё.
4. **Notification Centre хранит attention text на диске** — принято решением владельца (26 Nov, MCR-184), дока говорит это прямо; спека не пересматривает.
5. **`banner_cases.json` — общая тестовая таблица** для Rust-тестов и page fake hold (`src/test/bannerGate.ts`); правило: новая проверка добавляется в таблицу (doc-комментарий кода), а не по одному месту.
6. **K12 общий для cockpit click и banner hold**: сторона cockpit (клик шлёт id, `canBeEnded` — hint) — в cockpit-spec (T2a); этот спек фиксирует только сторону banner-hold.
7. Jira (MCR-*) недоступна: MCR-97/148/180/184/185/224 по телам unverifiable. Live-поведение не проверялось; сборка/тесты не запускались.