# Глибокий технічний аудит коду Aether Suite (`v3.1.0`)

**Дата аудиту:** 24.12.2026  
**Обсяг перевірки:** 100% вихідного коду (`Cargo.toml`, `build.rs`, `src/**` — усі 7 UI-модулів, рендерери Direct2D/DirectWrite та GDI+, IPC, WinRT/COM/WMI/WinHTTP/OLE інтеграції)  
**Контекст архітектури:** чистий Rust на Windows 11 (`#![windows_subsystem = "windows"]`), `panic = "abort"` у `release`, `WS_EX_LAYERED` + `UpdateLayeredWindow`, Direct2D + GDI+ fallback + `FrostedBackdrop`, подвійний режим виконання модулів (окремі процеси `--module <name>` та `SingleProcessMode` на ізольованих STA-потоках в одному `AetherSuite.exe`).

---

## Зведена статистика та результати збірки (Категорія 7)

| Перевірка | Статус | Результат |
|---|---|---|
| `cargo check --all-targets --offline` | ✅ PASSED | `0` помилок |
| `cargo test --offline` | ✅ PASSED | `62` unit-тести пройдено, `0` збоїв (`1` doctest ignored) |
| `cargo clippy --all-targets --offline` | ❌ FAILED (`exit 1`) | `1` помилка компіляції (`clippy::not_unsafe_ptr_arg_deref` у `src/services/explorer_sync.rs:80`) + `68` попереджень |

### Розподіл знайдених проблем за критичністю

| Рівень | Кількість | Короткий зміст |
|---|---|---|
| **`[CRITICAL]`** | **5** | Псування/обрізання `AetherSuite.exe` (6 МіБ ліміт `inflate_raw` та ігнорування помилок WinHTTP), self-kill гонитва автооновлення до перезапуску, `OnceLock` гонитва з `panic = "abort"`, UTF-8 паніка `s.truncate(pos)` у назвах треків, повне затирання `settings.json` користувача у VS Code |
| **`[HIGH]`** | **8** | Помилка компіляції `clippy`, витоки потоків/хуків/OLE у `SingleProcessMode`, re-entrancy `WndProc` під `RefCell::try_borrow_mut()`, відсутність `WM_CAPTURECHANGED` (витік `timeBeginPeriod(1)` 24/7 та залипання вікон), 10–30 с затор DDC/CI у `Dashboard`, важкі синхронні I/O та COM у `WndProc`, неатомарний запис JSON-конфігів, щокадрові CPU→GPU алокації у `Direct2DCanvas::draw_bitmap` |
| **`[MEDIUM]`** | **5** | Масовий дисбаланс `CoInitializeEx` та повторні `LoadLibraryW`, витоки WinRT-потоків/подій/`HGLOBAL` на ранніх `return`, колізії координат мультимоніторності та `WM_DPICHANGED`, гонитва `drain_pocket_inbox` + невидимі елементи `7..24` у `Pocket` + ріст `%TEMP%`/`icon_cache`, мертве вікно `hot_zone` із таймером 85 мс + `connect_wifi_network` + JSONC у `theme_sync` |
| **`[LOW]`** | **2** | Дубльовані гілки `if/else` (`clippy::if_same_then_else`) та 67 попереджень `clippy`; сурогатні пари UTF-16 у `WM_CHAR` і накопичення похибки `f32` у `marquee_offset` |

### Матриця покриття за 7 категоріями аудиту

| Категорія | Знайдені проблеми (ID) |
|---|---|
| **1. Re-entrancy у Win32 `WndProc` та паніки (`panic = "abort"`)** | `C-03`, `C-04`, `H-03` |
| **2. Витоки пам'яті, GDI / USER, Direct2D та COM/WinRT ресурсів** | `H-02`, `H-04`, `H-08`, `M-01`, `M-02`, `M-04` |
| **3. Лаги, мікрофризи UI, зайве навантаження CPU/GPU у фоні** | `H-04`, `H-05`, `H-06`, `H-08`, `M-05` |
| **4. Багатопотоковість, `SingleProcessMode` та синхронізація** | `C-02`, `C-03`, `H-02`, `H-05`, `M-02` |
| **5. Віконна логіка, мультимоніторність, Per-Monitor DPI v2 та фокус** | `H-03`, `H-04`, `M-03`, `M-04`, `M-05`, `L-02` |
| **6. Надійність конфігів, IPC та файлових операцій** | `C-01`, `C-02`, `C-05`, `H-07`, `M-04`, `M-05` |
| **7. Якість збірки та статичний аналіз** | `H-01`, `L-01` |

---

## `[CRITICAL]` — Критичні проблеми (краші, втрата даних, пошкодження бінарника)

