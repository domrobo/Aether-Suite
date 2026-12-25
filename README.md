# Aether Suite for Windows 11 (Unified Native Rust Edition)

> Нативний набір віджетів **Liquid Glass / Aether Eclipse** для Windows 11 — **7 модулів** в **одному легкому виконуваному файлі `AetherSuite.exe`** (~2 МБ) на чистому Rust з **Direct2D + DirectWrite GPU-рендерингом**, підтримкою **30 мов** та нулем сторонніх рантаймів (без Electron, WebView2, WPF чи .NET).

---

## Можливості та модулі

### 1. Лаунчер і Центр налаштувань (`Alt + A`)
- Керування всіма 6 фоновими модулями в реальному часі + **Однопроцесний режим (Single-Process Mode)** для мінімального споживання RAM.
- **Синхронізована система тем:** 6 тем (`Авто (шпалери)`, `Liquid Glass`, `Aether Eclipse`, `Misty Forest`, `Catppuccin Mocha`, `Tokyo Night`) миттєво оновлюють палітру на всіх вікнах Suite, а також (опційно) недеструктивно синхронізують акцент **Windows 11 DWM**, **Windows Terminal** і **VS Code** (із підтримкою JSONC, бекапами та збереженням усіх користувацьких налаштувань IDE).
- **30 мов інтерфейсу** з локалізованими календарями, прогнозом погоди та перемиканням на льоту.
- **Гнучке оформлення скла:** режими `Непрозоре / Напівпрозоре / Розмиття` (Frosted Glass Blur із плавним перетягуванням навіть в Energy Saver) та коректна підтримка Per-Monitor DPI v2.
- **Кастомізація гарячих клавіш** для всіх 7 комбінацій із перевіркою конфліктів у системі, **конструктор блоків Control Center** (`↑`/`↓`), **експорт/імпорт `.json`-профілів** та **автооновлення з GitHub Releases** в 1 клік (підтримує прямі `.exe` і портативні `.zip`-релізи з перевіркою `Content-Length`, IEEE CRC-32, валідацією PE-секцій і автоматичним відкатом `.exe.old`).

### 2. Aether Spotlight (`Alt + Space`)
- Швидка скляна командна палітра в стилі **Raycast / macOS Spotlight** на **Direct2D + DirectWrite**.
- Миттєвий нечіткий (fuzzy) пошук програм (Start Menu) і файлів (Робочий стіл, Завантаження, Документи, Зображення, Відео) з фоновим оновленням індексу та **асинхронною інтеграцією Voidtools Everything SDK** (`Everything64.dll`) для пошуку по всьому диску без затримок UI.
- **Fast Preview (швидкий перегляд у Split-Pane):** відкривається кнопкою **`◉ Швидкий огляд`** у рядку пошуку, іконкою **`◉`** на будь-якому результаті або клавішами **`Space`** (на порожньому рядку), **`Ctrl + Space`**, **`F3`** чи **`→`**:
  - Асинхронне прев'ю зображень (`PNG`/`JPG`/`WEBP`/`SVG`/`ICO`), **PDF** (з гортанням сторінок і LRU-префетчем), **Office / RTF** (`DOCX`/`XLSX`/`PPTX`/`ODT` + перемикач тексту та галереї зображень), **ZIP**-архівів, коду/тексту з нумерацією рядків (`Cascadia Code`), інтерактивних **папок** (перехід всередину кліком і повернення `←` / `Backspace`) та карток програм (іконка, шлях до `.exe`, розмір).
  - Прокрутка вмісту коліщатком миші або `PgUp`/`PgDn`, швидкі кнопки **`+ Pocket`** та **`↗` (Відкрити)** прямо з панелі прев'ю.
- Клавіатурна навігація: `↑`/`↓` вибір із живим оновленням прев'ю, `Enter` — запуск/відкриття, **`Tab` / `Ctrl + P` або кнопка `+ Pocket`** — миттєве додавання знайденого або переглядуваного файлу в **Aether Pocket**.

