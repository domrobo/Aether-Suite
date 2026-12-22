# План оптимізації та архітектурного рефакторингу Aether Suite (v3.1 / v4.0)

## Мета

Зробити **Aether Suite** помітно швидшим, легшим по CPU/RAM та зручним для подальшого розвитку й тестування, не втрачаючи жодної наявної фічі v3.0.0 та зберігаючи 100% `--offline` збірку без додаткових зовнішніх крейтів.

### Виявлені вузькі місця у поточній кодовій базі (~26.5k рядків Rust)

| Проблема | Де знаходиться | Наслідок зараз |
|---|---|---|
| Повна перемальовка всього Liquid Glass на кожному кадрі анімації (`55 ms` ≈ 18 FPS) | [widget.rs](src/modules/widget.rs#L684-L927) | На кожен тік еквалайзера/marquee заново створюються 4 шари тіні, `FrostedBackdrop`, 3 градієнти, `PathGradientBrush`, 2 обводки та 6+ GDI+ `Font`/`StringFormat`. Таймер не вимикається на паузі. |
| 3 незалежні WinRT SMTC-поллери | [widget.rs](src/modules/widget.rs#L2663), [dashboard.rs](src/modules/dashboard.rs#L109), [island.rs](src/modules/island.rs#L701) | 3 окремих потоки опитують WinRT SMTC кожні 480–900 ms і тричі читають/декодують ту саму обкладинку треку. |
| Синхронний Quick Look на UI-потоці | [desktop2.rs](src/modules/desktop2.rs) + [quick_preview.rs](src/quick_preview.rs#L183) | Відкриття великих `.pdf` / `.docx` (18–20 MB) та гортання сторінок блокує вікно Desktop 2.0 на 150–600 ms. |
| Монолітні UI-файли (порушення SRP/OCP/DIP) | `desktop2.rs` (4,726), `launcher.rs` (3,434), `dashboard.rs` (3,394), `widget.rs` (2,670) | Стан, бізнес-логіка, Win32 `wnd_proc`, GDI+ малювання, COM Explorer і Wallpaper Engine sync змішані в одних структурах (`AppState`, `DashApp`, `WidgetApp`, `LauncherApp`). Неможливо писати unit-тести на бізнес-логіку без створення вікон. |
| 6 окремих процесів за замовчуванням | [suite_ipc.rs](src/suite_ipc.rs#L127) | `single_process_mode: false` множить накладні витрати процесів, GDI+ токенів, шрифтів та WinRT runtime у 6 разів. |

---

## Ключові архітектурні рішення

> [!IMPORTANT]
> 1. **Поетапність**:
>    - **Етап 1 (Перформанс)** + **Етап 2 (SOLID + Rust-MVVM + unit-тести)** — базовий цикл рефакторингу.
>    - **Етап 3 (Direct2D GPU)** — опційний етап після замірів продуктивності на Етапах 1–2.
> 2. **Single-Process Mode**:
>    - Розглядається переведення `single_process_mode = true` у дефолт (мінус ~50% RAM і спільний `MediaHub` у пам'яті без дублювання SMTC), зі збереженням перемикача назад у Multi-Process у Лаунчері.
> 3. **Зворотна сумісність конфігів**:
>    - Усі поточні JSON-файли (`suite_config.json`, `veil_config.json`, `widget_config.json`, `dashboard_config.json`, `adaptive_theme.json`, `baseline_positions.json`, `layout_cache.json`) зберігають **100% сумісність формату**.

---

## Цільова архітектура (SOLID + Unidirectional Rust-MVVM)

У Rust замість двостороннього `INotifyPropertyChanged` використовується **Unidirectional Rust-MVVM (Model → ViewModel → View + Effects)**:

```mermaid
flowchart LR
    Win["Window Host (Win32 wnd_proc, timers, HWND)"] -->|UiEvent / SystemEvent| VM["ViewModel (Pure Rust, 0 Win32/GDI+)"]
    VM -->|DirtyFlags + RenderState| View["View (Canvas / StaticGlassCache)"]
    View -->|HitMap| Win
    VM -->|Vec&lt;Effect&gt;| Exec["Effect Executor (Background Threads / Services)"]
    Exec -->|MediaHub / WallpaperSync / QuickPreview| Services["Domain Services (Traits - DIP)"]
    Services -->|WM_APP notify| Win
```

### Реалізація принципів SOLID

- **S — Single Responsibility**:
  - `WallpaperSyncService` виноситься з `dashboard.rs` у `src/services/wallpaper_sync.rs`.
  - `ExplorerSyncService` (COM `IShellWindows`/`IFolderView`) виноситься з `desktop2.rs` у `src/services/explorer_sync.rs`.
  - Кожен великий модуль ділиться на `model.rs`, `viewmodel.rs`, `view.rs`, `window.rs` (жодного файлу > 800–1000 рядків).
- **O — Open/Closed**:
  - `PreviewProvider` trait у `quick_preview` — нові типи файлів підключаються реєстрацією провайдера, без редагування великого `match`.
  - `DashboardSection` trait у `dashboard` — кожен блок Control Center (`calendar`, `media`, `telemetry`, `sliders`, `toggles`, `actions`, `themes`) інкапсулює свою висоту, рендер і кліки.
- **L — Liskov Substitution**:
  - Будь-яка реалізація `MediaService` (in-process `MediaHub` або standalone `LocalSmtcService`), `ConfigRepository<T>` (`JsonFileStore` або `InMemoryStore`), `PreviewProvider` та `RenderBackend` (`GdiPlus` або `Direct2D`) взаємозамінна без побічних ефектів.
- **I — Interface Segregation**:
  - Вузькі трейти замість одного "бога-сервісу": `MediaReader`, `MediaControls`, `ThemeSource`, `PreviewProvider`, `DashboardSection`.
- **D — Dependency Inversion**:
  - `ViewModel` не викликає `std::fs`, `PostMessageW`, `SmtcBridge` чи `Graphics` напряму — він повертає типізовані `Effect`-и та працює через трейти, що дає змогу запускати швидкі `cargo test --offline` без Win32-вікон.

---

## Запропоновані зміни

### Етап 1: Оптимізація продуктивності (CPU / RAM / відгук UI)

#### `[NEW]` `src/core/media_hub.rs`
Єдиний потокобезпечний центр медіа для всього Suite:
- **Event-driven WinRT SMTC**: підписка на `CurrentSessionChanged`, `MediaPropertiesChanged`, `PlaybackInfoChanged`, `TimelinePropertiesChanged` через `windows::Foundation::TypedEventHandler` (вже увімкнено в `Cargo.toml` під фічею `"Foundation"`).
- **Fallback-таймер** раз на 5 секунд лише для корекції розсинхрону таймлайну (замість 3 циклів кожні 480–900 ms).
- **Єдине декодування обкладинки**: `Arc<MediaSnapshot>` зберігає `thumb_bytes: Option<Arc<[u8]>>` + `thumb_hash: u64`, тому підписники не клонують сотні кілобайт і не декодують обкладинку повторно, якщо `thumb_hash` не змінився.
- **Підписники**: `MediaHub::global().subscribe(hwnd, wm_notify)` + `dispatch(MediaCommand)` (`PlayPause`, `Next`, `Prev`, `Seek(f64)`, `CycleSession`).
- **Потік у MTA**: гарантує відсутність STA-deadlock при читанні `IRandomAccessStreamReference`.

```rust
pub enum MediaCommand {
    Refresh,
    Prev,
    TogglePlay,
    Next,
    Seek(f64),
    CycleSession,
}

pub struct SharedMediaState {
    pub snapshot: Arc<MediaSnapshot>,
    pub version: u64,
    pub thumb_hash: u64,
}
```

#### `[NEW]` `src/core/render_cache.rs`
Спільні прискорювачі рендерингу для всіх Liquid Glass вікон:
- `FontCache` (thread-local кеш `Font` + 4 кешовані `StringFormat`) — прибирає створення й знищення десятків GDI+ об'єктів на кожному кадрі.
- `StaticLayerCache<K: Eq>`: зберігає попередньо відрендерений `Bitmap` (тінь + `FrostedBackdrop` + scrim + chromatic aura + convex sheen + specular gloss + 2 обводки + скруглена обкладинка). Перемальовується лише при зміні ключа `K` (тема, альфа, позиція, обкладинка, розмір).

#### `[MODIFY]` [src/modules/widget.rs](src/modules/widget.rs)
- Підключення `StaticLayerCache<WidgetGlassKey>` та `FontCache`: на тіку анімації блітується готовий фон, а малюються лише 3 стовпчики еквалайзера, прогрес-бар, marquee-текст, ховер кнопок, OSD гучності та поточний рядок тексту пісні.
- **Розумний життєвий цикл `TIMER_ANIM`**:
  - Коли `is_playing == false && cover_fade >= 1.0 && !needs_marquee` — таймер `TIMER_ANIM` зупиняється (`KillTimer`), споживання CPU падає до **0.0%**.
  - При `is_auto_hidden_by_app || cfg.is_hidden` — таймери призупиняються.
- Перехід з власного `SmtcBridge`-воркера на `MediaHub::global()`.

#### `[MODIFY]` [src/modules/island.rs](src/modules/island.rs)
- Прибирається власний SMTC polling-потік (`240 ms` цикл). `Island` підписується на `MediaHub::global()` і реагує миттєво на зміну `track_key` або появу `thumb_bytes` (затримка < 20 ms замість ~480 ms).
- Моніторинг підключення Bluetooth виноситься в окремий легкий інтервал (раз на 4 с).

#### `[MODIFY]` [src/modules/dashboard.rs](src/modules/dashboard.rs)
- Прибирається власний `SmtcBridge` із `WorkerCmd` — використовується `MediaHub::global()`.
- Додається `StaticLayerCache` для каркасу картки Control Center (тінь + `FrostedBackdrop` + скло + обводка), щоб під час перетягування слайдерів гучності/яскравості та анімації слайду не перемальовувати фон.
- Телеметрія CPU/RAM/Battery опитується **лише коли панель відкрита** (`is_open == true`), а не у фоні.

#### `[MODIFY]` [src/quick_preview.rs](src/quick_preview.rs) & [src/modules/desktop2.rs](src/modules/desktop2.rs)
- Додається варіант `PreviewContent::Loading { label: String }`.
- При натисканні `Space` або навігації по папці/сторінках PDF/DOCX:
  1. Миттєво відкривається картка зі станом `Loading` (0 ms блокування UI).
  2. Запит із `request_id: u64` відправляється на виділений MTA-воркер `QuickLookWorker`.
  3. Готовий `PreviewContent` (або відрендерена сторінка) повертається через `WM_APP_PREVIEW_READY`; застарілі `request_id` відкидаються.
- **LRU-кеш сторінок (4 останні)** для PDF та DOCX-галереї + фоновий префетч наступної сторінки (`page + 1`) — перелистування сторінок стає миттєвим.

---

### Етап 2: Архітектура SOLID + Rust-MVVM

#### Цільова структура `src/`

```text
src/
├── main.rs
├── lib.rs
├── core/
│   ├── mod.rs
│   ├── config_store.rs       # ConfigRepository<T> trait + JsonFileStore + InMemoryStore (DIP)
│   ├── dirty.rs              # DirtyFlags bitmask для оптимізації перемальовки
│   ├── media_hub.rs          # Єдиний event-driven SMTC hub + MediaService trait
│   └── render_cache.rs       # FontCache + StaticLayerCache
├── services/
│   ├── mod.rs
│   ├── wallpaper_sync.rs     # Винесено з dashboard.rs (SRP): scene.pkg, LockScreen, adaptive theme
│   ├── explorer_sync.rs      # Винесено з desktop2.rs (SRP): COM IShellWindows/IFolderView
│   ├── preview/              # Рефакторинг quick_preview.rs (OCP):
│   │   ├── mod.rs            # PreviewProvider trait + PreviewRegistry + AsyncPreviewWorker + LRU
│   │   ├── zip_deflate.rs    # Seek-based ZIP + RFC 1951 DEFLATE
│   │   ├── office.rs         # DOCX/XLSX/PPTX/ODT text + DocxGallery provider
│   │   ├── pdf.rs            # Windows.Data.Pdf provider
│   │   ├── text_code.rs      # UTF-8/UTF-16/Win-1251 + RTF provider
│   │   └── filesystem.rs     # Folder, Image, ShellThumb, BinaryHex, LnkResolver
│   ├── ecosystem.rs          # Wi-Fi, Bluetooth, Lyrics, GitHub Updater, OS palette sync
│   └── sys_controls.rs       # CoreAudio, WMI/DDC-CI, Weather, Telemetry
├── modules/
│   ├── mod.rs
│   ├── widget/
│   │   ├── mod.rs            # pub fn run()
│   │   ├── model.rs          # WidgetState, WidgetMenuItem
│   │   ├── viewmodel.rs      # WidgetViewModel + WidgetCmd + WidgetEffect (unit-tested)
│   │   ├── view.rs           # Liquid Glass + StaticLayerCache + HitMap
│   │   └── window.rs         # Win32 wnd_proc, WinEventHook, tray, menu window
│   ├── dashboard/
│   │   ├── mod.rs            # pub fn run()
│   │   ├── model.rs          # DashboardState, LiveSample, DrawerState
│   │   ├── viewmodel.rs      # DashboardViewModel + DashCmd + DashEffect (unit-tested)
│   │   ├── sections/         # DashboardSection trait (OCP):
│   │   │   ├── mod.rs
│   │   │   ├── header_weather.rs
│   │   │   ├── calendar.rs
│   │   │   ├── media.rs
│   │   │   ├── telemetry.rs
│   │   │   ├── sliders.rs
│   │   │   ├── toggles_drawers.rs
│   │   │   └── actions_themes.rs
│   │   ├── view.rs           # Card compositor + section layout
│   │   └── window.rs         # Win32 wnd_proc, hot-zone, LL mouse hook
│   ├── desktop2/
│   │   ├── mod.rs            # pub fn run()
│   │   ├── model.rs          # SpatialDesktopItem, QuickLookModel, SelectionState
│   │   ├── grid.rs           # Чиста математика сітки, автозсуву, lasso (unit-tested)
│   │   ├── viewmodel.rs      # Desktop2ViewModel + D2Cmd + D2Effect (unit-tested)
│   │   ├── view.rs           # Curtain, icons, pinned dock, HUD
│   │   ├── quick_look_view.rs# Модалка Quick Look (Image/PDF/DocxGallery/Folder/Text/Loading)
│   │   ├── menu.rs           # Aether Eclipse context menu
│   │   └── window.rs         # Win32 wnd_proc, sensor window, FSW, drag-and-drop
│   ├── launcher/
│   │   ├── mod.rs            # pub fn run_launcher(minimized)
│   │   ├── model.rs          # LauncherState, TabId, HitId
│   │   ├── viewmodel.rs      # LauncherViewModel + LauncherCmd + LauncherEffect (unit-tested)
│   │   ├── view.rs           # Sidebar + 4 tabs rendering
│   │   └── window.rs         # Win32 wnd_proc, hotkey recorder, tray
│   ├── island.rs             # Легкий модуль (~750 рядків), підключений до MediaHub
│   └── pocket.rs             # Легкий модуль (~1150 рядків) + винесення COM drag-drop у ole_drop.rs
├── gdip.rs
├── d2d_emoji.rs
├── theme.rs
├── suite_ipc.rs
├── i18n.rs
├── tray.rs
├── md5.rs
└── win_utils.rs
```

#### Приклад Rust-MVVM інтерфейсу (`WidgetViewModel`)

```rust
pub enum WidgetCmd {
    MediaUpdated(Arc<MediaSnapshot>),
    ThemeChanged(SuiteTheme),
    ConfigReloaded(WidgetConfig, SuiteConfig),
    ClickAt(PointI),
    WheelDelta { delta: i32, ctrl: bool },
    AnimTick,
    LyricsArrived { track_key: String, track: Option<LyricsTrack> },
    ToggleLyrics,
}

pub enum WidgetEffect {
    SendMedia(MediaCommand),
    FetchLyrics { title: String, artist: String, track_key: String },
    AdjustVolume(i32),
    SaveConfig(WidgetConfig),
    SetAnimTimer(bool),
    BroadcastManualTrack,
    OpenContextMenu(PointI),
}

impl WidgetViewModel {
    pub fn dispatch(&mut self, cmd: WidgetCmd) -> Vec<WidgetEffect> {
        // Чиста логіка без Win32 і без GDI+:
        // оновлює стан, виставляє self.dirty (STATIC_CARD / DYNAMIC / LAYOUT),
        // повертає список побічних ефектів.
    }
}
```

#### Приклад OCP-інтерфейсів (`PreviewProvider` та `DashboardSection`)

```rust
pub trait PreviewProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn supports(&self, path: &Path, ext: &str) -> bool;
    fn build(&self, path: &Path, lang: Lang) -> Option<(String, PreviewContent)>;
}

pub trait DashboardSection {
    fn id(&self) -> &'static str;
    fn measure_height(&self, vm: &DashboardViewModel, dpi: f32) -> i32;
    fn render(&self, g: &Graphics, rect: RectI, vm: &DashboardViewModel, hits: &mut DashHitMap);
}
```

---

### Етап 3 (Опційно): GPU-рендерер на Direct2D + DirectWrite

> [!NOTE]
> У [Cargo.toml](Cargo.toml#L32-L37) вже увімкнені `Win32_Graphics_Direct2D`, `Win32_Graphics_DirectWrite` та `Win32_Graphics_Dxgi`, а [d2d_emoji.rs](src/d2d_emoji.rs) вже ініціалізує `ID2D1Factory` і `IDWriteFactory`. Нових крейтів не знадобиться.

1. **Абстракція `Canvas` (`src/render/canvas.rs`)**: уніфіковані примітиви (`fill_round_rect`, `stroke_round_rect`, `fill_linear_grad`, `fill_radial_grad`, `draw_text`, `draw_bitmap`, `push_clip_round_rect`).
2. **Реалізація `Direct2DCanvas` (`src/render/d2d.rs`)**:
   - `ID2D1DCRenderTarget` поверх top-down 32-bit `DIBSection` (повна сумісність з `UpdateLayeredWindow` + `WS_EX_LAYERED` без рамок Win11).
   - Апаратне згладжування округлих прямокутників, градієнтів, DirectWrite субпіксельної типографіки та кольорових емодзі в одному проході.
3. **Поступове перемикання**: спершу `widget` і `island`, потім `dashboard` і `desktop2`, з `GdiPlusCanvas` як автоматичним fallback.

---

## Порядок виконання (інкрементально)

1. **Крок 1.1**: `src/core/render_cache.rs` (`FontCache` + `StaticLayerCache`) + `src/core/dirty.rs` + `src/core/config_store.rs`.
2. **Крок 1.2**: `src/core/media_hub.rs` (event-driven WinRT SMTC + `Arc<MediaSnapshot>` + `thumb_hash`) і переведення `widget`, `dashboard`, `island` на `MediaHub`.
3. **Крок 1.3**: Статичне кешування шарів + розумний `TIMER_ANIM` у `widget`, `dashboard`; асинхронний `QuickLookWorker` + LRU-кеш сторінок у `desktop2` / `quick_preview`.
4. **Крок 2.1**: Винесення сервісів `src/services/wallpaper_sync.rs`, `src/services/explorer_sync.rs` та рефакторинг `quick_preview` на `PreviewProvider` trait.
5. **Крок 2.2**: MVVM-декомпозиція `widget/` → `dashboard/` (з `DashboardSection` trait) → `desktop2/` (з `grid.rs`) → `launcher/`.
6. **Крок 2.3**: Комплексний набір unit-тестів на всі `ViewModel`, `grid.rs`, `PreviewProvider` реєстр, `StaticLayerCache`, `ConfigRepository` та `MediaHub`.
7. **Крок 3 (опційно)**: `Canvas` trait + `Direct2DCanvas` бекенд.

---

## План верифікації

### Автоматизовані тести (`--offline`)

```powershell
cargo test --offline
cargo build --release --offline
```

**Покриття unit-тестами**:
- `WidgetViewModel`: зміна треку, crossfade, зупинка `TIMER_ANIM` на паузі (`SetAnimTimer(false)`), compact/lyrics, `Ctrl+Wheel` / гучність, синхронізація теми.
- `DashboardViewModel`: порядок та вмикання/вимикання `DashboardSection`, Wi-Fi/BT drawers, зміна теми з `broadcast_theme_sync`, розрахунок висоти панелі.
- `Desktop2ViewModel` & `grid.rs`: Grid auto-shift, Free-mode, Lasso, Pinned Dock, F2 rename, асинхронний Quick Look (`request_id` ігнорує застарілі відповіді).
- `LauncherViewModel`: вкладки, запис хоткеїв, експорт/імпорт `SuiteProfile` через `InMemoryConfigStore`.
- `PreviewRegistry`: класифікація `.exe`/`.lnk` vs файлів/папок, вибір правильного `PreviewProvider` для `.docx`, `.pdf`, `.txt`, `.zip`, папок.

### Замір продуктивності та ручна перевірка

1. **Замір до / після** (`Get-Process AetherSuite`): кількість процесів, сумарний Working Set (RAM, MB) та CPU-час за 30 с при відтворенні і на паузі.
2. **Функціональна перевірка всіх 6 вікон**: Media Widget, Aether Island, Control Center (`Alt+S`), Desktop 2.0 (`Alt+~`) + Quick Look (`Space`), Aether Pocket (`Alt+P`), Launcher (`Alt+A`).