### `C-01` `[CRITICAL]` — Обрізання та пошкодження `AetherSuite.exe` під час автооновлення (ігнорування помилок WinHTTP + слабка перевірка PE + жорсткий ліміт `6 МіБ` у `inflate_raw`)
- **Категорії:** 6 (Автооновлення / файлові операції), 1 (Цілісність процесу)
- **Файли та рядки:**
  - [src/ecosystem.rs:1193-1225](src/ecosystem.rs#L1193-L1225) (`https_download_follow_redirects`)
  - [src/ecosystem.rs:1057-1103](src/ecosystem.rs#L1057-L1103) (`is_valid_pe_executable`, `extract_exe_from_update_payload`)
  - [src/ecosystem.rs:1342-1364](src/ecosystem.rs#L1342-L1364) (`download_and_apply_update`)
  - [src/services/preview/zip_deflate.rs:91-120](src/services/preview/zip_deflate.rs#L91-L120), [311-312](src/services/preview/zip_deflate.rs#L311-L312), [405-407](src/services/preview/zip_deflate.rs#L405-L407), [428-430](src/services/preview/zip_deflate.rs#L428-L430) (`zip_extract_entry_from_file_with_entries`, `inflate_raw`)
- **Механізм багу:**
  1. У `https_download_follow_redirects` якщо під час завантаження стається обрив мережі / TLS reset і `WinHttpQueryDataAvailable` ([рядок 1195](src/ecosystem.rs#L1195)) або `WinHttpReadData` ([рядок 1207](src/ecosystem.rs#L1207)) повертає `Err`, або розмір перевищує `max_bytes` ([рядок 1213](src/ecosystem.rs#L1213)), цикл виконує `break` замість `return Err(...)` і повертає `Ok((200, None, partial_body))`. Заголовок `Content-Length` не звіряється з `body.len()`.
  2. Якщо реліз упаковано в `AetherSuite-win64-portable.zip`, `extract_exe_from_update_payload` розпаковує `.exe` через `zip_extract_entry_from_file_with_entries` → `inflate_raw` ([src/services/preview/zip_deflate.rs:312](src/services/preview/zip_deflate.rs#L312)), який був написаний для текстового прев'ю `Quick Look` і має жорстке обмеження `const MAX_OUT: usize = 6 * 1024 * 1024;`. При досягненні 6 МіБ декомпресор **мовчки повертає `Some(truncated_6mb_vec)`** ([рядки 406](src/services/preview/zip_deflate.rs#L406), [429](src/services/preview/zip_deflate.rs#L429)), не перевіряючи ні `out.len() == entry.uncompressed_size as usize`, ні контрольної суми `CRC-32` із ZIP Central Directory.
  3. Далі `is_valid_pe_executable` ([src/ecosystem.rs:1057-1063](src/ecosystem.rs#L1057-L1063)) перевіряє лише `bytes.len() >= 100_000`, `MZ` та `PE\0\0` на початку файлу. Обрізаний файл проходить перевірку, робочий `AetherSuite.exe` перейменовується в `.old.exe`, а на його місце записується битий виконуваний файл — програма перестає запускатися.
- **Рішення (без нових крейтів):**
  - У `https_download_follow_redirects` повертати `Err(...)` на будь-якій помилці `WinHttpQueryDataAvailable` / `WinHttpReadData` та при перевищенні `max_bytes`; зчитувати `WINHTTP_QUERY_CONTENT_LENGTH` і перевіряти точний збіг `body.len()` із очікуваним розміром.
  - У `zip_deflate.rs` розділити публічні функції на `inflate_raw_preview` (ліміт 6 МіБ для Quick Look) та `inflate_raw_exact(data, expected_size, expected_crc32, max_limit)` (ліміт до 96 МіБ для оновлень): зчитувати `crc32` з Central Directory (offset `+16`), повертати `None`, якщо `out.len() != expected_size` або табличний IEEE `crc32(&out) != expected_crc32` (функція `crc32_ieee` вже реалізована в [src/services/share_prep.rs:88-105](src/services/share_prep.rs#L88-L105)).
  - У `is_valid_pe_executable` додатково перевіряти таблицю секцій PE (`NumberOfSections`, для кожної секції `PointerToRawData + SizeOfRawData <= bytes.len()`), а за наявності `SHA256SUMS.txt` у релізі — валідувати хеш або підтримувати відкат `.old.exe` → `.exe` при помилці запуску.

---

### `C-02` `[CRITICAL]` — Стан гонитви (Self-Kill Race) під час автооновлення: Лаунчер завершує власний процес до запуску нової версії
- **Категорії:** 4 (Багатопотоковість / завершення процесів), 6 (Автооновлення / IPC)
- **Файли та рядки:**
  - [src/ecosystem.rs:1358-1364](src/ecosystem.rs#L1358-L1364) (`download_and_apply_update`)
  - [src/modules/launcher/window.rs:1036-1050](src/modules/launcher/window.rs#L1036-L1050), [1784-1788](src/modules/launcher/window.rs#L1784-L1788), [2039-2043](src/modules/launcher/window.rs#L2039-L2043)
- **Механізм багу:**
  - `HitId::ApplyUpdate` запускає `download_and_apply_update` у фоновому потоці `std::thread::spawn` **усередині процесу Лаунчера**.
  - Після запису нового `.exe` рядок `1358` викликає `broadcast_msg(MSG_SUITE_QUIT_ALL, 0)` (що надсилає `PostMessageW(MSG_SUITE_QUIT_ALL)` усім вікнам із класом `"Aether*"`, **включно з `hwnd` самого Лаунчера**) і одразу засинає у `wait_all_modules_stopped(2000)` (`thread::sleep(25ms)`).
  - Головний потік Лаунчера миттєво обробляє `MSG_SUITE_QUIT_ALL` ([window.rs:1785](src/modules/launcher/window.rs#L1785)), викликає `PostQuitMessage(0)`, виходить із `run_launcher()` та `main()`, і Windows завершує весь процес через `ExitProcess(0)`, **знищуючи фоновий потік оновлення посеред сну до виконання рядка `1360` (`Command::new(&cur_exe).spawn()`)**.
  - Додатково, якщо фоновий потік випадково встигне першим, виклик `std::process::exit(0)` ([рядок 1363](src/ecosystem.rs#L1363)) пропускає деструктор `TrayIcon::drop`, залишаючи «мертву» іконку в системному треї Windows до наведення курсора.
- **Рішення:**
  - У фоновому потоці `download_and_apply_update` зупиняти лише модулі через `stop_all_modules()` + `wait_all_modules_stopped(2000)`, не надсилаючи `MSG_SUITE_QUIT_ALL` самому Лаунчеру, а після готовності надсилати головному вікну `WM_APP_UPDATE_READY_RESTART`: головний потік чисто виходить із циклу `GetMessageW`, виконує `Drop` для `TrayIcon` і single-instance м'ютекса Лаунчера (`CloseHandle`), і лише після звільнення м'ютекса викликає `Command::new(&cur_exe).spawn()` перед поверненням із `run_launcher()`.

---

### `C-03` `[CRITICAL]` — Стан гонитви ініціалізації `OnceLock` у `theme_sync` → миттєвий краш `panic = "abort"`
- **Категорії:** 1 (`panic = "abort"` / `.expect()`), 4 (Багатопотоковість / `SingleProcessMode`)
- **Файл та рядки:** [src/services/theme_sync.rs:1000-1041](src/services/theme_sync.rs#L1000-L1041) (`enqueue_ecosystem_sync`)
- **Механізм багу:**
  - Усередині ініціалізатора `QUEUE.get_or_init(|| { ... })` створюється потік `aether-theme-sync` ([рядок 1007](src/services/theme_sync.rs#L1007)), який на першому ж рядку ([рядок 1010](src/services/theme_sync.rs#L1010)) виконує:
    ```rust
    let q_ref = QUEUE.get().expect("ecosystem sync queue initialized");
    ```
  - Стандартний `OnceLock::get_or_init` записує ініціалізоване значення в комірку **лише після того**, як замикання поверне `q` у батьківському потоці. Якщо планувальник Windows перемкне контекст на щойно створений потік до виходу батьківського потоку з `get_or_init`, `QUEUE.get()` поверне `None`, спрацює `.expect(...)`, і при `panic = "abort"` процес миттєво завершиться без логів (у `SingleProcessMode` впадуть усі модулі одночасно при першій зміні шпалер або натисканні синхронізації теми).
- **Рішення:**
  - Зберігати в `OnceLock` тип `Arc<EcosystemSyncQueue>`: створити `let q = Arc::new(EcosystemSyncQueue { ... });`, клонувати `let q_worker = Arc::clone(&q);` у замикання потоку і повернути `q` з `get_or_init`, повністю прибравши `.expect(...)`.

---

### `C-04` `[CRITICAL]` — Паніка UTF-8 (`panic = "abort"`) у `clean_track_title` при відтворенні треків з Unicode-символами різної байтової довжини регістру
- **Категорії:** 1 (`panic = "abort"` / індексація рядків)
- **Файл та рядки:** [src/ecosystem.rs:887-911](src/ecosystem.rs#L887-L911) (зокрема [рядки 897-905](src/ecosystem.rs#L897-L905))
- **Механізм багу:**
  - Код очищення назви треку перед пошуком тексту пісні на `lrclib.net` виконує:
    ```rust
    let lower = s.to_lowercase();
    if let Some(pos) = lower.find(&pat.to_lowercase()) {
        s.truncate(pos);
    }
    ```
  - У Unicode переведення в нижній регістр змінює довжину UTF-8 представлення в байтах для низки літер: наприклад, велика турецька `'İ'` (`U+0130`, **2 байти** `0xC4 0xB0`) перетворюється на `"i\u{307}"` (**3 байти** `0x69 0xCC 0x87`), а велика `'ẞ'` (`U+1E9E`, **3 байти**) — на `"ss"` (**2 байти**).
  - Зміщення `pos`, знайдене у `lower`, не збігається зі зміщенням у `s` і потрапляє всередину багатобайтового UTF-8 символу в `s`. Виклик `s.truncate(pos)` гарантовано панікує (`byte index is not a char boundary`) і при `panic = "abort"` миттєво вбиває `Widget` (або весь `AetherSuite.exe` у `SingleProcessMode`), щойно користувач увімкне такий трек з суфіксом `(Official Video)` / ` - Topic` при відкритій панелі тексту пісні.
- **Рішення:**
  - Оскільки всі патерни в списку (`" (official"`, `" [official"`, `" - topic"` тощо) складаються виключно з ASCII-символів, шукати входження без створення `to_lowercase()`-рядка через `s.char_indices()`:
    ```rust
    if let Some((byte_idx, _)) = s.char_indices().find(|&(i, _)| {
        s.get(i..i + pat.len()).is_some_and(|sub| sub.eq_ignore_ascii_case(pat))
    }) {
        s.truncate(byte_idx);
    }
    ```

---

### `C-05` `[CRITICAL]` — Повне затирання користувацького `settings.json` у VS Code при застосуванні пресету теми з Лаунчера
- **Категорії:** 6 (Безпечність перезапису зовнішніх конфігів користувача)
- **Файл та рядки:** [src/suite_ipc.rs:904-950](src/suite_ipc.rs#L904-L950) (зокрема [рядок 936](src/suite_ipc.rs#L936))
- **Механізм багу:**
  - `apply_vscode_preset` виконує `std::fs::copy(&preset_file, &settings_path)` прямо поверх `%APPDATA%\Code\User\settings.json`.
  - Хоча на рядках `932-935` створюється резервна копія `settings.backup_<ts>.json` (результат `let _ = std::fs::copy(...)` навіть не перевіряється — якщо бекап не створився, перезапис усе одно продовжується!), робочий `settings.json` користувача повністю замінюється пресетом, знищуючи всі налаштування IDE (шляхи до SDK/rust-analyzer/Python, шрифти, проксі, лінтери, термінали). В UI Лаунчера користувача про знищення існуючих налаштувань ніяк не попереджають.
- **Рішення:**
  - Спочатку гарантовано перевіряти успішність створення бекапу (`?`), парсити існуючий `settings.json` із підтримкою JSONC (попередньо стрипаючи `//` та `/* */` коментарі й висячі коми поза рядковими літералами) у `serde_json::Value::Object`, поверх нього оновлювати **лише** ключі візуальної теми з пресету (не видаляючи сторонні ключі користувача) і записувати атомарно. Якщо існуючий `settings.json` містить невалідний синтаксис — повертати `Err` і не чіпати файл користувача.

---

## `[HIGH]` — Високопріоритетні проблеми (витоки ресурсів/потоків, мікрофризи, re-entrancy, помилка clippy)

### `H-01` `[HIGH]` — Збій `cargo clippy --all-targets --offline` через публічні безпечні функції, що приймають сирий `*const ITEMIDLIST`
- **Категорії:** 7 (Якість збірки та статичний аналіз)
- **Файл та рядки:** [src/services/explorer_sync.rs:78-94](src/services/explorer_sync.rs#L78-L94) та [109-144](src/services/explorer_sync.rs#L109-L144)
- **Механізм багу:**
  - Функції `pub fn sh_get_name(pidl: *const ITEMIDLIST, sigdn: SIGDN) -> String` та `pub fn extract_icon_bitmap_once(pidl: *const ITEMIDLIST, size: i32) -> Option<Bitmap>` оголошені публічними без `unsafe`, але передають сирий вказівник `pidl` у Win32 Shell API (`SHCreateItemFromIDList`), який читає пам'ять за цим вказівником. Це порушує lint рівня `deny` `clippy::not_unsafe_ptr_arg_deref` (рядок `80:63`), через що `cargo clippy` завершується з помилкою.
- **Рішення:**
  - Змінити сигнатури обох внутрішніх хелперів на `pub(crate) unsafe fn` і задокументувати інваріант валідного `ITEMIDLIST`.

---

### `H-02` `[HIGH]` — Витоки потоків, дескрипторів каталогів, `WH_KEYBOARD_LL`, `RegisterHotKey` та порушення життєвого циклу OLE у `SingleProcessMode`
- **Категорії:** 2 (Витоки системних ресурсів / COM / OLE), 4 (`SingleProcessMode` / чисте завершення потоків)
- **Файли та рядки:**
  - `Island`: [src/modules/island.rs:94](src/modules/island.rs#L94), [648-658](src/modules/island.rs#L648-L658), [702-705](src/modules/island.rs#L702-L705), [770-813](src/modules/island.rs#L770-L813), [848-854](src/modules/island.rs#L848-L854)
  - `Pocket`: [src/modules/pocket.rs:1108-1120](src/modules/pocket.rs#L1108-L1120), [1153-1156](src/modules/pocket.rs#L1153-L1156), [1252-1259](src/modules/pocket.rs#L1252-L1259), [1298-1304](src/modules/pocket.rs#L1298-L1304)
  - `Spotlight`: [src/modules/spotlight.rs:774-777](src/modules/spotlight.rs#L774-L777), [871-877](src/modules/spotlight.rs#L871-L877)
  - `Dashboard`: [src/modules/dashboard/window.rs:142-145](src/modules/dashboard/window.rs#L142-L145), [944](src/modules/dashboard/window.rs#L944), [1144-1151](src/modules/dashboard/window.rs#L1144-L1151), [1512-1532](src/modules/dashboard/window.rs#L1512-L1532)
  - `Desktop2`: [src/modules/desktop2/window.rs:2137-2148](src/modules/desktop2/window.rs#L2137-L2148), [2643-2671](src/modules/desktop2/window.rs#L2643-L2671)
  - `DirWatcher`: [src/win_utils.rs:1706-1755](src/win_utils.rs#L1706-L1755)
  - `Launcher`: [src/modules/launcher/window.rs:872](src/modules/launcher/window.rs#L872), [1541](src/modules/launcher/window.rs#L1541), [1786](src/modules/launcher/window.rs#L1786), [2034-2043](src/modules/launcher/window.rs#L2034-L2043)
- **Механізм багу:**
  1. **Відсутність `DestroyWindow` при `PostQuitMessage(0)`:** Усі 7 модулів при отриманні `ACT_MODULE_QUIT` або `MSG_SUITE_QUIT_ALL` викликають `PostQuitMessage(0)` напряму, не викликаючи `DestroyWindow(hwnd)`. Через це обробник `WM_DESTROY` не виконується під час виходу з циклу `GetMessageW`, а `_instance_guard` (`CloseHandle(mutex)`) звільняє single-instance м'ютекс ще **до** того, як ядро Windows знищить вікно під час завершення потоку.
  2. **Вічні Bluetooth-потоки та незнятий `WH_KEYBOARD_LL` у `Island`:** Після виходу з циклу `GetMessageW` ([src/modules/island.rs:852](src/modules/island.rs#L852)) функція `run()` одразу повертається: `ISLAND_HWND_ATOMIC` **ніколи не обнуляється**, тому фоновий Bluetooth-потік ([рядки 778-813](src/modules/island.rs#L778-L813)), який перевіряє `if ISLAND_HWND_ATOMIC.load(...) == 0 { break; }`, у `SingleProcessMode` залишається працювати назавжди. Кожне вимкнення/увімкнення `Island` або перемикання `SingleProcessMode` породжує ще один безсмертний потік, що кожні 8 с опитує Bluetooth і шле `WM_APP_ISLAND_EVENT` у мертвий/перевикористаний `HWND`. Також не викликається `UnhookWindowsHookEx(app.kb_hook)` і не очищується `APP` у TLS.
  3. **`OleUninitialize()` при живому OLE `IDropTarget` у `Pocket`:** На [рядку 1303](src/modules/pocket.rs#L1303) `OleUninitialize()` викликається тоді, коли `strip_hwnd` ще не знищений, `RevokeDragDrop(strip_hwnd)` не викликаний (він був лише в `WM_DESTROY` на рядку `1113`), а `APP` у TLS досі утримує поверхні та GDI+ об'єкти.
  4. **Вічні потоки `spawn_dir_watcher` у `SingleProcessMode`:** `spawn_dir_watcher` ([src/win_utils.rs:1706-1755](src/win_utils.rs#L1706-L1755)) викликає синхронний `ReadDirectoryChangesW(..., None, None)`. При зупинці `Dashboard` (1 потік) або `Desktop2` (2 потоки) у `SingleProcessMode` ці потоки та відкриті дескриптори каталогів `HANDLE` висять заблокованими в ядрі нескінченно, поки у відповідній папці не зміниться якийсь файл.
  5. **Нескинуті глобальні статики та обрив потоків при виході з Лаунчера:** При зупинці `Dashboard` не скидаються `DASH_OPEN_ATOMIC` і `DRAG_SLIDER_ATOMIC`; при зупинці `Widget` — `IS_DRAGGING_ATOMIC`. А вибір пункту трею «Вийти з Лаунчера» ([launcher/window.rs:1541](src/modules/launcher/window.rs#L1541)) у `SingleProcessMode` завершує `main()` (`ExitProcess`), миттєво вбиваючи всі 6 потоків модулів без зняття хуків та іконок трею.
- **Рішення:**
  - У кожному модулі при команді виходу викликати `DestroyWindow(hwnd)` (а `PostQuitMessage(0)` — лише в `WM_DESTROY`), і додатково після циклу `GetMessageW` виконувати детермінований блок очищення перед `drop(_instance_guard)`: обнулення всіх `*_ATOMIC`, `UnhookWindowsHookEx`, `UnhookWinEvent`, `UnregisterHotKey`, `revoke_file_drop_target`, `DestroyWindow` усіх допоміжних/основних `HWND`, очищення `*cell.borrow_mut() = None` (що також скине `MediaSubGuard` і канали воркерів), і лише після цього — `OleUninitialize()` / `CoUninitialize()`.
  - Перевести `spawn_dir_watcher` на асинхронний `FILE_FLAG_OVERLAPPED` із парою подій `CreateEventW` (`io_event`, `stop_event`) + `WaitForMultipleObjects` + `CancelIoEx`, повертаючи `DirWatcherGuard`, чий `Drop` сигналізує `stop_event` і миттєво завершує потік.
  - У `Launcher` при виході в режимі `single_process_mode == true` попередньо викликати `stop_all_modules()` + `wait_all_modules_stopped(1500)`.

---

### `H-03` `[HIGH]` — Re-entrancy та модальні цикли повідомлень під час активного `RefCell::try_borrow_mut()` у `WndProc`
- **Категорії:** 1 (Re-entrancy у Win32 `WndProc`), 5 (Віконна логіка / фокус / Z-order)
- **Файли та рядки:**
  - `Desktop2`: [src/modules/desktop2/window.rs:371-406](src/modules/desktop2/window.rs#L371-L406), [1839-1845](src/modules/desktop2/window.rs#L1839-L1845), [1954](src/modules/desktop2/window.rs#L1954), [2362-2372](src/modules/desktop2/window.rs#L2362-L2372) та [src/modules/desktop2/menu.rs:387](src/modules/desktop2/menu.rs#L387), [397](src/modules/desktop2/menu.rs#L397)
  - `Launcher`: [src/modules/launcher/window.rs:755-762](src/modules/launcher/window.rs#L755-L762), [1100-1134](src/modules/launcher/window.rs#L1100-L1134), [1745-1763](src/modules/launcher/window.rs#L1745-L1763)
  - `Widget`: [src/modules/widget/window.rs:1230-1235](src/modules/widget/window.rs#L1230-L1235)
- **Механізм багу:**
  - Обгортка `with_app` у всіх модулях використовує `cell.try_borrow_mut()` — це захищає від подвійного `borrow_mut()` (`abort`), але означає, що **будь-яке рекурсивне або модальне повідомлення `WndProc` під час утримання `with_app` мовчки ігнорується** (`with_app` повертає `None`):
    1. **`Desktop2` (`show_explorer_context_menu` та `send_to_recycle_bin`):** Викликаються всередині `with_app`. Модальне меню Провідника (`TrackPopupMenu` + `IContextMenu::InvokeCommand`) та системний діалог видалення в Кошик (`SHFileOperationW` без `FOF_SILENT`) крутять власний цикл повідомлень потоку, поки `APP` заблоковано! Усі таймери, `WM_DPICHANGED`, `WM_APP_PREVIEW_READY`, `WM_APP_FS_CHANGED` та IPC-команди в цей час губляться. Більше того, при `VK_DELETE` вікно `veil_hwnd` залишається `HWND_TOPMOST` на весь екран і перекриває модальний діалог підтвердження/помилки `SHFileOperationW`.
    2. **`Launcher` (`IFileSaveDialog` / `IFileOpenDialog` та `SW_MINIMIZE`):** Діалоги експорту/імпорту профілю ([launcher/window.rs:1101, 1121](src/modules/launcher/window.rs#L1101-L1121)) відкриваються всередині `with_app` — якщо під час відкритого діалогу приходить `WM_APP_UPDATE_RES`, повідомлення губиться і `update_checking` назавжди зависає у стані «Перевірка...». А `minimize_to_taskbar()` ([рядок 759](src/modules/launcher/window.rs#L759)) викликає синхронний `ShowWindow(self.hwnd, SW_MINIMIZE)` під `with_app`, тому рекурсивний `WM_SIZE(SIZE_MINIMIZED)` ([рядок 1747](src/modules/launcher/window.rs#L1747)) не отримує доступ до `app` і не зупиняє `TIMER_STATUS_POLL` та сесію драгу.
    3. **`Desktop2` та `Widget` (`menu_wnd_proc`):** При кліку по дії меню викликається `DestroyWindow(m.hwnd)` зсередини `WM_LBUTTONDOWN` самого `m.hwnd` під активним `with_app`, через що синхронний `WM_ACTIVATE` головному вікну відкидається.
- **Рішення:**
  - Повертати з `with_app` enum відкладеної системної операції (`DeferredWinOp`: відкрити файловий діалог, показати `IContextMenu`, викликати `SHFileOperationW`, виконати `ShowWindow` / `DestroyWindow`) і виконувати її **після** закриття замикання `with_app`, коли `RefCell` вже вільний. Перед викликом `SHFileOperationW` тимчасово знімати `HWND_TOPMOST` з `veil_hwnd` (або закривати шторку) і виставляти прапорець `modal_dialog_open = true`.

---

### `H-04` `[HIGH]` — Відсутність обробки `WM_CAPTURECHANGED` → перманентний витік `timeBeginPeriod(1)` 24/7, витік ~4.5 МБ буферів і «залипання» вікон на екрані
- **Категорії:** 2 (Витоки буферів), 3 (`timeBeginPeriod(1)` у фоні), 5 (`SetCapture` / `ReleaseCapture` / `Alt+Tab`)
- **Файли та рядки:**
  - `Launcher`: [src/modules/launcher/window.rs:764-794](src/modules/launcher/window.rs#L764-L794), [1067](src/modules/launcher/window.rs#L1067), [1083](src/modules/launcher/window.rs#L1083), [1179](src/modules/launcher/window.rs#L1179), [1239](src/modules/launcher/window.rs#L1239), [1638-1667](src/modules/launcher/window.rs#L1638-L1667)
  - `Dashboard`: [src/modules/dashboard/window.rs:666](src/modules/dashboard/window.rs#L666), [778](src/modules/dashboard/window.rs#L778), [787](src/modules/dashboard/window.rs#L787), [1018-1030](src/modules/dashboard/window.rs#L1018-L1030), [1093-1100](src/modules/dashboard/window.rs#L1093-L1100)
  - `Widget`: [src/modules/widget/window.rs:756](src/modules/widget/window.rs#L756), [1036](src/modules/widget/window.rs#L1036), [1047](src/modules/widget/window.rs#L1047), [1216](src/modules/widget/window.rs#L1216)
  - `Desktop2`: [src/modules/desktop2/window.rs:1507-1514](src/modules/desktop2/window.rs#L1507-L1514), [1731](src/modules/desktop2/window.rs#L1731), [1754](src/modules/desktop2/window.rs#L1754), [2314](src/modules/desktop2/window.rs#L2314)
- **Механізм багу:**
  - Жодна віконна процедура в проєкті не обробляє `WM_CAPTURECHANGED`. Якщо під час перетягування вікна, слайдера, прогрес-бару або ласо користувач натискає `Alt+Tab`, `Win+D`, хоткей модуля (`Alt+A`/`Alt+S`) або з'являється системне вікно UAC, Windows забирає захват миші **без надсилання `WM_LBUTTONUP`**:
    1. **Launcher:** `drag_timer_period_on` залишається `true` — системний таймер ядра Windows **`timeBeginPeriod(1)` залишається увімкненим 24/7**, збільшуючи частоту переривань процесора та витрату батареї. Додатково `hide_to_tray()` та `finish_hide_now()` ([рядки 775-794](src/modules/launcher/window.rs#L775-L794)) не викликають `end_drag_blur_session()`, тому приховування вікна під час драгу (`Alt+A`) залишає `timeBeginPeriod(1)` увімкненим і тримає в RAM `drag_fg_surf` + `drag_card_mask` (~4.5 МБ).
    2. **Dashboard:** `DRAG_SLIDER_ATOMIC` залишається `true` і `vm.state.drag_slider != 0`. Обидва механізми автозакриття (`WM_ACTIVATE(WA_INACTIVE)` на рядку `778` та `WH_MOUSE_LL` на рядках `666, 787`) перевіряють `!DRAG_SLIDER_ATOMIC`, тому панель `HWND_TOPMOST` перестає закриватися кліком повз вікно.
    3. **Widget:** `IS_DRAGGING_ATOMIC` залишається `true`, що назавжди вимикає `win_event_proc` ([рядок 756](src/modules/widget/window.rs#L756)) — віджет перестає автоматично ховатися при розгортанні вікон.
    4. **Desktop2:** `drag_idx` залишається `Some(...)`, що назавжди блокує автооновлення іконок із Провідника в `TIMER_BOOT_CHECK` і `TIMER_FSW_DEBOUNCE` ([рядки 1507, 1513](src/modules/desktop2/window.rs#L1507-L1514)).
- **Рішення:**
  - Обробляти `WM_CAPTURECHANGED` у всіх 6 віконних процедурах, де викликається `SetCapture`, виконуючи повне скидання стану драгу/слайдера/ласо (без виклику `ReleaseCapture()`, оскільки захват уже втрачено) та `end_drag_blur_session()`. Також додати виклик `self.end_drag_blur_session()` у `LauncherApp::hide_to_tray()` та `finish_hide_now()`.

---

### `H-05` `[HIGH]` — Затор черги воркера `Dashboard` на 10–30+ секунд при регулюванні яскравості DDC/CI та зайві перемальовування 500–1000 Гц
- **Категорії:** 3 (Лаги, мікрофризи, зайві `UpdateLayeredWindow`), 4 (Черги повідомлень між потоками)
- **Файли та рядки:**
  - [src/modules/dashboard/window.rs:639-655](src/modules/dashboard/window.rs#L639-L655), [969-973](src/modules/dashboard/window.rs#L969-L973), [1344-1360](src/modules/dashboard/window.rs#L1344-L1360)
  - [src/modules/dashboard/viewmodel.rs:251-276](src/modules/dashboard/viewmodel.rs#L251-L276)
  - [src/sys_controls.rs:305-347](src/sys_controls.rs#L305-L347)
  - [src/modules/desktop2/menu.rs:886-903](src/modules/desktop2/menu.rs#L886-L903)
- **Механізм багу:**
  1. При перетягуванні слайдера гучності чи яскравості в `Dashboard` кожен `WM_MOUSEMOVE` (500–1000 подій/с) диспетчеризує `DashCmd::SetVolume(pct)` / `SetBrightness(pct)`. У `viewmodel.rs` немає перевірки `if pct == self.state.bright_pct`, тому навіть коли відсоток не змінився, щоразу виконується повний Direct2D рендер картки + `UpdateLayeredWindow` і відправляється нова команда в `worker_tx`. (У `Desktop2::update_menu_slider` на кожен піксель миші ще й синхронно записується `veil_config.json` на диск + перемальовується весь екран `1920×1080`!).
  2. Фоновий воркер `Dashboard` ([window.rs:1344-1360](src/modules/dashboard/window.rs#L1344-L1360)) виконує всі `WorkerCmd` строго по черзі FIFO без склеювання (`coalescing`). На стаціонарних ПК запис яскравості зовнішнього монітора через апаратну шину I2C DDC/CI (`SetMonitorBrightness` у `dxva2.dll`) займає **100–300 мс** на один виклик. За 0.5 с руху миші в `worker_rx` накопичується 100+ застарілих команд `SetBright`, через що монітор змінює яскравість ривками ще 15–30 секунд після відпускання миші, а всі інші команди воркера (гучність, перемикання аудіопристрою, Wi-Fi/Bluetooth, телеметрія CPU/RAM) повністю заблоковані.
- **Рішення:**
  - У `DashViewModel::dispatch` повертати порожній список ефектів, якщо новий `pct` дорівнює поточному `vol_pct` / `bright_pct`.
  - У воркері `Dashboard` при отриманні `SetBright` або `SetVol` вичитувати всі наявні повідомлення через `worker_rx.try_recv()`: застарілі `SetBright`/`SetVol` замінювати останнім значенням, а не-слайдерні команди складати в локальний `VecDeque<WorkerCmd>` для збереження порядку.
  - У `Desktop2::update_menu_slider` дедуплікувати `alpha` і зберігати `veil_config.json` лише на `WM_LBUTTONUP` / закритті меню.

---

### `H-06` `[HIGH]` — Блокуючі файлові, мережеві, процесні та міжпроцесні COM-операції безпосередньо в головному UI-потоці (`WndProc`)
- **Категорії:** 3 (Мікрофризи та зависання UI)
- **Файли та рядки:**
  - `Spotlight`: [src/modules/spotlight.rs:173-178](src/modules/spotlight.rs#L173-L178), [193](src/modules/spotlight.rs#L193), [619](src/modules/spotlight.rs#L619), [633](src/modules/spotlight.rs#L633) та [src/services/spotlight_search.rs:58-115](src/services/spotlight_search.rs#L58-L115), [215-261](src/services/spotlight_search.rs#L215-L261)
  - `Desktop2`: [src/modules/desktop2/window.rs:568-613](src/modules/desktop2/window.rs#L568-L613), [708-714](src/modules/desktop2/window.rs#L708-L714), [1231-1234](src/modules/desktop2/window.rs#L1231-L1234), [2026-2048](src/modules/desktop2/window.rs#L2026-L2048)
  - `Pocket`: [src/modules/pocket.rs:410-494](src/modules/pocket.rs#L410-L494), [1052-1054](src/modules/pocket.rs#L1052-L1054) та [src/services/share_prep.rs:107-170](src/services/share_prep.rs#L107-L170)
  - `Launcher` / `Dashboard` / `Widget`: [src/modules/launcher/window.rs:926](src/modules/launcher/window.rs#L926), [954](src/modules/launcher/window.rs#L954), [1325](src/modules/launcher/window.rs#L1325); [src/modules/dashboard/window.rs:438](src/modules/dashboard/window.rs#L438), [916](src/modules/dashboard/window.rs#L916), [941-942](src/modules/dashboard/window.rs#L941-L942); [src/modules/widget/window.rs:735-736](src/modules/widget/window.rs#L735-L736)
- **Механізм багу:**
  1. **Spotlight (`Alt+Space`):** У `prepare_open()` ([рядок 193](src/modules/spotlight.rs#L193)) перед показом вікна UI-потік синхронно обходить 7 дерев каталогів користувача (до `6 500` елементів, `fs::read_dir` + `file_type()`), що на холодному кеші диска або папках OneDrive дає затримку **200 мс – 2+ с** між натисканням `Alt+Space` і появою вікна. Далі на кожну введeну літеру `try_query_everything_sdk` робить до 4 викликів `LoadLibraryW` і синхронний блокуючий IPC `Everything_QueryW(1)` до процесу `Everything.exe`.
  2. **Desktop2 (`WM_DROPFILES` та `explorer_sync`):** На [рядку 2040](src/modules/desktop2/window.rs#L2040) скидання файлу на шторку виконує `std::fs::copy(&src_path, &dest)` прямо в `WndProc` — скидання великого архіву чи відео заморожує повноекранне `HWND_TOPMOST`-вікно на десятки секунд. Синхронізація іконок із `explorer.exe` (`IShellWindows` → `IFolderView2` + декодування 256×256 іконок) та `load_zip_image_bitmap` у `quick_look_toggle_doc_mode` ([рядок 1233](src/modules/desktop2/window.rs#L1233)) також блокують UI-потік.
  3. **Pocket (`ZIP` / `→ JPG` / `NoEXIF`):** Клік по кнопках підготовки файлів ([рядки 1052-1054](src/modules/pocket.rs#L1052-L1054)) синхронно пакує ZIP та перекодовує зображення в UI-потоці. При цьому `pack_files_to_zip` ([share_prep.rs:124](src/services/share_prep.rs#L124)) читає кожен файл цілком через `std::fs::read(p)` в `out: Vec<u8>` без ліміту розміру: якщо у Pocket лежить файл на 1–2 ГБ, клік `ZIP` спричинить стрибок пам'яті на 2–4 ГБ або миттєвий OOM `abort`.
  4. **Автозапуск і перемикання режимів:** `set_suite_autostart_enabled` синхронно запускає процес `schtasks.exe` і чекає `.output()` в UI-потоці; `ToggleSingleProcess` блокує `WndProc` Лаунчера на `wait_all_modules_stopped(900)` (до 900 мс сну); `Dashboard::slide_open()` синхронно звертається до COM WASAPI `get_master_volume()` перед першим кадром анімації відкриття.
- **Рішення:**
  - У `Spotlight` показувати вікно миттєво з поточним кешованим індексом, а перебудову `LocalSearchIndex::build()` виконувати у фоновому потоці (при старті модуля і не частіше ніж раз на 60 с у фоні з публікацією через `WM_APP_INDEX_READY`).
  - У `Desktop2` винести копіювання `WM_DROPFILES` і COM-синхронізацію `explorer_sync` в окремий фоновий потік, а перемикання режиму DOCX у Quick Look відправляти через існуючий `self.ql_worker`.
  - У `Pocket` виконувати `ZIP`/`JPG`/`NoEXIF` у фоновому потоці зі станом «Обробка...», а в `pack_files_to_zip` обмежити максимальний сумарний розмір або писати потоково через `BufWriter<File>` чанками по 64 КБ.
  - Винести `set_suite_autostart_enabled` та `ToggleSingleProcess` у фонові потоки, а в `Dashboard::slide_open()` використовувати кешований `vol_pct` і надсилати `WorkerCmd::RefreshAudio`.

---

### `H-07` `[HIGH]` — Неатомарне збереження JSON-конфігів (`std::fs::write`), що веде до пошкодження файлів і тихого скидання налаштувань до `Default`
- **Категорії:** 6 (Надійність конфігів та одночасний доступ із кількох процесів)
- **Файли та рядки:**
  - [src/core/config_store.rs:40-55](src/core/config_store.rs#L40-L55) (`JsonFileStore::load` / `save`)
  - [src/suite_ipc.rs:189-193](src/suite_ipc.rs#L189-L193), [238-242](src/suite_ipc.rs#L238-L242), [286-290](src/suite_ipc.rs#L286-L290), [378-382](src/suite_ipc.rs#L378-L382)
  - [src/theme.rs:507-509](src/theme.rs#L507-L509) (`save_adaptive_palette`)
  - [src/modules/desktop2/window.rs:564](src/modules/desktop2/window.rs#L564), [635](src/modules/desktop2/window.rs#L635), [662](src/modules/desktop2/window.rs#L662) (`layout_cache.json`, `baseline_positions.json`)
- **Механізм багу:**
  - Усі конфіги записуються викликом `std::fs::write(&path, json)`, який відкриває файл із `CREATE_ALWAYS` (миттєво усікаючи його до 0 байтів) і лише потім пише байти.
  - Коли `Launcher` або `Dashboard` оновлює `suite_config.json` чи `adaptive_theme.json` і одразу розсилає `broadcast_suite_reload_all()` / `MSG_THEME_SYNC` шістьом іншим процесам (або під час вимкнення ПК / збою живлення), сусідній процес встигає прочитати порожній чи недописаний файл.
  - `serde_json::from_str` повертає `Err`, `load()` мовчки підставляє `unwrap_or_default()`, і при наступному збереженні всі кастомні хоткеї, розкладка іконок `baseline_positions.json` або налаштування модулів користувача безслідно перезаписуються дефолтами.
- **Рішення:**
  - Впровадити в `src/win_utils.rs` функцію `atomic_write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()>`: запис у `<file>.<pid>.<counter>.tmp` в тій самій директорії → `file.sync_all()` → заміна через `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` із 3 короткими повторами при `ERROR_ACCESS_DENIED` / `ERROR_SHARING_VIOLATION`.
  - У `JsonFileStore::load()` якщо файл існує і не порожній, але JSON пошкоджений (і при повторному читанні через 15 мс все ще не парситься) — зберігати копію `<file>.corrupt.bak`, щоб дані користувача не втрачались.

---

### `H-08` `[HIGH]` — Щокадрові алокації `Vec<u32>` у купі та перестворення COM-текстур `ID2D1Bitmap` у `Direct2DCanvas::draw_bitmap`
- **Категорії:** 2 (Навантаження на пам'ять та Direct2D COM-об'єкти), 3 (Продуктивність рендерингу 60–120 FPS)
- **Файли та рядки:**
  - [src/render/d2d.rs:392-416](src/render/d2d.rs#L392-L416), [701-720](src/render/d2d.rs#L701-L720)
  - [src/gdip.rs:878-918](src/gdip.rs#L878-L918) (`copy_pargb_pixels`)
- **Механізм багу:**
  - Кожен виклик `Canvas::draw_bitmap` виконує `bmp.copy_pargb_pixels()` → `GdipBitmapLockBits` → алокацію нового `Vec<u32>` (`w * h * 4` байт) → копіювання пікселів по рядках → `rt.CreateBitmap(...)` → `rt.DrawBitmap(...)` → негайне звільнення `ID2D1Bitmap` та `Vec<u32>`.
  - У `Desktop2` під час перетягування іконки чи рамки ласо (до ~83 FPS) на кожному кадрі викликається `c.draw_bitmap(tile, ...)` для кожної іконки на столі (30–100 разів за кадр!); у `Widget` при кросфейді обкладинки або біжучому рядку (16–65 мс) щокадру перестворюються текстури обкладинок; у `Quick Look` при скролі або ховері кнопки перестворюється текстура прев'ю `960×960` (~3.7 МБ за один кадр).
- **Рішення:**
  - Додати кожному `gdip::Bitmap` унікальний `id: u64` (через `AtomicU64::fetch_add`, з інкрементом при мутації через `Graphics::from_bitmap`) та зберігати в `D2dThreadCtx` обмежений кеш `HashMap<u64, ID2D1Bitmap>` (наприклад, до 192 текстур, який автоматично очищується при `invalidate_rt()`).
  - При промаху кешу створювати `ID2D1Bitmap` напряму з заблокованого буфера `BitmapData.scan0` та `BitmapData.stride` (`GdipBitmapLockBits` з `PIXEL_FORMAT_32BPP_PARGB`), повністю усунувши проміжну алокацію `Vec<u32>`.

---

## `[MEDIUM]` — Проблеми середньої критичності (24/7 стабільність COM/WinRT, мультимоніторність, DPI, очищення кешів)

### `M-01` `[MEDIUM]` — Дисбаланс `CoInitializeEx` без `CoUninitialize` та повторні `LoadLibraryW` без кешування за роботи 24/7
- **Категорії:** 2 (Життєвий цикл COM та системних модулів за аптайму 24/7)
- **Файли та рядки:**
  - Незбалансовані `CoInitializeEx`: [src/sys_controls.rs:53](src/sys_controls.rs#L53), [164](src/sys_controls.rs#L164), [180](src/sys_controls.rs#L180), [351](src/sys_controls.rs#L351); [src/win_utils.rs:1379](src/win_utils.rs#L1379), [1450](src/win_utils.rs#L1450), [1487](src/win_utils.rs#L1487); [src/suite_ipc.rs:861](src/suite_ipc.rs#L861); [src/services/preview/mod.rs:405](src/services/preview/mod.rs#L405); точки входу `run()` у всіх 6 STA-модулях (`launcher`, `dashboard`, `widget`, `island`, `spotlight`, `desktop2`).
  - Повторні `LoadLibraryW` без `FreeLibrary`: [src/ecosystem.rs:131](src/ecosystem.rs#L131), [231](src/ecosystem.rs#L231), [281](src/ecosystem.rs#L281), [400](src/ecosystem.rs#L400), [519](src/ecosystem.rs#L519), [615](src/ecosystem.rs#L615) (`wlanapi.dll`, `setupapi.dll`, `BluetoothAPIs.dll`); [src/services/spotlight_search.rs:64](src/services/spotlight_search.rs#L64) (`Everything64.dll`).
- **Механізм багу:**
  - За документацією Win32 кожен виклик `CoInitializeEx`, який повернув `S_OK` або `S_FALSE`, зобов'язаний мати парний `CoUninitialize()`. У `sys_controls.rs` функції `get_master_volume`, `set_master_volume`, `list_audio_output_devices` та `wmi_set_brightness` викликають `CoInitializeEx` при кожному зверненні (сотні тисяч разів за тиждень), без кінця нарощуючи внутрішній per-thread COM refcount, а в `SingleProcessMode` STA-потоки модулів не звільняють COM apartment при зупинці.
  - Аналогічно `list_bluetooth_devices` (кожні 8 с в `Island` і при опитуванні в `Dashboard`) та Wi-Fi функції щоразу викликають `LoadLibraryW`, нарощуючи лічильник завантажень DLL без `FreeLibrary`.
- **Рішення:**
  - Додати RAII-структуру `ComInitGuard` у `src/win_utils.rs`, яка перевіряє `hr == S_OK || hr == S_FALSE` і викликає `CoUninitialize()` у `Drop`.
  - Кешувати завантажені системні DLL та їхні `GetProcAddress` вказівники один раз у `OnceLock<Option<WlanApi>>` / `OnceLock<Option<BtApi>>` / `OnceLock<Option<EverythingApi>>`.

---

### `M-02` `[MEDIUM]` — Незакриті WinRT-потоки (`IRandomAccessStream` / `DataReader`), токени подій `SmtcBridge`, `HGLOBAL` та очікування помилкових `IAsyncOperation`
- **Категорії:** 2 (Витоки WinRT/COM/GDI на шляхах помилок), 4 (Очікування `Condvar` на WinRT async)
- **Файли та рядки:**
  - [src/smtc.rs:105-131](src/smtc.rs#L105-L131), [237-245](src/smtc.rs#L237-L245), [562-581](src/smtc.rs#L562-L581)
  - [src/services/preview/pdf.rs:19-41](src/services/preview/pdf.rs#L19-L41), [71-90](src/services/preview/pdf.rs#L71-L90)
  - [src/services/wallpaper_sync.rs:347-368](src/services/wallpaper_sync.rs#L347-L368)
  - [src/services/ole_drop.rs:172-176](src/services/ole_drop.rs#L172-L176)
  - [src/d2d_emoji.rs:89-92](src/d2d_emoji.rs#L89-L92), [src/gdip.rs:1818-1821](src/gdip.rs#L1818-L1821), [src/win_utils.rs:438](src/win_utils.rs#L438)
- **Механізм багу:**
  1. У `fetch_thumbnail_bytes` (`smtc.rs:562-581`) та `render_pdf_page_bytes` (`pdf.rs:71-90`) ранній вихід через `?` пропускає `reader.Close()` та `stream.Close()`, залишаючи нативні буфери WinRT відкритими.
  2. У `SmtcBridge::attach_session_events` (`smtc.rs:237-245`) використовується кортеж `(s.MediaPropertiesChanged(...), s.PlaybackInfoChanged(...), s.TimelinePropertiesChanged(...))`: якщо 1-ша підписка успішна, а 2-га чи 3-тя повертає `Err`, зареєстрований токен 1-ї підписки губиться і ніколи не відписується; також `SmtcBridge` не має `impl Drop`.
  3. У `ole_drop.rs:172-176` при `GlobalLock(hglob).is_null()` повертається `E_OUTOFMEMORY` без звільнення алокованого `GlobalFree(hglob)`. У `d2d_emoji.rs:89`, `gdip.rs:1818` та `win_utils.rs:438` у захисній умові `!hbm.is_invalid() && bits.is_null()` пропущено `DeleteObject(hbm)`.
  4. У `wait_winrt_op` та `wait_winrt_action` перед очікуванням перевіряється лише `Status() == Some(AsyncStatus::Completed)`. Якщо операція миттєво завершилась зі статусом `AsyncStatus::Error` або `Canceled` і `SetCompleted` не викликав колбек, потік марно чекає повний таймаут (2.5–5 с); а у разі реального таймауту не викликається `op.Cancel()`.
- **Рішення:**
  - Додати RAII-гард `ClosableGuard` для `IRandomAccessStream` / `DataReader`, зберігати кожен токен WinRT-події окремо в `Option<EventRegistrationToken>` з реалізацією `Drop` для `SmtcBridge`, викликати `GlobalFree(hglob)` і `DeleteObject(hbm)` на гілках помилок, а в `wait_winrt_*` перевіряти `Status().ok() != Some(AsyncStatus::Started)` і викликати `let _ = op.Cancel();` при виході за таймаутом.

---

### `M-03` `[MEDIUM]` — Колізії мультимоніторних координат іконок у `Desktop2`, ігнорування рекомендованого `RECT` у `Launcher` `WM_DPICHANGED` та фіксований основний монітор при старті
- **Категорії:** 5 (Мультимоніторність, від'ємні координати, Per-Monitor DPI v2)
- **Файли та рядки:**
  - `Desktop2`: [src/modules/desktop2/window.rs:259-271](src/modules/desktop2/window.rs#L259-L271), [475-481](src/modules/desktop2/window.rs#L475-L481), [604-609](src/modules/desktop2/window.rs#L604-L609), [2513-2530](src/modules/desktop2/window.rs#L2513-L2530) та [src/modules/desktop2/grid.rs:60-66](src/modules/desktop2/grid.rs#L60-L66)
  - `Launcher`: [src/modules/launcher/window.rs:1722-1739](src/modules/launcher/window.rs#L1722-L1739), [1848-1857](src/modules/launcher/window.rs#L1848-L1857)
  - `WallpaperSync`: [src/services/wallpaper_sync.rs:378](src/services/wallpaper_sync.rs#L378)
- **Механізм багу:**
  1. **Desktop2 на кількох моніторах:** `IFolderView2::GetItemPosition` повертає координати іконок у віртуальному просторі Робочого столу Windows (де іконки на лівому/верхньому моніторі мають від'ємні `phys_x < 0` / `phys_y < 0`, а на правому — `phys_x >= 1920`). Але `compute_hit_rect` затискає всі координати у `0..screen_w` без віднімання зміщення цільового монітора і без фільтрації іконок чужих моніторів. Через це всі іконки з інших моніторів злипаються у вертикальну смугу вздовж краю шторки, а при `align_all_to_grid_now` їхні реальні позиції в Windows Explorer перезаписуються на один монітор. Крім того, верхня сенсорна плашка має незмінний розмір `560×10 px` без `scale(..., dpi)`.
  2. **Launcher `WM_DPICHANGED` та початковий монітор:** Обробник `WM_DPICHANGED` ([launcher/window.rs:1722-1739](src/modules/launcher/window.rs#L1722-L1739)) ігнорує вказівник `lparam` на рекомендований ОС прямокутник `RECT` і не викликає `SetWindowPos`, перемальовуючи вікно зі старих координат `(win_x, win_y)`. При перетягуванні вікна через межу моніторів з різним DPI (наприклад, 100% ↔ 150%) це викликає стрибки розміру й ризик циклічного перемикання DPI. Також при запуску Лаунчер завжди центрується на `primary_working_area()` замість `suite_cfg.target_monitor`.
  3. **Lock Screen Sync:** `save_and_apply_lock_screen_bitmap` завжди використовує `primary_screen_bounds()` замість роздільної здатності цільового монітора.
- **Рішення:**
  - У `Desktop2` переводити координати `IFolderView2` відносно цільового монітора (і зберігати іконки інших моніторів недоторканими поза видимою сіткою шторки), а сенсор масштабувати через `scale(560.0, self.dpi).min(mon.bounds.width - 32)` та `scale(10.0, self.dpi).max(8)`.
  - У `Launcher` при `WM_DPICHANGED` читати `let suggested = unsafe { &*(lparam.0 as *const RECT) };`, оновлювати `win_x = suggested.left`, `win_y = suggested.top` і застосовувати `SetWindowPos`, а при старті використовувати `resolve_target_monitor(suite_cfg.target_monitor)`.

---

### `M-04` `[MEDIUM]` — Стан гонитви в `drain_pocket_inbox`, недоступність елементів `7..24` в UI `Pocket`, читання буфера обміну без `GlobalSize` та необмежене накопичення файлів у `%TEMP%\AetherPocket` і `icon_cache/`
- **Категорії:** 2 (Накопичення кешів за 24/7), 5 (Логіка UI `Pocket`), 6 (`share_prep` / IPC `inbox.txt`)
- **Файли та рядки:**
  - [src/services/share_prep.rs:21-43](src/services/share_prep.rs#L21-L43), [232-272](src/services/share_prep.rs#L232-L272)
  - [src/modules/pocket.rs:288-290](src/modules/pocket.rs#L288-L290), [323-327](src/modules/pocket.rs#L323-L327), [355-368](src/modules/pocket.rs#L355-L368), [691](src/modules/pocket.rs#L691)
  - [src/services/explorer_sync.rs:146-187](src/services/explorer_sync.rs#L146-L187)
- **Механізм багу:**
  1. `drain_pocket_inbox` виконує `read_to_string(&p)` і слідом `remove_file(&p)`. Якщо користувач у `Spotlight` швидко додає два файли поспіль (`Tab`), запис другого файлу між `read_to_string` і `remove_file` знищується.
  2. `Pocket` дозволяє додати до `24` елементів (`self.items.len() > 24`), показує лічильник `Pocket (24)`, але `render()` малює лише `self.items.iter().take(6)` без прокрутки коліщатком — елементи з 7-го по 24-й неможливо побачити, перетягнути окремо чи видалити кнопкою `✕`.
  3. У `Pocket::paste_from_clipboard` для `CF_UNICODETEXT` ([рядки 355-362](src/modules/pocket.rs#L355-L362)) сирий вказівник `GlobalLock` читається циклом `while len < 1024 && *ptr.add(len) != 0` без перевірки реального розміру блоку через `GlobalSize(HGLOBAL(raw))` (ризик виходу за межі виділеної пам'яті на некоректних даних у буфері обміну).
  4. Тимчасові скриншоти, ZIP-архіви, JPEG і очищені від EXIF файли у `%TEMP%\AetherPocket\` та PNG-іконки давно видалених з Робочого столу файлів у `<exe_dir>/icon_cache/` ніколи не видаляються.
- **Рішення:**
  - У `drain_pocket_inbox` атомарно перейменовувати `inbox.txt` → `inbox.<ts>.drain` перед читанням і видаленням.
  - Додати `scroll_offset: usize` та обробку `WM_MOUSEWHEEL` зі скролбаром у `Pocket` (і перевести рендер `Pocket` із застарілого прямого GDI+ на спільний `Canvas` Direct2D), а перед читанням `CF_UNICODETEXT` обмежувати `max_u16 = GlobalSize(HGLOBAL(raw)) / 2`.
  - Додати автоматичне прибирання файлів у `%TEMP%\AetherPocket\` старших за 24 год (які не входять у поточний `PocketApp::items`) та очищення осиротілих PNG з `icon_cache/`.

---

### `M-05` `[MEDIUM]` — Мертве вікно `hot_zone.hwnd` із постійним таймером 85 мс у `Dashboard`, обмеження `connect_wifi_network` першим адаптером та падіння `theme_sync` на JSONC-коментарях
- **Категорії:** 3 (Фонові таймери 24/7), 5 (Гарячі зони кутів), 6 (`ecosystem` та `theme_sync`)
- **Файли та рядки:**
  - [src/modules/dashboard/window.rs:1244-1296](src/modules/dashboard/window.rs#L1244-L1296), [1507](src/modules/dashboard/window.rs#L1507)
  - [src/ecosystem.rs:226-273](src/ecosystem.rs#L226-L273) (`connect_wifi_network`)
  - [src/services/theme_sync.rs:696-795](src/services/theme_sync.rs#L696-L795) (`sync_windows_terminal`, `sync_vscode_accent`)
- **Механізм багу:**
  1. У `Dashboard` створюється вікно `hot_zone.hwnd` з окремим класом і `hotzone_wnd_proc` (`WM_MOUSEMOVE` / `WM_LBUTTONDOWN`), але зі стилем `WS_EX_TRANSPARENT` ([рядок 1285](src/modules/dashboard/window.rs#L1285)), через що всі події миші проходять крізь нього, `hotzone_wnd_proc` ніколи не викликається, а натомість 24/7 кожні 85 мс спрацьовує `TIMER_CORNER_POLL` (~12 пробуджень UI-потоку за секунду навіть у повному простої).
  2. `connect_wifi_network(ssid)` бере лише перший інтерфейс `*list.interface_info.as_ptr()` (ігноруючи системи з кількома WLAN/віртуальними інтерфейсами) і передає `ssid` як ім'я профілю Windows WLAN (`str_profile`), хоча ім'я збереженого профілю може відрізнятися від SSID.
  3. `sync_windows_terminal` і `sync_vscode_accent` використовують `serde_json::from_str::<Value>(&raw)`, який відмовляється парсити стандартні `settings.json` із `//` коментарями або trailing commas (JSONC), а у разі успіху повністю переформатовує файл користувача через `serde_json::to_string_pretty`.
- **Рішення:**
  - Перевести кутовий тригер `Dashboard` на подієву модель без `WS_EX_TRANSPARENT` і без постійного 85 мс `TIMER_CORNER_POLL` (за аналогією з `sensor_wnd_proc` у `Desktop2`: `WM_MOUSEMOVE` → одноразовий dwell-таймер, видимість оновлювати через легкий `WinEventHook`), зменшивши фонове споживання CPU у простої рівно до `0%`.
  - У `connect_wifi_network` перебирати всі `list.dw_number_of_items` інтерфейсів зі станом `wlan_interface_state` і шукати відповідне ім'я профілю через `WlanGetProfileList` (із fallback на `ssid`).
  - Додати чистий Rust JSONC-парсер/стрипер коментарів і висячих ком (поза лапками рядків) перед `serde_json::from_str` та атомарний запис із бекапом.

---

## `[LOW]` — Низькопріоритетні зауваження та чистота коду

### `L-01` `[LOW]` — Підозрілі дубльовані гілки `if / else` (`clippy::if_same_then_else`) та 67 попереджень `cargo clippy`
- **Категорії:** 7 (Статичний аналіз)
- **Файли та рядки:**
  - [src/ecosystem.rs:483-487](src/ecosystem.rs#L483-L487) (`if is_le { parse_bluetooth_battery_for_addr(&addr_hex) } else { parse_bluetooth_battery_for_addr(&addr_hex) }`) та [1367](src/ecosystem.rs#L1367) (`items_after_test_module`)
  - [src/services/share_prep.rs:396-402](src/services/share_prep.rs#L396-L402) (ідентичні гілки перевірки PNG-чанків `if &chunk_type == b"eXIf" ... else if ...`)
  - [src/modules/launcher/window.rs:1863](src/modules/launcher/window.rs#L1863), [1874](src/modules/launcher/window.rs#L1874) (`1 as *mut c_void` — `clippy::manual_dangling_ptr`)
  - [build.rs:94](build.rs#L94) (невикористана константа `BG_BOT`) та решта стилістичних попереджень (`needless_range_loop`, `ptr_arg`, `too_many_arguments`, `type_complexity`, `unnecessary_cast`).
- **Рішення:**
  - Спростити дубльовані розгалуження, перемістити тестовий модуль у кінець `src/ecosystem.rs`, замінити `1 as *mut c_void` на `std::ptr::without_provenance_mut(1)`, прибрати мертву константу в `build.rs` та вичистити всі попередження до чистого проходження `cargo clippy --all-targets --offline -- -D warnings`.

---

### `L-02` `[LOW]` — Ігнорування сурогатних пар UTF-16 у `WM_CHAR` (`Spotlight`, `Desktop2`) та необмежений ріст `marquee_offset: f32` у `Widget`
- **Категорії:** 1 (Арифметична точність за 24/7), 5 (Ввід тексту у вікнах)
- **Файли та рядки:**
  - [src/modules/spotlight.rs:626-639](src/modules/spotlight.rs#L626-L639)
  - [src/modules/desktop2/window.rs:1987-2013](src/modules/desktop2/window.rs#L1987-L2013)
  - [src/modules/widget/viewmodel.rs:161-165](src/modules/widget/viewmodel.rs#L161-L165)
- **Механізм багу:**
  - Символи поза базовою багатомовною площиною Unicode (емодзі, рідкісні символи у назвах папок/файлів) надходять у Win32 Unicode-вікна двома послідовними повідомленнями `WM_CHAR` (high surrogate `0xD800..=0xDBFF` та low surrogate `0xDC00..=0xDFFF`), на яких `char::from_u32(wparam.0 as u32)` повертає `None`, тому їх неможливо ввести в пошук `Spotlight` або при `F2`-перейменуванні у `Desktop2`.
  - У `WidgetViewModel::AnimTick` значення `self.state.marquee_offset += 38.0 * dt` необмежено зростає протягом одного довгого стриму/радіоефіру (наприклад, 24/7 радіостанція з незмінним `track_key`), через що за кілька діб `f32` втрачає дробову точність і рух тексту стає східчастим.
- **Рішення:**
  - Зберігати `pending_surrogate: Option<u16>` у стані вікна і декодувати пару через `char::decode_utf16([hi, lo])`; обмежувати `marquee_offset` розумним періодом (або зберігати у `f64` / скидати за модулем у `draw_marquee_text`).

---

## Підтверджені коректні інваріанти (перевірено — дефектів не виявлено)

1. **Розпакування від'ємних координат миші з `LPARAM` на лівих/верхніх моніторах:** Усі 7 модулів (`launcher/window.rs:1356`, `dashboard/window.rs:693`, `widget/window.rs:771`, `island.rs:118`, `pocket.rs:141`, `spotlight.rs:135`, `desktop2/window.rs:1455`) коректно виконують знакове розширення `(lparam.0 & 0xFFFF) as i16 as i32` та `((lparam.0 >> 16) & 0xFFFF) as i16 as i32`.
2. **Парність GDI / USER / Shell дескрипторів у гарячих шляхах рендерингу:**
   - `LayeredSurface` (`src/gdip.rs:1985-2025`), `set_layered_bitmap_alpha` (`src/gdip.rs:1733-1765`), `FrostedBackdrop::capture_monitor` (`src/win_utils.rs:414-475`) та `d2d_emoji` (`src/d2d_emoji.rs:69-179`) коректно відновлюють `SelectObject(mem_dc, old_bm)` **перед** `DeleteObject(hbm)` та `DeleteDC(mem_dc)`, і завжди викликають `ReleaseDC(HWND::default(), screen_dc)`.
   - `SetWindowRgn(hwnd, HRGN::default(), true)` (`src/win_utils.rs:325`) лише скидає регіон без витоку `HRGN`; `CreatePopupMenu`/`DestroyMenu` (`tray.rs:73-126`, `win_utils.rs:1398-1426`), `SHGetFileInfoW`/`DestroyIcon` (`pocket.rs:148-157`), `GetIconInfo` (`gdip.rs:847-850` звільняє обидва `hbmColor` та `hbmMask`), `OpenClipboard`/`CloseClipboard` (`pocket.rs:300-371`), `DragFinish` (`pocket.rs:963`, `desktop2/window.rs:2046`), `OpenMutexW`/`CreateToolhelp32Snapshot`/`OpenProcess`/`CloseHandle` та `CoTaskMemFree` збалансовані.
3. **Обмеження in-memory кешів при роботі 24/7:**
   - `PixelLayerCache` зберігає рівно 1 поверхню і очищується при приховуванні вікон (`SW_HIDE`); TLS-кеші `FONT_CACHE` (ліміт 128), `SF_CACHE` (ліміт 64), `D2dThreadCtx::text_formats` (ліміт 64), `D2dCache` для емодзі (ліміт 160) та LRU-кеш `QuickLookWorker` мають жорсткі верхні межі й не спричиняють витоку RAM за 24/7.
4. **Швидкодія low-level хуків (`WH_MOUSE_LL`, `WH_KEYBOARD_LL`):**
   - Колбеки `low_level_mouse_proc` (`dashboard/window.rs:660`), `kb_hotkey_fallback_hook` (`widget/window.rs:135`) та `kb_media_hook` (`island.rs:121`) читають лише атомарні змінні й викликають неблокуючий `PostMessageW`, завершуючись за одиниці мікросекунд без ризику зняття хука через `LowLevelHooksTimeout`.

---

## Поетапний план виправлення (5 етапів, без нових крейтів у `Cargo.toml`)

```mermaid
flowchart LR
    S1["Етап 1: Критична безпека\n(C-01..C-05, H-01)"] --> S2["Етап 2: Атомарні конфіги\nта COM/WinRT RAII (H-07, M-01, M-02)"]
    S2 --> S3["Етап 3: SingleProcessMode,\nWndProc & Capture (H-02..H-04)"]
    S3 --> S4["Етап 4: Асинхронність UI,\nDDC/CI & Direct2D (H-05, H-06, H-08)"]
    S4 --> S5["Етап 5: Мультимоніторність,\nDPI, кеші та Clippy 0 (M-03..M-05, L-01, L-02)"]
```

### Етап 1 — Усунення всіх `[CRITICAL]` ризиків та помилки компіляції `clippy` (`C-01`..`C-05`, `H-01`)
1. **Автооновлення та ZIP (`C-01`, `C-02`):** винести `crc32_ieee` у спільний утилітарний модуль; додати `inflate_raw_exact` з підтримкою файлів > 6 МіБ і перевіркою `uncompressed_size` + `CRC-32`; жорстко обробляти помилки читання і `Content-Length` у `https_download_follow_redirects`; усунути self-kill гонитву Лаунчера перед `Command::new(&cur_exe).spawn()` і замінити `process::exit(0)` на чистий вихід із `Drop` трею.
2. **Усунення панік `panic = "abort"` (`C-03`, `C-04`):** перевести `QUEUE` у `theme_sync.rs` на `OnceLock<Arc<EcosystemSyncQueue>>` без `.expect()`; переписати `clean_track_title` на `char_indices()` + `eq_ignore_ascii_case`.
3. **Недеструктивні пресети VS Code (`C-05`):** додати JSONC-парсинг і точкове злиття ключів теми замість `std::fs::copy` поверх `settings.json`.
4. **Виправлення помилки `clippy` (`H-01`):** позначити `sh_get_name` та `extract_icon_bitmap_once` у `explorer_sync.rs` як `pub(crate) unsafe fn`.
5. **Верифікація етапу:** unit-тести на `clean_track_title` з турецькими/німецькими/емодзі символами, розпакування > 6 МіБ буфера з перевіркою CRC-32, мердж JSONC для VS Code.

### Етап 2 — Атомарні конфіги, RAII для COM/WinRT та кешування системних DLL (`H-07`, `M-01`, `M-02`)
1. Реалізувати `atomic_write_file` (`WriteFile` у `.tmp` + `sync_all` + `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`) і перевести на нього `JsonFileStore`, `SuiteConfig`, `DashboardConfig`, `WidgetConfig`, `VeilConfig`, `adaptive_theme.json`, `layout_cache.json`, `baseline_positions.json`.
2. Додати `ComInitGuard` (`CoUninitialize` при `S_OK`/`S_FALSE`), `ClosableGuard` для WinRT потоків, `Drop` для `SmtcBridge`, виправлення `wait_winrt_op`/`wait_winrt_action` (`Status != Started` + `Cancel()` на таймауті), `GlobalFree` у `ole_drop.rs` та `OnceLock`-кешування для `wlanapi.dll`, `setupapi.dll`, `BluetoothAPIs.dll`, `Everything64.dll`.

### Етап 3 — Життєвий цикл `SingleProcessMode`, усунення Re-entrancy та `WM_CAPTURECHANGED` (`H-02`, `H-03`, `H-04`)
1. Уніфікувати завершення всіх 7 модулів: `DestroyWindow` при запиті виходу, гарантований teardown після `GetMessageW` (обнулення `ISLAND_HWND_ATOMIC` та всіх прапорців, `UnhookWindowsHookEx`, `UnhookWinEvent`, `UnregisterHotKey`, `RevokeDragDrop` **до** `OleUninitialize()`, очищення `APP` TLS), переведення `spawn_dir_watcher` на `OVERLAPPED` + `stop_event` (`DirWatcherGuard`).
2. Винести всі модальні виклики (`show_explorer_context_menu`, `send_to_recycle_bin`, `IFileOpenDialog`/`IFileSaveDialog`, `ShowWindow(SW_MINIMIZE)`, `DestroyWindow(menu_hwnd)`) за межі замикання `with_app`.
3. Додати обробку `WM_CAPTURECHANGED` у всі 6 вікон із `SetCapture` і виклик `end_drag_blur_session()` у `hide_to_tray()` / `finish_hide_now()`.

### Етап 4 — Усунення фризів UI, коалесценція DDC/CI та кеш текстур Direct2D (`H-05`, `H-06`, `H-08`)
1. Додати дедуплікацію значень слайдерів у ViewModels і коалесценцію черги `worker_rx` (`SetBright` / `SetVol`) у `Dashboard`; прибрати запис `veil_config.json` на кожен піксель руху миші в меню `Desktop2`.
2. Перевести індексацію `Spotlight`, `WM_DROPFILES` / `explorer_sync` у `Desktop2`, `ZIP`/`JPG`/`NoEXIF` у `Pocket` (із потоковим записом ZIP без завантаження гігабайтних файлів у RAM) та `schtasks.exe` на фонові потоки.
3. Додати zero-copy створення та кешування `ID2D1Bitmap` за `bitmap_id` у `D2dThreadCtx` (`src/render/d2d.rs`).

### Етап 5 — Мультимоніторність, DPI, UX `Pocket`, подієва гаряча зона `Dashboard` та `0` попереджень `clippy` (`M-03`, `M-04`, `M-05`, `L-01`, `L-02`)
1. Виправити `WM_DPICHANGED` (застосування рекомендованого ОС `RECT`) та початковий монітор у `Launcher`; додати DPI-масштабування сенсора і коректну трансляцію мультимоніторних координат іконок у `Desktop2`.
2. Додати атомарний `rename` у `drain_pocket_inbox`, прокрутку для всіх 24 елементів і перевірку `GlobalSize` у `Pocket`, автоочищення старих файлів у `%TEMP%\AetherPocket` та `icon_cache/`.
3. Замінити 85 мс `TIMER_CORNER_POLL` у `Dashboard` на подієвий `hot_zone` без `WS_EX_TRANSPARENT`, покращити `connect_wifi_network` для мультиадаптерних систем, додати підтримку UTF-16 сурогатних пар у `WM_CHAR` і вичистити всі 68 попереджень `cargo clippy --all-targets --offline`.