### 3. Desktop 2.0 (`Alt + ~` або верхній край чистого столу)
- Висувна напівпрозора шторка з асинхронною 1:1 синхронізацією іконок Windows, кешуванням плиток та автоочищенням застарілого `icon_cache/`, коректною роботою на кількох моніторах і DPI-масштабуванням сенсора.
- Режими **Сітка** / **Вільно**, **виділення рамкою (Lasso)**, `Ctrl + Клік`, групове перетягування, асинхронне перетягування зовнішніх файлів (`WM_DROPFILES`) та док закріплених **«Обраних»**.
- **Quick Look (`Space`):** скляне прев'ю файлів і папок прямо у шторці — навігація по папках (`Backspace`), рендер **PDF** (`Windows.Data.Pdf`), **DOCX / XLSX / PPTX / ODT / RTF** (включно з галереєю вбудованих зображень), вміст **ZIP**-архівів, код/текст із прокруткою та зображення.
- Пошук із клавіатури, навігація стрілками, перейменування (`F2`, із підтримкою емодзі / UTF-16 сурогатних пар), видалення в Кошик (`Delete`), системне меню Провідника (`Shift + ПКМ`).

### 4. Aether Control Center (`Alt + S` або правий верхній кут)
- Подієвий тригер правого верхнього кута (`0%` CPU у простої) із захистом від повноекранних ігор/відео, годинником, погодою **Open-Meteo** (з 3-денним прогнозом), інтерактивним місячним календарем, плеєром, кільцями **CPU / RAM / Батарея** та плавними повзунками гучності (`CoreAudio`) і яскравості (`WMI` + коалесценція `DDC/CI`).
- **Dev Quick Bar (секція `devbar`):** індикатори стану **Docker / WSL / VPN** та розгортуваний список активних локальних портів (`:3000`, `:5173`, `:8000` тощо) з кнопками **відкрити `localhost` у браузері (`↗`)** та **завершити процес (`✕`)**.
- **Розгортувані шухляди Wi-Fi та Bluetooth:** сканування й підключення мереж на всіх WLAN-адаптерах (`wlanapi.dll`), керування Bluetooth-пристроями та **реальний заряд BT-девайсів у %**.
- Автосинхронізація шпалер і екрана блокування з **Wallpaper Engine** (`scene.pkg`).

### 5. Aether Media Widget (`Alt + M`)
- Плеєр **Liquid Glass** через WinRT SMTC (Spotify, YouTube Music, Chrome, Edge, Firefox, Telegram, VLC) із кросфейдом обкладинок, інтерактивною перемоткою (Seek), регулюванням гучності коліщатком (OSD) та перемикачем джерел (`⇄`).
- **Живі синхронізовані тексти пісень (`♪`)** через `lrclib.net` у повному та компактному режимах.

### 6. Aether Island (`Alt + I`)
- Мінімалістична динамічна капсула у верхньому центрі екрана: з'являється при перемиканні треку (з обкладинкою) або Bluetooth-події (із зарядом %), розгортається при наведенні з кнопками керування медіа й ховається у повноекранних іграх/відео.

### 7. Aether Pocket (`Alt + P` або лівий край екрана)
- Скляна «кишенька» (Drop Shelf) на до **24 елементів** із прокруткою коліщатком та автоочищенням старих тимчасових файлів у `%TEMP%\AetherPocket`: перетягування файлів, вставка з буфера обміну (`+ Вставити` / `Ctrl + V`), прийом файлів напряму зі **Spotlight**, а також нативний OLE `DoDragDrop` для витягування в Telegram, Discord, Chrome чи Провідник.
- **Фонова підготовка до шерингу в 1 клік (без фризів UI):**
  - **`ZIP`** — потокове (64 КБ чанки) пакування файлів і папок кишені в один UTF-8 `.zip`-архів;
  - **`→ JPG`** — конвертація зображень (`PNG`/`WebP`/`BMP`) у стиснутий JPEG (82%);
  - **`NoEXIF`** — lossless-очищення EXIF/GPS/XMP/IPTC та PNG-метаданих перед надсиланням.

---

## Гарячі клавіші (за замовчуванням — перепризначаються в Лаунчері)

| Модуль | Комбінація | Додатковий тригер |
| --- | --- | --- |
| **Лаунчер і Налаштування** | `Alt + A` | Подвійний клік `AetherSuite.exe` / іконка в треї |
| **Aether Spotlight** | `Alt + Space` | `Space` / `Ctrl+Space` / `F3` — Fast Preview • `Tab` — у Pocket |
| **Desktop 2.0** | `Alt + ~` | Наведення на верхній центр на чистому столі |
| **Aether Media Widget** | `Alt + M` | Перемикач у Лаунчері / меню трею |
| **Aether Control Center** | `Alt + S` | Наведення курсора в правий верхній кут (`0.18 с`) |
| **Aether Pocket** | `Alt + P` | Піднесення перетягуваного файлу до лівого краю екрана |
| **Aether Island** | `Alt + I` | Автопоказ при ручній зміні треку або Bluetooth-події |

