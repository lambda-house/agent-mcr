# terminal-font — модульный спек (T0, сборка 6/7)

Дата: 2026-12-25. Репозиторий: `/home/sfss/agent-mcr-upstream` (read-only). Grounding: код и доки в состоянии, сверенном в capability-map (HEAD `311675e9`). Сборка/тесты не запускались — анализ статический.
База: `docs/specs/capability-map.md` (#6, §2 T0), `docs/specs/contracts.md`, `docs/specs/invariants.md`.

## Что делает модуль

Список установленных моноширинных шрифтов этой машины (скан fontdb + проверка глифов ttf-parser) и выбор гарнитуры/размера терминала (Settings → Terminal): имя чистится в одно CSS-имя, размер — целые пиксели в диапазоне 8–32, дефолт — системный моноширинный.

## Файлы и символы

- `src-tauri/src/fonts.rs`:
  - `installed_monospace()` — fontdb `load_system_fonts` + `even_advances`;
  - `monospace_families` — каждая семья один раз («the first spelling wins»), регистронезависимая сортировка; имена, начинающиеся с точки — скрытые системные шрифты macOS, отбрасываются;
  - `even_advances(data, index)` — ttf-parser; advance у символов `0 i l m M W ` равны и ≠ 0; fixed-pitch flag не используется;
  - тесты: `keeps_monospaced_families_once_sorted_without_hidden_ones`, `reads_no_advances_from_what_is_not_a_font`, `tells_monospaced_faces_by_their_glyphs` (macOS), `scans_the_system_without_failing`.
- `src-tauri/src/main.rs` — команда `terminal_fonts` (`spawn_blocking(fonts::installed_monospace)`, `unwrap_or_default`).
- `src/utils/terminalFont.ts`:
  - `TerminalFont {family, size}`, `TERMINAL_FONT_SIZE {min: 8, max: 32}`, `DEFAULT_TERMINAL_FONT {family: '', size: 13}`, `TERMINAL_FONT_FALLBACK` (`"SF Mono", Menlo, Monaco, monospace`);
  - `cleanFamily` (буквы/цифры/пробелы/`._+-`, ≤64 символов), `cleanSize`, `normalizeTerminalFont`, `terminalFontFamily`;
  - `fontAvailable`/`fontMonospaced` — probe по тексту страницы, не canvas;
  - `webMonospaceFamilies` — web-шрифты страницы (например, bundled JetBrains Mono);
  - `offeredFamilies`, `whenFontLoads` (status face'ов, не `document.fonts.check`);
  - `useTerminalFont` — zustand persist, ключ `agent-mcr-terminal-font`, localStorage, version 1.
- `src/components/TerminalSettings.tsx` — UI Settings → Terminal: draft-семантика ввода (`oneKeyApart`; pick → commit), datalist-подсказки, предупреждения missing/proportional, `useVisibleIncident('terminal.font.missing', missing)`.
- `src/utils/tauri.ts` — `installedMonospaceFonts()` (invoke `terminal_fonts`; один scan in flight — memo `fontScan`).

## Контракт

Прямого контракта в `contracts.md` **нет** (честно: K1–K17 не покрывают terminal-font). Команда `terminal_fonts` идёт через IPC-поверхность backend-commands (K3), но сама способность гарнитуры/размера контрактом не является; хранится в localStorage страницы, не в Rust-state.

## Инварианты

Прямого INV нет (честно).

## Поведение (доки + код)

- `docs/architecture/terminal-font.md` (модульный док существует): «`terminal_fonts` (`fonts.rs`) scans the font folders with `fontdb`, one scan at a time, and keeps the faces whose digits, letters and space `ttf-parser` finds equally wide. The fixed-pitch flag is not used: Monaco sets none, and GB18030 Bitmap sets it with no Latin letters.»; «The family is cleaned to one CSS name (letters, digits, spaces and `._+-`) before it is quoted in front of the fallback, `"SF Mono", Menlo, Monaco, monospace`, so it can never end the name or add a family.»; «Not offered in a memory window, which has no terminals and whose change the main window would not see.»
- `src-tauri/src/fonts.rs`, `even_advances`: «Whether a face's digits, letters and space all advance the same: what a terminal needs. The font's fixed-pitch flag decides nothing: Monaco sets none, and GB18030 Bitmap sets it with no Latin letters to draw.»
- `docs/architecture/terminal-font.md`, «Known limits of the scan»: «A font folder that hangs holds one blocking thread, and fontdb maps the files, so a file shortened during the scan can end the window's process (not the sessions). Reading the files instead was measured and not taken: about four times slower, with a peak of about 450 MB, as fontdb then reads each file whole.»
- `docs/architecture/terminal-font.md`, «Warnings»: «Settings warns of, but takes, a family that is not installed or whose narrow and wide letters differ (`fontAvailable`, `fontMonospaced`). Both are measured on page text, never on a canvas: WebKit's canvas and OffscreenCanvas do not draw a user-installed font (`~/Library/Fonts`), though page text does.»
- `docs/architecture/terminal-font.md`, «When it applies»: «A change reaches open terminals at once, but they fit only once it has settled (`RESIZE_SETTLE_MS`), and a typed family counts only on Enter, on leaving the field or on a pick: each refit makes the agents repaint.»
- `docs/architecture/terminal-font.md`, «Cell size»: «xterm 6, which measures its cells on an OffscreenCanvas, gets the fallback's cell size for such a font; its DOM renderer evens out the width with letter spacing, so columns still line up, while the WebGL renderer (`VITE_TERMINAL_WEBGL=1`, trial builds only) shows the fallback.»
- `src/utils/terminalFont.ts`, `cleanFamily`: «A family name as one CSS name. Everything but letters, digits, spaces and `._+-` goes: a quote, comma or backslash would end the name the terminal quotes, or add another family after it.»
- `src/utils/terminalFont.ts`, `whenFontLoads`: «Asks each face's status, not `document.fonts.check`: WebKit answers true for a web font that has not loaded.»
- `src/components/TerminalSettings.tsx`, комментарий: «Typed text is a draft until Enter, leaving the field, or a pick from the list: a half-typed name would make every terminal measure its cells again.»

## Метки

- D-статус: n/a.
- Реализация: **built**.

## Флаги и пробелы

1. **Известные лимиты скана задокументированы и приняты** (terminal-font.md): зависшая папка шрифтов держит один blocking thread; fontdb map'ит файлы — файл, укороченный во время скана, может закончить процесс окна (не сессий); чтение файлов вместо map'а замерено (~4x медленнее, пик ~450 MB) и не принято. Accepted limit, не баг — фиксирую как есть, не сглаживая.
2. **WebGL-рендерер показывает fallback** для шрифта с offscreen-cell-измерением (trial builds only, `VITE_TERMINAL_WEBGL=1`) — задокументировано в terminal-font.md; ограничение поверхности, не дефект.
3. **K/INV нет** — честно; способность тонкая (скан + persist + UI), без security-границы.
4. **`fontAvailable`/`fontMonospaced` возвращают `null` без layout** («null when it cannot tell») — UI трактует `false` как warning, `null` как «не могу сказать» (`missing = family !== '' && fontAvailable(family) === false`). Наблюдение из кода, не флаг.
