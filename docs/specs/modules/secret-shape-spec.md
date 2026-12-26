# secret-shape — модульный спек (T0, сборка 4/7)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и доки в состоянии, сверенном в capability-map (HEAD `311675e9`). Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#4, §2 T0), `docs/specs/contracts.md`, `docs/specs/invariants.md`.

## Что делает модуль

Эвристика «похоже на учётные данные» в тексте, выданном агентом или терминалом (MCR-124 M9, MCR-125): defense-in-depth рядом с правилом «no secrets» — такой текст хранится на диске или вставляется куда-то ещё; отказ называет место и никогда не повторяет совпадение.

## Файлы и символы

- `src-tauri/src/secret_shape.rs`:
  - `looks_secret(s: &str) -> bool` — единственный pub символ;
  - `PREFIXES` (13: `xoxb-`, `xoxp-`, `xapp-`, `ghp_`, `gho_`, `ghs_`, `ghu_`, `ghr_`, `github_pat_`, `sk-ant-`, `sk-proj-`, `sk-svcacct-`, `glpat-`) + ≥16 token-символов;
  - отдельные формы: `sk-` + ≥20 alnum; `AKIA` + ≥16 upper/digit; `Bearer ` + ≥20 token-символов; `-----BEGIN` + `PRIVATE KEY`;
  - тест: `credential_shapes_are_found_and_ordinary_words_are_not` (+ хелпер `fakes()`).
- Ре-экспорт: `src-tauri/src/cockpit.rs` — «`pub use crate::secret_shape::looks_secret;`».

## Контракт

Прямого контракта в `contracts.md` **нет** (честно: K1–K17 не покрывают secret-shape). Потребители: `cockpit.rs` (текст на диск: `text()` + константа `SECRET` — «Cockpit text is shown and kept on disk: never put a secret in it»), `reference_links.rs` (`address()` — отказ «it looks like it holds a credential: an address here holds none»), Copy as task (MCR-125, через cockpit). Capability-map §2: `reference-links` (#13) и `cockpit` (#17) зависят от secret-shape.

## Инварианты

Прямого INV нет (честно). Смежный факт: INV-11 (секреты только в vault) — secret-shape не хранит секреты, а отказывает в их форме; это разные слои (defense in depth, не замена INV-11).

## Поведение (доки + код)

- `src-tauri/src/secret_shape.rs`, шапка: «What looks like a credential in text an agent or a terminal produced (MCR-124 M9, MCR-125). Defence in depth beside "no secrets" in the guides: such text is kept on disk or pasted elsewhere. A refusal names the place and never repeats the match.» и «`cockpit::looks_secret` is this function (re-exported), so the cockpit and Copy as task refuse the same shapes.»
- `docs/architecture/cockpit.md`: «Cockpit text goes to disk. Credential shapes are refused (`secret_shape::looks_secret`, the one detector), and a refusal never repeats the match.»
- `src-tauri/src/cockpit.rs`, doc-комментарий перед re-export: «Whether text holds what looks like a credential (MCR-124, M9): the one detector in `secret_shape`, also used by Copy as task (MCR-125). A refusal names the place and never repeats the match. Refusals for other reasons say what they found missing in words, without the caller's value, so no text a check let through comes back in an error.»
- `src-tauri/src/secret_shape.rs`, комментарий к префиксам: «The prefixes of the tokens and keys this operator's tools use, followed by enough token characters to be one, an AWS key id, a bearer token, and a private key block.»; правило начала слова: «A word that starts here, not the middle of one».
- Тест: «the ghp_ prefix of a token», «AKIA keys rotate», «a Bearer token» и подобные ordinary words — не ловятся (недостаточно token-символов после префикса).
- Тестовые фейки собираются в рантайме: «Fake credentials, put together at run time so that no scanner takes this file for a leak.»

## Метки

- D-статус: n/a.
- Реализация: **built**.

## Флаги и пробелы

1. **Выделенного модульного дока нет** (capability-map §3.4: «выделенного дока нет; упомянут в `docs/architecture/cockpit.md`»; §5 — secret_shape в списке без доков). Grounding: шапка кода + cockpit.md + потребители.
2. **Эвристика, не гарантия**: список префиксов закрыт («The prefixes of the tokens and keys this operator's tools use»); секрет вне списка форм не ловится. Это defense-in-depth (шапка), не стена; спек не заявляет полноту detection.
3. **Асимметрия word-start**: ветка `Bearer ` не применяет правило начала слова («A word that starts here, not the middle of one»), которое применяется к префиксам, `sk-` и `AKIA` — строка вида «myBearer<20+ симв.» будет отказана. Направление безобидное (отказ, не утечка), но с зафиксированным правилом расходится; не сглаживаю — accident это или замысел, решает owner/future-PR.
4. **No INV/K** — честно; способность тонкая (один pub fn, файл ~73 строки) — флагую как есть, не полирую.
