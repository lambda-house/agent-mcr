# secret-store — модульный спек (T0, сборка 2/7)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и доки в состоянии, сверенном в capability-map (HEAD `311675e9`). Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#2, §2 T0), `docs/specs/contracts.md` (K7), `docs/specs/invariants.md` (INV-11, INV-13, INV-33).

## Что делает модуль

Системное хранилище секретов (macOS Keychain / Windows Credential Manager / Linux Secret Service): один сервис-нейм на коннектор; секрет, прочитанный отсюда, никогда не попадает в state-файл, статус, tool-результат или лог.

## Файлы и символы

- `src-tauri/src/vault.rs`:
  - `Unavailable(pub &'static str)` — фиксированные слова отказа; ошибка самого хранилища не передаётся;
  - `Vault` trait — `get`/`set`/`delete`/`take`; `take_each`, `Taken`;
  - `Keychain` — реализация per-OS: macOS (`security_framework`), Windows (generic credential `<service>/<account>`), Linux (`keyring` + D-Bus Secret Service через zbus);
  - Linux-модуль: `DEADLINE` (5s), фиксированные слова `LOCKED`/`NO_SERVICE`/`UNREAD`/`LATE`/`PROMPTED`, `Fault`, `fault_of`, `why`, `log_line`;
  - `KEYCHAIN_REFUSED`, `TOO_LATE` — фиксированные `Unavailable`;
  - `STORE_NAME` — как хранилище названо в диалогах («the macOS Keychain» / «Windows Credential Manager» / «your desktop keyring»); у страницы те же слова (`secretStoreName` в `src/utils/harness.ts`);
  - `STORE_NOTE` — примечание о принятом лимите (Windows/Linux; на macOS — `None`);
  - `unlock()` — только Linux, только приложение, по действию человека, ожидание ≤ 2 минут;
  - `text_of`/`NOT_TEXT` — значение не-текст ≠ missing;
  - `Held` — in-memory fake под `cfg(test)`.

## Контракт

Прямой контракт: **K7** («vault ↔ держатели секретов», contracts.md). Стороны: secret-store ↔ slack (токены бота), memory-service (sign-in), profiles-roles (digest `roles.yaml`), frontend/приложение (разблокировка по действию человека). Текут **данные** — токены/sign-in/digest; чтение секрета из vault никогда не попадает в state-файл, статус, tool-результат или лог; **управление** — приложение разблокирует хранилище только по действию человека и никогда не читает секрет; сервис не разблокирует и не поднимает prompt'ы; заблокированное/отказавшее хранилище ≠ «токена нет» (`Unavailable` — отдельный тип). Текст K7 не дублирую.

## Инварианты

Несёт: **INV-11** (токены только в vault; ни в файле, ни в state, ни в логе, ни в конфиге/окружении сессии; locked ≠ missing), **INV-13** (токены никогда в `slack-state.json`), **INV-33** (digest ролей в secret store). Только ссылки, текст не дублирую.

## Поведение (доки + код)

- `src-tauri/src/vault.rs`, шапка: «Where the service keeps credentials: the macOS Keychain, Windows Credential Manager or, on Linux, the desktop's Secret Service; one service name per connector. A secret read from here never goes into a state file, a status, a tool result or a log line.»
- `src-tauri/src/vault.rs`, `Unavailable`: «The store did not say whether a secret is there: it is locked, it refused this program, or it did not answer. Never taken for "not there", because a missing token ends a sign-in. The words are fixed, so they may be shown to the operator and in a tool result; the store's own error is not passed on.»
- `docs/AGENT_HARNESS_DESIGN.md`, D17 (через K7/INV-11): «the Slack tokens and the memory sign-in are held by the harness service alone in the system's secret store (`vault.rs`): the macOS Keychain, Windows Credential Manager (built with D13), and on Linux the desktop's Secret Service over D-Bus (gnome-keyring, KWallet, KeePassXC); never in a file. A store that is locked, refuses or does not answer is never taken for a missing token: the sign-in is kept and the reason is shown».
- `CLAUDE.md`, «Never»: «Tokens live in the vault only: never in a state file, status, tool result, log, audit, or a session's config or environment. Where a token is sent comes from the vault, never from a state file (any process can write it). The app may unlock the vault but never reads a secret; the service never unlocks or raises a prompt.»
- `src-tauri/src/vault.rs`, `unlock()`: «Unlock the desktop keyring because the person asked for it in the app: the keyring shows its own prompt, waited for at most two minutes. Only the app calls this, on the person's action, and it reads no secret; the harness service never unlocks (MCR-177). Nothing to do on other systems.» — на других ОС возвращает `Ok(())` ничего не делая.
- `src-tauri/src/vault.rs`, `STORE_NOTE`: «What the person should know before a secret is kept there: Credential Manager and the Secret Service keep no rule per program, and a locked keyring asks for its password first.»; Windows-текст: «Other programs that run as you, agents included, can read it there while you are logged in.»
- `src-tauri/src/vault.rs`, `text_of`: «A secret as text. A value that is not text was not written by this program: it is no missing secret, because a missing token ends a sign-in.»
- Потребители (код): `slack.rs` («`use crate::vault::{Keychain, Unavailable, Vault};`»), `memory.rs` (`Link` — единственный держатель sign-in; `vault::KEYCHAIN_REFUSED` → `Fail::Vault`), `roles.rs` (`known_vault`/`mark_known` — digest `roles.yaml` в secret store, INV-33), `harness.rs` (поле `roles_known: Box<dyn crate::vault::Vault>`), `harness/unit_runtime.rs`.

## Метки

- D-статус: **proposed** (D17, 2026-11-26 — «Proposed, awaits the owner's signature»).
- Реализация: **built** — расхождение меток вживую (замечание L карты; статус K7).

## Флаги и пробелы

1. **D17 proposed при built-коде** (замечание L): две метки обязательны; спек не читает ярлык D17 как факт подписания и наоборот.
2. **Принятый лимит (не баг)**: «Credential Manager and the Secret Service keep no rule per program, so any program that runs as the person, agents included, can read the tokens while the store is unlocked» (D17 «Stated plainly», через K7/INV-11); `STORE_NOTE` говорит об этом в диалогах. Vault — не стена от программ того же пользователя.
3. **Keychain access list**: «asks first (not verified for these items, MCR-91)» (K7 flag) — не проверено в этом проходе; «не найдено» прямо.
4. **Выделенного модульного дока нет**: в `docs/architecture/` (32 файла) vault-дока нет; grounding — D17 + шапка кода (capability-map §3.2).
5. **Held — только cfg(test)**: дисциплина INV-34 («No test reaches the Keychain or the live service»); `Memory::open` takes an in-memory vault under `cfg(test)`.
6. **Linux unlock**: prompt, на который никто не отвечает, держит spawned-поток, а не вызывающего (комментарий кода: «A prompt nobody answers keeps this thread, not the caller»); вызывающий ждёт ≤ 2 минут и получает ошибку по таймауту.
