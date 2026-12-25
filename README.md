# Aether Suite

<p align="center">
  <img src="./docs/images/aether-banner.svg" alt="Aether Suite — Native Rust Windows 11 Liquid Glass Widget Suite" width="100%"/>
</p>

<h3 align="center">

[![CI](https://github.com/domrobo/Widgets/actions/workflows/ci.yml/badge.svg)](https://github.com/domrobo/Widgets/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/domrobo/Widgets?color=f5a942&label=Release)](https://github.com/domrobo/Widgets/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/domrobo/Widgets/total?color=4cc38a&label=Downloads)](https://github.com/domrobo/Widgets/releases)
[![Stars](https://img.shields.io/github/stars/domrobo/Widgets?color=brightgreen)](https://github.com/domrobo/Widgets/stargazers)
[![Platform](https://img.shields.io/badge/Windows-11%20x64-0078d4?logo=windows11&logoColor=white)](https://github.com/domrobo/Widgets)
[![Rust](https://img.shields.io/badge/Rust-Direct2D%20%2B%20Win32-dea584?logo=rust&logoColor=white)](./Cargo.toml)
[![License](https://img.shields.io/badge/License-PolyForm%20Noncommercial%201.0-blue)](./LICENSE)

</h3>

<h3 align="center">
  <a href="#-можливості">Features</a>
  <span> · </span>
  <a href="#-встановлення">Getting Started</a>
  <span> · </span>
  <a href="#-гарячі-клавіші">Shortcuts</a>
  <span> · </span>
  <a href="#-aether-sync-20">Aether Sync 2.0</a>
  <span> · </span>
  <a href="./docs/ARCHITECTURE.md">Architecture</a>
  <span> · </span>
  <a href="./CHANGELOG.md">Changelog</a>
  <span> · </span>
  <a href="./CONTRIBUTING.md">Contributing</a>
</h3>

**Aether Suite** — це нативний набір віджетів та елементів оболонки **Liquid Glass / Aether Eclipse** для Windows 11. Усі **7 модулів** зібрані в **одному легкому виконуваному файлі `AetherSuite.exe` (~2 МБ)** на чистому Rust із GPU-рендерингом **Direct2D + DirectWrite**, підтримкою **30 мов** та нулем сторонніх рантаймів (без Electron, WebView2, WPF чи .NET).

---

## ✨ Можливості

* **7 автономних модулів** в одному `.exe`: Лаунчер, Spotlight, Desktop 2.0, Control Center, Media Widget, Aether Island та Aether Pocket.
* **Direct2D + DirectWrite GPU-рендеринг** з автоматичним fallback на GDI+, кешуванням статичних шарів (`PixelLayerCache`), Per-Monitor DPI v2 та плавним `120+ Гц` перетягуванням у режимі Frosted Glass Blur.
* **Єдина жива система тем + Aether Sync 2.0:** 6 тем включно з адаптивною палітрою з **Wallpaper Engine** та синхронізацією Windows 11 DWM, Windows Terminal, VS Code, Obsidian, Discord і Firefox / Zen.
* **30 мов інтерфейсу** з локалізованими календарями, погодою та миттєвим перемиканням на льоту.
* **Однопроцесний режим (Single-Process Mode)** або ізольовані процеси + **автооновлення в 1 клік** із GitHub Releases.

### Огляд модулів

* [1. Лаунчер і Центр налаштувань (`Alt + A`)](#1-лаунчер-і-центр-налаштувань-alt--a)
* [2. Aether Spotlight (`Alt + Space`)](#2-aether-spotlight-alt--space)
* [3. Desktop 2.0 (`Alt + ~`)](#3-desktop-20-alt--)
* [4. Aether Control Center (`Alt + S`)](#4-aether-control-center-alt--s)
* [5. Aether Media Widget (`Alt + M`)](#5-aether-media-widget-alt--m)
* [6. Aether Island (`Alt + I`)](#6-aether-island-alt--i)
* [7. Aether Pocket (`Alt + P`)](#7-aether-pocket-alt--p)

---

#### 1. Лаунчер і Центр налаштувань (`Alt + A`)

Центральна панель керування всією екосистемою у сучасному шаруватому matte/glass дизайні.

* Увімкнення/вимкнення всіх фонових модулів у реальному часі та перемикання **Single-Process Mode** (усі модулі в одному процесі для мінімуму RAM).
* **3 режими поверхні:** `Непрозоре` / `Напівпрозоре` / `Розмиття` (Frosted Glass Blur із zero-GDI+ композитором перетягування).
* **6 синхронізованих тем:** `Авто (шпалери)`, `Liquid Glass`, `Aether Eclipse`, `Misty Forest`, `Catppuccin Mocha`, `Tokyo Night`.
* **Конструктор блоків Control Center** (`↑` / `↓` + вмикання секцій), запис власних хоткеїв для всіх 7 модулів із перевіркою конфліктів, експорт/імпорт `.json`-профілів та **автооновлення в 1 клік** (`.exe` / `.zip` із перевіркою `Content-Length`, IEEE CRC-32, валідацією PE-секцій і відкатом `.exe.old`).

---

#### 2. Aether Spotlight (`Alt + Space`)

Скляна командна палітра в стилі **Raycast / macOS Spotlight** на Direct2D + DirectWrite.

* Миттєвий нечіткий (fuzzy) пошук програм (Start Menu) і файлів (`Desktop`, `Downloads`, `Documents`, `Pictures`, `Videos`) + **асинхронна інтеграція Voidtools Everything SDK** (`Everything64.dll`) для пошуку по всьому диску без лагів UI.
* **Fast Preview (Split-Pane):** відкривається кнопкою `◉`, клавішами `Space` (на порожньому полі), `Ctrl + Space`, `F3` або `→`:
  * Зображення (`PNG`, `JPG`, `WebP`, `SVG`, `ICO`), **PDF** із гортанням сторінок та LRU-префетчем, **Office / RTF** (`DOCX`, `XLSX`, `PPTX`, `ODT` + галерея вбудованих зображень), **ZIP**-архіви, код із нумерацією рядків (`Cascadia Code`), інтерактивні папки та картки програм.
* Миттєва передача знайденого файлу в **Aether Pocket** через `Tab` / `Ctrl + P` або кнопку `+ Pocket`.

---

#### 3. Desktop 2.0 (`Alt + ~`)

Висувна прозора шторка поверх робочого столу (відкривається хоткеєм або наведенням на верхній край чистого столу).

* Асинхронна 1:1 синхронізація іконок Windows з кешуванням плиток (`icon_cache/`) та підтримкою мультимоніторності.
* Режими **Сітка (автозсув)** і **Вільне розміщення**, виділення рамкою (**Lasso**), `Ctrl + Клік`, групове перетягування, зовнішній `Drag & Drop` (`WM_DROPFILES`) і закріплений док **«Обрані»**.
* **Quick Look (`Space`):** миттєве скляне прев'ю файлів, PDF, Office-документів, ZIP-архівів, коду й папок прямо у шторці.
* Швидкий пошук з клавіатури, навігація стрілками, перейменування (`F2` з підтримкою емодзі / UTF-16), видалення в Кошик (`Delete`), системне меню Провідника (`Shift + ПКМ`).

---

#### 4. Aether Control Center (`Alt + S`)

Швидка скляна панель керування у правому верхньому куті (подієвий тригер кута з `0%` CPU у простої та захистом від повноекранних ігор і відео).

* Годинник, погода **Open-Meteo** з розгортуваним 3-денним прогнозом, інтерактивний календар, міні-плеєр, кільця **CPU / RAM / Батарея** та повзунки гучності (`CoreAudio`) і яскравості (`WMI` + `DDC/CI` для зовнішніх моніторів).
* **Dev Quick Bar (`devbar`):** індикатори **Docker / WSL / VPN** та живий список активних локальних портів (`:3000`, `:5173`, `:8000` тощо) з кнопками **відкрити `localhost` (`↗`)** та **завершити процес (`✕`)**.
* **Шухляди Wi-Fi та Bluetooth:** сканування й підключення Wi-Fi мереж (`wlanapi.dll`), перемикач аудіовиходів та **реальний `%` заряду Bluetooth-пристроїв**.
* Автоматична синхронізація адаптивної палітри й **екрана блокування Windows** зі шпалерами **Wallpaper Engine** (`scene.pkg` + анімовані GIF-прев'ю + `schemecolor`).

---

#### 5. Aether Media Widget (`Alt + M`)

Компактний або повний плеєр **Liquid Glass** через нативний WinRT SMTC (Spotify, YouTube Music, Chrome, Edge, Firefox, Telegram, VLC та інші плеєри).

* Кросфейд обкладинок, інтерактивна перемотка (**Seek**), регулювання гучності коліщатком (OSD), перемикач джерел (`⇄`) та фільтрація порожніх фонових UWP-сесій.
* **Живі синхронізовані тексти пісень (`♪`)** через `lrclib.net` з автоматичним прокручуванням під позицію треку.

---

#### 6. Aether Island (`Alt + I`)

Мінімалістична динамічна капсула у верхньому центрі екрана: з'являється при перемиканні треку (з обкладинкою) або Bluetooth-події (із зарядом `%`), розгортається при наведенні для керування плеєром і автоматично ховається у повноекранних іграх/відео.

---

#### 7. Aether Pocket (`Alt + P`)

Скляна «кишенька» (Drop Shelf) біля лівого краю екрана на до **24 елементів** із прокруткою та нативним OLE `DoDragDrop` у Telegram, Discord, браузер чи Провідник (приймає файли, скриншоти з буфера `Ctrl + V` і файли напряму зі Spotlight).

* **Фонова підготовка до шерингу в 1 клік:**
  * **`ZIP`** — потокове пакування всіх файлів і папок кишені в один UTF-8 `.zip`-архів;
  * **`→ JPG`** — швидка конвертація `PNG` / `WebP` / `BMP` у стиснутий JPEG (82%);
  * **`NoEXIF`** — lossless-очищення EXIF / GPS / XMP / IPTC та PNG-метаданих.

---

## 🎨 Aether Sync 2.0

Aether Suite синхронізує активну палітру (як адаптивну з **Wallpaper Engine**, так і будь-яку з 6 вбудованих тем) не лише між власними віджетами, а й на всю екосистему програм:

| Програма / Підсистема | Як застосовується | Оновлення на льоту |
| --- | --- | :---: |
| **Windows 11 (DWM)** | Системний акцентний колір (`AccentColor`, `ColorizationColor`) | ✅ Миттєво |
| **Windows Terminal** | Кольорова схема `"Aether Sync"` у `settings.json` | ✅ Миттєво |
| **VS Code** | `workbench.colorCustomizations` (із JSONC та автобекапом) + 3 готові пресети | ✅ Миттєво |
| **Obsidian** | Живий CSS-сніпет `.obsidian/snippets/aether-sync.css` у всіх vault-ах | ✅ Миттєво |
| **Discord (Vencord / Vesktop / Equicord / BetterDiscord)** | Тема `themes/aether-sync.theme.css` + автододавання в `enabledThemes` | ✅ Миттєво |
| **Firefox / Zen / Floorp** | `chrome/aether-sync.css` + ідемпотентний `@import` у `userChrome.css` та `user.js` | 🔄 Після рестарту |

---

## ⌨️ Гарячі клавіші

Усі комбінації можна перепризначити в Лаунчері (`Alt + A` → *Модулі* → *Гарячі клавіші*).

| Модуль | Комбінація | Додатковий тригер |
| --- | --- | --- |
| **Лаунчер і Налаштування** | `Alt + A` | Іконка в системному треї / запуск `AetherSuite.exe` |
| **Aether Spotlight** | `Alt + Space` | `Space` / `Ctrl+Space` / `F3` — Fast Preview • `Tab` — у Pocket |
| **Desktop 2.0** | `Alt + ~` | Наведення на верхній центр на чистому робочому столі |
| **Aether Media Widget** | `Alt + M` | Перемикач у Лаунчері / меню трею |
| **Aether Control Center** | `Alt + S` | Наведення курсора в правий верхній кут (`0.18 с`) |
| **Aether Pocket** | `Alt + P` | Піднесення перетягуваного файлу до лівого краю екрана |
| **Aether Island** | `Alt + I` | Автопоказ при ручній зміні треку або Bluetooth-події |

---

## 🚀 Встановлення

### Варіант 1 — Готовий реліз (без компіляції, рекомендовано)

1. Завантаж **`AetherSuite-win64-portable.zip`** (або окремий `AetherSuite.exe`) зі сторінки [GitHub Releases](https://github.com/domrobo/Widgets/releases/latest).
2. Розпакуй архів у зручну папку та вибери спосіб запуску:
   * **Встановлення в 1 клік:** запусти **`Install-AetherSuite.cmd`** — скрипт скопіює програму в `%LOCALAPPDATA%\AetherSuite`, створить ярлики в Пуск і на Робочому столі, налаштує миттєвий автозапуск через Task Scheduler і одразу запустить Aether Suite.
   * **Портативний режим:** просто відкрий **`AetherSuite.exe`** (конфіги зберігаються поруч із `.exe`).
3. Надалі оновлення виконується прямо з Лаунчера: **Модулі → Перевірити оновлення → Оновити зараз**.

### Варіант 2 — WinGet

```powershell
winget install domrobo.AetherSuite
```

### Варіант 3 — Збірка з вихідного коду

**Вимоги:** Windows 11 x64, [Rust (`x86_64-pc-windows-msvc`)](https://rustup.rs/) та Visual Studio Build Tools (C++ workload + Windows 11 SDK).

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

#### CLI-аргументи `AetherSuite.exe`

```powershell
# Запуск Лаунчера та всіх увімкнених модулів
.\AetherSuite.exe

# Тихий автозапуск у трей
.\AetherSuite.exe --minimized

# Запуск окремого модуля напряму
.\AetherSuite.exe --module spotlight   # desktop2 | widget | dashboard | island | pocket | spotlight
```

---

## 🏗️ Архітектура та продуктивність

### Порівняння споживання ресурсів

| Метрика | Aether Suite (Rust + Direct2D) | Типовий Electron / WebView2 Shell |
| --- | ---: | ---: |
| **Розмір бінарника (усі 7 модулів)** | **~2.0 МБ** | 120 – 250 МБ |
| **Сторонні рантайми** | **0** (чистий Win32 / Direct2D) | Chromium + Node.js / WebView2 |
| **Навантаження CPU у простої** | **~0.0%** (event-driven WinRT / Hooks) | 1 – 4% |
| **Споживання RAM (Single-Process Mode)** | **~15 – 28 МБ** | 220 – 450 МБ |
| **Холодний старт після логіну** | **< 150 мс** (`Task Scheduler`) | 2 – 5 с |

### Схема потоків даних (SOLID + Unidirectional Rust-MVVM)

```mermaid
flowchart LR
    Win["Win32 Window Host<br/>(wnd_proc, timers, tray, hooks)"] -->|Cmd / Input| VM["Pure-Rust ViewModel<br/>(isolated state & logic)"]
    VM -->|RenderState| Canvas["Canvas API<br/>(Direct2D + DirectWrite / GDI+ fallback)"]
    Canvas --> Surface["32bpp PARGB LayeredSurface<br/>(UpdateLayeredWindow)"]
    VM -->|Vec&lt;Effect&gt;| Services["Domain Services<br/>(PreviewRegistry, DevEnv, SharePrep, Spotlight, ThemeSync, WallpaperSync)"]
```

### Структура проєкту

```text
Widgets/
├── .github/           # CI/CD workflows (ci.yml, release.yml), issue forms, PR template, CODEOWNERS
├── docs/              # System architecture specification (ARCHITECTURE.md) & brand assets
├── src/
│   ├── core/          # ConfigRepository (atomic writes), DirtyFlags, MediaHub, PixelLayerCache
│   ├── i18n/          # 30 мов інтерфейсу + локалізовані календарі (translations.tsv)
│   ├── modules/       # launcher, spotlight, desktop2, dashboard (+ dev_bar), widget, island, pocket
│   ├── render/        # Canvas trait, Direct2D + DirectWrite backend (d2d.rs), GDI+ fallback
│   ├── services/      # theme_sync, wallpaper_sync, spotlight_search, dev_env, share_prep, preview/
│   ├── ecosystem.rs   # Wi-Fi (wlanapi), Bluetooth + PnP Battery, lrclib lyrics, GitHub self-updater
│   ├── smtc.rs        # WinRT SMTC media bridge & UWP session filter
│   └── suite_ipc.rs   # Конфіги, хоткеї, профілі, IPC-шина, автозапуск Task Scheduler
├── scripts/           # build.ps1, install.ps1, install_portable.ps1, package_release.ps1
├── installer/winget/  # WinGet маніфест (domrobo.AetherSuite.yaml)
└── vscode/presets/    # Готові пресети тем для VS Code
```

---

## 📄 Документація, спільнота та ліцензія

* **Ліцензія:** [PolyForm Noncommercial License 1.0.0](./LICENSE) (див. також [NOTICE](./NOTICE)) — вільне некомерційне використання, вивчення й модифікація; комерційне використання без дозволу авторів заборонене.
* **Інженерна документація:** [Architecture](./docs/ARCHITECTURE.md) · [Changelog](./CHANGELOG.md) · [Contributing](./CONTRIBUTING.md) · [Security Policy](./SECURITY.md) · [Code of Conduct](./CODE_OF_CONDUCT.md)
* **CI/CD та дистрибуція:** [CI](./.github/workflows/ci.yml) · [Release Pipeline](./.github/workflows/release.yml) · [WinGet Manifest](./installer/winget/domrobo.AetherSuite.yaml)

> Детальніше про релізи та завантаження — на сторінці [GitHub Releases](https://github.com/domrobo/Widgets/releases)