---

## Покрокове встановлення

### Варіант 1: Готовий реліз (найшвидший — без компіляції)
1. Завантаж **`AetherSuite-win64-portable.zip`** (або окремий `AetherSuite.exe`) зі сторінки [GitHub Releases](https://github.com/domrobo/Widgets/releases/latest).
2. Розпакуй архів у зручну папку.
3. Вибери режим запуску:
   - **Встановлення в 1 клік:** запусти подвійним кліком **`Install-AetherSuite.cmd`** — скрипт скопіює програму в `%LOCALAPPDATA%\AetherSuite`, створить ярлики в Пуск і на Робочому столі, налаштує автозапуск і одразу запустить Aether Suite.
   - **Портативний запуск:** просто відкрий **`AetherSuite.exe`** подвійним кліком (конфіги зберігаються поруч із `.exe`).
4. Надалі оновлення доступне прямо з Лаунчера: **Вкладка «Модулі» → «Перевірити оновлення» → «Оновити зараз»**.

### Варіант 2: Встановлення через WinGet
```powershell
winget install domrobo.AetherSuite
```

### Варіант 3: Збірка з вихідного коду (Windows 11 + Rust MSVC)
**Вимоги:** [Rust (`x86_64-pc-windows-msvc`)](https://rustup.rs/) та Visual Studio Build Tools (C++ workload + Windows 11 SDK).

```powershell
git clone https://github.com/domrobo/Widgets.git
cd Widgets

# 1. Швидка релізна збірка AetherSuite.exe
powershell -ExecutionPolicy Bypass -File .\scripts\build.ps1

# 2. Або повна збірка + встановлення + автозапуск
powershell -ExecutionPolicy Bypass -File .\scripts\install.ps1

# 3. Пакування портативного ZIP + 1-клік інсталятора + SHA256SUMS.txt у dist/
powershell -ExecutionPolicy Bypass -File .\scripts\package_release.ps1
```

### Автоматизовані тести (працюють повністю `--offline`)
```powershell
cargo test --lib --offline
cargo build --release --offline
```

---

## Архітектура

```mermaid
flowchart LR
    Win["Win32 Window Host<br/>(wnd_proc, timers, tray)"] -->|Cmd / Events| VM["Pure-Rust ViewModel<br/>(0 Win32/GDI+, unit-tested)"]
    VM -->|RenderState| Canvas["Canvas API<br/>(Direct2D + DirectWrite / GDI+ fallback)"]
    Canvas --> Surface["32bpp PARGB LayeredSurface<br/>(UpdateLayeredWindow)"]
    VM -->|Vec&lt;Effect&gt;| Services["Domain Services<br/>(PreviewRegistry, DevEnv, SharePrep, Spotlight, WallpaperSync)"]
```

- **SOLID + Unidirectional Rust-MVVM** для `widget`, `dashboard` (OCP `DashboardSection`), `desktop2` (`grid.rs` + `PreviewProvider` registry) та `launcher`.
- **Direct2D + DirectWrite `Canvas`** (`src/render/`) із zero-copy кешуванням текстур `ID2D1Bitmap`, кешем статичних шарів (`PixelLayerCache`) та автоматичним fallback на `GdiPlusCanvas`.
- **Надійність 24/7:** атомарне збереження конфігів (`MoveFileExW` + `.corrupt.bak`), RAII-управління COM/WinRT/OLE та `OVERLAPPED` watcher-потоками для чистого `SingleProcessMode`, `72` офлайн unit-тести (`0` попереджень компілятора; усі 20 пунктів [AUDIT_REPORT.md](./AUDIT_REPORT.md) закрито).

---

## Ліцензія та дорожня карта

- Поширюється за ліцензією **PolyForm Noncommercial 1.0.0** — див. [LICENSE](./LICENSE) та [NOTICE](./NOTICE).
- Дорожня карта та виконані етапи — у [TODO.md](./TODO.md) і [PLAN.md](./PLAN.md).
- Автоматичні релізи налаштовано у [.github/workflows/release.yml](./.github/workflows/release.yml), маніфест WinGet — у [installer/winget/domrobo.AetherSuite.yaml](./installer/winget/domrobo.AetherSuite.yaml).
