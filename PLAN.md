# План архітектурного рефакторингу Aether Suite (v3.1 / v4.0)

> Етап 1 (оптимізація перформансу: `Font`/`StringFormat` кеш, `StaticLayerCache`, `DirtyFlags`, єдиний event-driven `MediaHub`, розумний `TIMER_ANIM`, асинхронний `QuickLookWorker` з LRU-кешем і префетчем) **вже реалізовано** (`5e26f32`). Нижче — залишок плану.

## Мета

Декомпозувати великі монолітні модулі за принципами **SOLID** та **Unidirectional Rust-MVVM**, винести доменні сервіси в окремі компоненти, покрити бізнес-логіку unit-тестами (`cargo test --offline`) без GUI-залежностей і (опційно) підготувати перехід на GPU-рендерер Direct2D. Усі конфіги (`*_config.json`, `adaptive_theme.json`, `baseline_positions.json`, `layout_cache.json`) зберігають 100% зворотну сумісність; збірка лишається 100% `--offline` без нових зовнішніх крейтів.

### Поточні архітектурні борги

| Проблема | Де знаходиться | Наслідок |
|---|---|---|
| Монолітні UI-файли (порушення SRP/OCP/DIP) | [desktop2.rs](src/modules/desktop2.rs), [launcher.rs](src/launcher.rs), [dashboard.rs](src/modules/dashboard.rs), [widget.rs](src/modules/widget.rs) | Стан, бізнес-логіка, Win32 `wnd_proc`, GDI+ малювання, COM Explorer і Wallpaper Engine sync змішані в одних структурах (`AppState`, `DashApp`, `WidgetApp`, `LauncherApp`). Неможливо тестувати бізнес-логіку без Win32-вікон. |
| Жорстко зашитий диспетчер форматів Quick Look | [quick_preview.rs](src/quick_preview.rs) | Додавання нового формату прев'ю вимагає редагувати монолітний `build_preview_for_path`. |
| Жорстко зашиті секції Control Center | [dashboard.rs](src/modules/dashboard.rs) | Висота, рендер і кліки кожного блоку розкидані по великих `match blk.id.as_str()`. |
| 6 окремих процесів за замовчуванням | [suite_ipc.rs](src/suite_ipc.rs#L127) | Розглядається переведення `single_process_mode = true` у дефолт (мінус ~50% RAM і спільний `MediaHub` у пам'яті), із перемикачем назад у Multi-Process у Лаунчері. |

---

## Цільова архітектура (SOLID + Unidirectional Rust-MVVM)

```mermaid
flowchart LR
    Win["Window Host (Win32 wnd_proc, timers, HWND)"] -->|UiEvent / SystemEvent| VM["ViewModel (Pure Rust, 0 Win32/GDI+)"]
    VM -->|DirtyFlags + RenderState| View["View (Canvas / StaticLayerCache)"]
    View -->|HitMap| Win
    VM -->|Vec&lt;Effect&gt;| Exec["Effect Executor (Background Threads / Services)"]
    Exec -->|MediaHub / WallpaperSync / QuickPreview| Services["Domain Services (Traits - DIP)"]
    Services -->|WM_APP notify| Win
```

### Реалізація принципів SOLID

- **S — Single Responsibility**:
  - `WallpaperSyncService` виноситься з `dashboard.rs` у `src/services/wallpaper_sync.rs`.
  - `ExplorerSyncService` (COM `IShellWindows`/`IFolderView`) виноситься з `desktop2.rs` у `src/services/explorer_sync.rs`.
  - OLE drag-and-drop COM vtables виносяться з `pocket.rs` у `src/services/ole_drop.rs`.
  - Кожен великий модуль ділиться на `model.rs`, `viewmodel.rs`, `view.rs`, `window.rs`.
- **O — Open/Closed**:
  - `PreviewProvider` trait у `src/services/preview/` — нові формати додаються реєстрацією провайдера.
  - `DashboardSection` trait у `src/modules/dashboard/sections/` — кожен блок Control Center інкапсулює висоту, рендер і кліки.
- **L — Liskov Substitution**:
  - Будь-яка реалізація `ConfigRepository<T>` (`JsonFileStore` або `InMemoryStore`), `PreviewProvider`, `DashboardSection` та `Canvas` (`GdiPlus` або `Direct2D`) взаємозамінна без побічних ефектів.
- **I — Interface Segregation**:
  - Вузькі трейти: `MediaReader`, `MediaControls`, `ThemeSource`, `PreviewProvider`, `DashboardSection`.
- **D — Dependency Inversion**:
  - `ViewModel` не викликає `std::fs`, `PostMessageW` чи `Graphics` напряму — повертає типізовані `Effect`-и й працює через трейти.

---

## Етап 2: Архітектура SOLID + Rust-MVVM

### Цільова структура `src/`

```text
src/
├── main.rs
├── lib.rs
├── core/
│   ├── mod.rs
│   ├── config_store.rs       # [NEW] ConfigRepository<T> trait + JsonFileStore + InMemoryStore (DIP)
│   ├── dirty.rs              # (вже є)
│   ├── media_hub.rs          # (вже є) + додати MediaControls / MediaReader traits
│   └── render_cache.rs       # (вже є)
├── services/
│   ├── mod.rs
│   ├── wallpaper_sync.rs     # [NEW] Винесено з dashboard.rs (SRP): scene.pkg, preview, LockScreen, adaptive theme
│   ├── explorer_sync.rs      # [NEW] Винесено з desktop2.rs (SRP): COM IShellWindows/IFolderView
│   ├── ole_drop.rs           # [NEW] Винесено з pocket.rs (SRP): IDataObject / IDropSource COM vtables
│   ├── preview/              # [REFACTOR] quick_preview.rs -> PreviewProvider trait (OCP):
│   │   ├── mod.rs            # PreviewProvider trait + PreviewRegistry + QuickLookWorker + PageLruCache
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
│   │   ├── quick_look_view.rs# Модалка Quick Look (Loading/Image/PDF/DocxGallery/Folder/Text)
│   │   ├── menu.rs           # Aether Eclipse context menu
│   │   └── window.rs         # Win32 wnd_proc, sensor window, FSW, drag-and-drop
│   ├── launcher/
│   │   ├── mod.rs            # pub fn run_launcher(minimized)
│   │   ├── model.rs          # LauncherState, TabId, HitId
│   │   ├── viewmodel.rs      # LauncherViewModel + LauncherCmd + LauncherEffect (unit-tested)
│   │   ├── view.rs           # Sidebar + 4 tabs rendering
│   │   └── window.rs         # Win32 wnd_proc, hotkey recorder, tray
│   ├── island.rs
│   └── pocket.rs
├── gdip.rs
├── d2d_emoji.rs
├── theme.rs
├── suite_ipc.rs
├── i18n.rs
├── tray.rs
├── md5.rs
└── win_utils.rs
```

### Ключові інтерфейси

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

pub trait ConfigRepository<T> {
    fn load(&self) -> T;
    fn save(&self, value: &T);
}
```

### Порядок виконання Етапу 2
1. **Крок 2.1**: `src/core/config_store.rs` (`ConfigRepository<T>` + `JsonFileStore` + `InMemoryStore`) + винесення `src/services/wallpaper_sync.rs`, `src/services/explorer_sync.rs`, `src/services/ole_drop.rs`.
2. **Крок 2.2**: Рефакторинг `quick_preview.rs` у `src/services/preview/` з `PreviewProvider` trait та `PreviewRegistry`.
3. **Крок 2.3**: MVVM-декомпозиція `widget/` → `dashboard/` (з `DashboardSection` trait) → `desktop2/` (з `grid.rs`) → `launcher/`.
4. **Крок 2.4**: Комплексний набір unit-тестів на всі `ViewModel`, `grid.rs`, `PreviewRegistry` та `ConfigRepository`.

---

## Етап 3 (Опційно): GPU-рендерер на Direct2D + DirectWrite

> [!NOTE]
> У [Cargo.toml](Cargo.toml#L32-L37) вже увімкнені `Win32_Graphics_Direct2D`, `Win32_Graphics_DirectWrite` та `Win32_Graphics_Dxgi`, а [d2d_emoji.rs](src/d2d_emoji.rs) вже ініціалізує `ID2D1Factory` і `IDWriteFactory`. Нових крейтів не знадобиться.

1. **Абстракція `Canvas` (`src/render/canvas.rs`)**: уніфіковані примітиви (`fill_round_rect`, `stroke_round_rect`, `fill_linear_grad`, `fill_radial_grad`, `draw_text`, `draw_bitmap`, `push_clip_round_rect`).
2. **Реалізація `Direct2DCanvas` (`src/render/d2d.rs`)**:
   - `ID2D1DCRenderTarget` поверх top-down 32-bit `DIBSection` (повна сумісність з `UpdateLayeredWindow` + `WS_EX_LAYERED` без рамок Win11).
   - Апаратне згладжування округлих прямокутників, градієнтів, DirectWrite субпіксельної типографіки та кольорових емодзі в одному проході.
3. **Поступове перемикання**: спершу `widget` і `island`, потім `dashboard` і `desktop2`, з `GdiPlusCanvas` як автоматичним fallback.

---

## План верифікації

### Автоматизовані тести (`--offline`)

```powershell
cargo test --lib --offline
cargo build --release --offline
```

**Покриття unit-тестами після Етапу 2**:
- `WidgetViewModel`: зміна треку, crossfade, зупинка `TIMER_ANIM` на паузі (`SetAnimTimer(false)`), compact/lyrics, гучність, синхронізація теми.
- `DashboardViewModel`: порядок та вмикання/вимикання `DashboardSection`, Wi-Fi/BT drawers, зміна теми з `broadcast_theme_sync`, розрахунок висоти панелі.
- `Desktop2ViewModel` & `grid.rs`: Grid auto-shift, Free-mode, Lasso, Pinned Dock, F2 rename, асинхронний Quick Look (`req_id` ігнорує застарілі відповіді).
- `LauncherViewModel`: вкладки, запис хоткеїв, експорт/імпорт `SuiteProfile` через `InMemoryConfigStore`.
- `PreviewRegistry`: класифікація `.exe`/`.lnk` vs файлів/папок, вибір правильного `PreviewProvider` для `.docx`, `.pdf`, `.txt`, `.zip`, папок.

### Ручна перевірка
- Усі 6 вікон: Media Widget, Aether Island, Control Center (`Alt+S`), Desktop 2.0 (`Alt+~`) + Quick Look (`Space`), Aether Pocket (`Alt+P`), Launcher (`Alt+A`), плюс перевірка Single-Process Mode.
