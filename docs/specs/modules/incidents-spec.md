# incidents — модульный спек (T0, сборка 7/7)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и доки в состоянии, сверенном в capability-map (HEAD `311675e9`). Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#7, §2 T0), `docs/specs/contracts.md`, `docs/specs/invariants.md`.

## Что делает модуль

Локальный best-effort журнал приложения (MCR-566): без зависимости от сервиса, без свободного текста со страницы, без дисковой работы на пути команды или терминала. Пишет `incidents-v1.json` в config folder; обе стороны (Rust и страница) используют один закрытый словарь площадок.

## Файлы и символы

- `src-tauri/src/incidents.rs`:
  - `Event` (`deny_unknown_fields`: `site`, `session?`, `count`), `Entry` (`deny_unknown_fields`: `site`, `session?`, `version`, `first`, `last`, `count`);
  - `known(site)` — закрытый словарь из `include_str!("../../src/utils/incidentSites.json")` («The page imports this same closed vocabulary. A site is area.operation.kind»);
  - `session_ok` — 12-символьный lowercase hex;
  - `read(dir)` — `symlink_metadata`: только обычный файл ≤ `CAP` (96 KiB); битый/чужой — пустой список;
  - `merge` — истечение неактивных групп (`WEEK` = 7 дней), защита от обратного хода часов (`last.min(now)`, `first.min(last)`), лимит групп `LIMIT` = 256, проверка `version` (≤32 символа, только цифры и точки);
  - `save` — атомарно (`NamedTempFile` + `persist`); отказ, если размер > `CAP`;
  - `writer(rx)` — поток «incident-log»: очередь 16; не более 4 снапшотов/сек (sleep 250 мс); maintenance раз в час; overflow отбрасывает события; сбой записи оставляет предыдущий снапшот;
  - `record_incidents` (tauri command) — валидирует `known(site)` + `session_ok`, батч ≤ `LIMIT`, `try_send` (полная очередь — drop);
  - `start()` — `OnceLock` + `SyncSender`;
  - константы: `WEEK`, `LIMIT`, `CAP`, `NAME` = «incidents-v1.json», `VERSION` = `CARGO_PKG_VERSION`;
  - тесты: `active_groups_survive_clock_corrections_and_expire_after_inactivity`, `offline_repeats_are_bounded_and_expire`, `no_free_text_or_invalid_session_survives`.
- `src/utils/incidents.ts` — `incident(site, value, session?)`, `useIncidentState`, `useVisibleIncident`, `startIncidentLog` (площадки `page.window.uncaught`, `page.promise.rejected`); storm: один in-flight batch, bounded map (256), count saturating `0xffffffff`.
- `src/utils/incidentSites.json` — закрытый словарь площадок (area.operation.kind), в т.ч. `terminal.font.missing` (используется `TerminalSettings.tsx`).

## Контракт

Прямого контракта в `contracts.md` **нет** (честно: K1–K17 не покрывают incidents). Команда `record_incidents` — часть IPC-поверхности backend-commands (K3), но сам журнал контрактом не является: ни одной стороны, ни service-зависимости. Grounding поведения — `docs/MCR-566-incidents.md`.

## Инварианты

Прямого INV нет (честно). Смежный факт: INV-26 (метка, способная нести командную строку, хранится `unsaved`) — та же дисциплина «текст не в лог», но про harness-метки, не про этот журнал; не дублирую.

## Поведение (доки + код)

- `src-tauri/src/incidents.rs`, шапка: «MCR-566. A local, best-effort app log. No dependency on the service, no free text from the page, and no disk work on the command or terminal path.»
- `docs/MCR-566-incidents.md`: «The app writes `incidents-v1.json` in its configuration directory. The background service can be unavailable. The log stays on this device. It is separate from transcripts and does not capture errors seen only by the runner or service.»; «Both sides check `src/utils/incidentSites.json`. A group contains the reviewed area, operation and kind in `site`, an optional 12-character lowercase hexadecimal session ID, app version, first and last Unix timestamps in seconds, and a repeat count. Never add error text, commands, paths, drafts, credentials or message contents. Session IDs can link to local activity. Keep the file private.»; «The writer keeps up to 256 groups with a 96 KiB file limit. Groups expire after seven days without a repeat. Active groups retain their cumulative counts. Maintenance runs at startup and after an hour of inactivity. A full queue can drop events. Failed writes leave the previous snapshot in place, so the file may be stale. Logging never waits for disk on the input path.»
- `src-tauri/src/incidents.rs`, `merge`: «Expire inactive groups. A backward clock adjustment must not discard every group or leave future timestamps that prevent expiry.»
- `src-tauri/src/incidents.rs`, `writer`: «At most four snapshots per second. Overflow drops events, and a failed write leaves the previous snapshot intact.» и «Expire old snapshots on startup and hourly, even on quiet machines.»
- `src/utils/incidents.ts`, `incident`: «Return the original value to its UI. Never stringify it, classify its text, or include it in IPC. A storm uses one in-flight batch and a bounded map.» и catch-комментарий: «The log never generates its own incident.»
- Тест `no_free_text_or_invalid_session_survives`: лишний field `text` в JSON — ошибка десериализации (`deny_unknown_fields`); site вне словаря и session не-hex — отбрасываются.

## Метки

- D-статус: n/a (MCR-566).
- Реализация: **built**.

## Флаги и пробелы

1. **`docs/MCR-566-incidents.md` — инцидент-док, не модульный** (capability-map §3.7: «исторический контекст — `docs/MCR-566-incidents.md` (инцидент-док, не модульный)»; §5: архитектурного дока у incidents нет). Фактически он описывает поведение именно этого журнала; grounding взял его, классификацию карты не меняю — фиксирую как есть.
2. **Приватность файла**: «Keep the file private» (MCR-566-incidents.md) — сам `incidents.rs` не выставляет права; гарантия идёт от config folder, который `main.rs::get_config_dir` охраняет через `ipc::private_dir` (Unix `0o700`; Windows — защищённая DACL). Зависимость от внешнего свойства зафиксирована, не сглажена.
3. **Best-effort по замыслу**: полная очередь отбрасывает события; сбой записи оставляет предыдущий снапшот («the file may be stale»); «Logging never waits for disk on the input path». Документированное поведение, не дефект.
4. **No INV/K** — честно; способность тонкая (журнал-однушка + словарь), security-границы не несёт (закрытый словарь + `deny_unknown_fields` + session-hex — защита от свободного текста, не от угроз).
5. **`VERSION` = `CARGO_PKG_VERSION`**: группы ключуются (site, session, version) — счётчики не сливаются между версиями приложения; наблюдение из кода (`position(|r| r.site == e.site && r.session == e.session && r.version == VERSION)`), не флаг.
