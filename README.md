# Luna Commander

A fast, keyboard-first, **Total Commander–inspired dual-pane cross-platform file manager** built in pure **Rust** with **`egui` / `eframe`**.

---

## Key Features

- **Dual-Pane & Multi-Tab Browsing**: Symmetric Left/Right panes with independent tabs (`Cmd/Ctrl+T`, `Cmd/Ctrl+W`), Total Commander–style **Tab Locking** (`Locked` & `Locked, Directory Changes Allowed` via tab right-click menu with left lock badge), history navigation, rounded breadcrumb bar with hover highlights, collapsible left navigation sidebar, and one-click pane swap.
- **Virtualized High-Performance File Table**: Powered by `egui_extras::TableBuilder` with virtualized row rendering, adjustable file list font size (`11px–24px`), dynamic column auto-fit, multi-column sorting (`Name`, locked-width `Ext`, `Size`, `Modified`), full-height alternating zebra rows, and instant quick filtering (`Cmd/Ctrl+G` or `/`).
- **Keyboard & Mouse Selection**:
  - `Tab` to switch active pane, `Enter` to open directory/archive/file, `Backspace` for parent directory.
  - `Space` / `Insert` to toggle selection and advance, `Cmd/Ctrl + Click` for multi-select toggle, `Shift + Click` for range selection, and `Cmd/Ctrl + A` to select all visible entries.
  - Right-click context menu synchronized with top menu bar, icon toolbar, and bottom function key bar.
- **Non-Blocking Background File Operations**:
  - `F5` Copy / Extract, `F6` Move (with automatic cross-device copy-verify-remove fallback), `F7` Create Directory, `F2` Rename, `Cmd/Ctrl+M` Regex Multi-Rename with live preview, and `F8` / `Delete` safe OS Trash deletion.
  - Cooperative task cancellation and interactive file conflict resolution (`Overwrite`, `Skip`, `Rename`, `OverwriteAll`, `SkipAll`).
- **Preview Panel vs. External View**:
  - **Preview (`F3` / `Ctrl+Q`)**: Toggleable right-docked preview panel with bounded virtualized text preview (line numbers, truncation guard) and background-decoded image preview (`PNG`, `JPEG`, `GIF`, `WebP`, `BMP`, `ICO`) featuring pointer-anchored scroll zoom (`0.05x–16.0x`), `1:1` pixel toggle, and drag-to-pan.
  - **View (`F4`)**: Open files directly with the operating system's default application.
- **Archive Browsing & Recursive Search**:
  - Read-only browsing and extraction for `.zip` and `.tar.gz` archives (with Zip-Slip traversal protection).
  - Background recursive search (`Cmd/Ctrl+F`) with wildcard/regex matching and jump-to-result.
- **Live Filesystem Watch, Themes, Updater & Typography**:
  - Debounced filesystem watcher (`notify`) for automatic directory refresh.
  - Light and Dark themes with **System Blue** & **Luna Purple** accent colors, persistent workspace preferences (`serde_json`, atomic writes), and macOS `NSAlert`-style modal dialogs.
  - Built-in **GitHub Releases Online Updater** (`Help -> Check for Updates` / `About` dialog) with REST API + redirect fallback, `HTTPS_PROXY`/`HTTP_PROXY` support, optional mirror prefix, and atomic `.part` download.
  - Bundled `SarasaUiSC-Regular` & `SarasaGothicSC-Regular` CJK fonts, `lucide-icons` vector iconography, and macOS HIG squircle runtime & bundle app icon.

---

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Tab` | Switch active pane (Left / Right) |
| `Up` / `Down` / `PageUp` / `PageDown` / `Home` / `End` | Move cursor |
| `Space` / `Insert` | Toggle selection and advance |
| `Cmd/Ctrl + Click` | Toggle item selection |
| `Shift + Click` | Select contiguous range |
| `Cmd/Ctrl + A` | Select all visible items |
| `Enter` | Enter directory / archive, or open file |
| `Backspace` | Navigate to parent directory |
| `F2` | Rename item |
| `F3` / `Ctrl + Q` | Toggle right-side Preview panel |
| `F4` | View file with system default application |
| `F5` | Copy / Extract to opposite pane |
| `F6` | Move to opposite pane |
| `F7` | Create new folder |
| `F8` / `Delete` | Move selected items to OS Trash |
| `Cmd/Ctrl + M` | Regex Multi-Rename tool |
| `Cmd/Ctrl + F` | Recursive search panel |
| `Cmd/Ctrl + G` | Quick filter bar |
| `Cmd/Ctrl + T` / `Cmd/Ctrl + W` | New tab / Close tab |
| `Cmd/Ctrl + R` | Refresh active pane |
| `Esc` | Close active modal / clear focus |

---

## Tech Stack

- **Language & Build**: Pure Rust (`edition = "2024"`) · Cargo
- **UI & Rendering**: `egui 0.36` · `eframe 0.36` · `egui_extras 0.36`
- **Icons & Fonts**: `lucide-icons 1.87` · Embedded `SarasaUiSC-Regular` & `SarasaGothicSC-Regular`
- **Concurrency**: `crossbeam-channel 0.5` (strictly decoupled UI & background I/O workers)
- **Filesystem & OS**: `notify 8` · `trash 5` · `directories 6`
- **Networking**: `ureq 2` (`rustls` + `webpki-roots`)
- **Image, Text & Archives**: `image 0.25` · `regex 1.13` · `zip 9.9` · `flate2 1.1` · `tar 0.4`
- **Persistence**: `serde 1.0` · `serde_json 1.0`

---

## Project Structure

```text
.
├── assets/                     # App icon and embedded Sarasa SC fonts
├── packaging/macos/            # macOS Info.plist bundle metadata
├── scripts/                    # macOS .app packaging script (AppIcon.icns + codesign)
└── src/
    ├── main.rs                 # Native window entry point
    ├── app.rs                  # Top-level eframe::App coordinator & event loop
    ├── state/                  # Pure application, pane, tab, preview, search & persistence state
    ├── io/                     # Background I/O worker, dir, ops, archive, preview, search, watcher
    └── ui/                     # Menu bar, toolbar, sidebar, pane table, preview panel, dialogs & theme
```

---

## Build & Run

### Prerequisites

- Rust toolchain (`1.85+` / `2024` edition; developed and tested with `rustc 1.100.1`)

### Development

```bash
cargo check
cargo test
cargo clippy --all-targets
cargo run --release
```

### Packaging (macOS `.app`)

```bash
bash scripts/package_macos_app.sh
```

This builds the release binary, generates `AppIcon.icns` from `assets/Luna_Commander_Icon.jpeg` using `sips` and `iconutil`, assembles `dist/macos/Luna Commander.app`, and ad-hoc signs the bundle.

### Releases

Prebuilt **macOS (`.app`)** and **Windows (`x86_64`)** archives are built automatically via GitHub Actions (`.github/workflows/release.yml`) on tagged releases (`v*`).

---

## Changelog

### v0.2.6
- **Changed**:
  - **Unified Sidebar Navigation**: Merged `Locations` (`位置`) into `Quick Access` (`快捷导航`), streamlining the sidebar into 3 clean groups (`Quick Access`, `Favorites`, `Quick Launch`) ordered `Home` → `Computer` → `Applications` → `Volumes / Mounts` → `App Data`.
- **Fixed**:
  - **Active Light-Mode Table Zebra Striping (`egui 0.38`)**: Pinned `egui`'s active theme via `ctx.set_theme(...)`, synced `style.visuals` across theme slots in `apply_theme`, and explicitly enforced `faint_bg_color` / `table.stripe_fill` before `TableBuilder` so Windows OS dark/light preference can no longer override alternating row stripes (covered by new regression test `active_light_pane_always_paints_zebra_stripes`).

### v0.2.5
- **Fixed**:
  - **Table Zebra Striping (`egui 0.38`)**: Explicitly set `visuals.table.stripe_fill = Some(p.zebra_bg)` alongside `faint_bg_color` so alternating row stripes render cleanly in both light and dark modes across Windows, macOS, and Linux.
  - **Spurious Vertical Scrollbar on Short Directories**: Accounted for `egui_extras::TableBuilder` internal row padding when sizing filler rows, hid the vertical scrollbar and pinned scroll offset to `0.0` when all rows fit within one screen (preventing top rows from scrolling out of view), while keeping `vscroll(true)` so panes never overflow into the bottom status bar.
  - **Compact & Optically Centered Breadcrumbs**: Switched breadcrumb path segments to compact `12px` proportional text with tighter padding and `11px` `ChevronRight` separators, vertically centered via `text_optical_center_y` and `mesh_bounds.center().y`.
  - **Windows Network Info Parsing**: Forced UTF-8 output (`chcp 65001 >nul && ipconfig /all` with `CREATE_NO_WINDOW`) so localized Chinese Windows labels (`子网掩码`, `默认网关`, `DNS 服务器`) decode cleanly instead of garbling under CP936/GBK, added multi-line IPv4 gateway fallback after IPv6 link-local entries, and broadened DNS server line matching.

### v0.2.4
- **Added**:
  - **Refined File Icons & MS Office Brand Colors**: Added distinct Lucide icons and light/dark-aware brand colors for Word (blue), Excel / spreadsheets (green), PowerPoint / presentations (orange), Access / databases (burgundy), Outlook / mail (sky blue), OneNote (purple), PDF (red), shell scripts (`Terminal`), config files (`Settings`), executables (`AppWindow`), and fonts (`Type`) across all 4 view modes (`Details`, `List`, `Large Icons`, `Cards`).
  - **Windows Native OLE Drag-Out (`DoDragDrop`)**: Implemented pure-Rust Windows COM `IDataObject` / `IDropSource` (`CF_HDROP` UTF-16 `DROPFILES`) so files can be dragged directly out of Luna Commander to Explorer and other Windows apps (supporting both Copy and Move).
- **Fixed**:
  - **Windows Light-Mode Zebra Striping**: Increased contrast between `pane_bg` (`#FFFFFF`) and `zebra_bg` (`#F1F2F6`) / `inactive_pane_bg` (`#F4F5F8`) so alternating row stripes are clearly visible on Windows displays.
  - **Windows Quick Launch App Icons**: Added STA COM initialization (`CoInitializeEx(COINIT_APARTMENTTHREADED)` / `CoUninitialize`), `SHGFI_USEFILEATTRIBUTES` fallback, and proper `hbm_mask` height handling in `extract_app_icon_rgba` to fix intermittent missing icons on worker threads.
  - **Cross-Pane Drag-and-Drop in All View Modes**: Wired `BeginDragCandidate` (`Sense::click_and_drag`) and folder drop-target highlighting into `List`, `Large Icons`, and `Cards` views (previously only available in `Details` mode).

### v0.2.3
- **Added**:
  - **Complete English / Chinese Localization (`i18n`)**: Added zero-dependency `src/ui/i18n.rs` with live language switching in `Configuration → Language` (defaults to `中文 (简体)`). Translated menus, toolbars, function key bar, sidebar sections & system locations, path bar tooltips, search panel, preview panel, About/Tech Stack, update status messages, Preview & Media Settings, Shortcuts Help, Properties, and all file operation dialogs.
  - **Video Thumbnails in Large Icons View**: Added async `load_video_thumbnail` via `ffmpeg` (extracting frame at `1.0s`, falling back to `0.0s`) with custom `ffmpeg` directory support and a corner play badge on video tiles; gracefully falls back to the default video icon when `ffmpeg` is unavailable.
  - **Disk Icon Indicator**: Added a `HardDrive` icon beside the per-pane disk occupancy bar, tinting softly on `≥ 90%` usage and brightening on hover.
- **Changed**:
  - **Large Icons Cover Crop & Larger Tiles**: Increased tile size (`112×114`) and thumbnail box (`content_w × 68`, `max_dimension: 256`), switching from aspect-fit to uniform full-width center-cover crop (`object-fit: cover`, slightly biased upward for portraits) so portrait, 4:3, and 16:9 thumbnails align cleanly with the maximum filename width.
  - **macOS Neutral Light Theme**: Refined light-mode grays to Sequoia/Finder-inspired neutral tones (`#F5F5F7` window background, `#FAFAFC` zebra/inactive panes, `#1D1D1F` / `#6E6E73` text, lighter hairline dividers, solid `#98989F` disabled toolbar foreground, and softer `#E5484D` warning red).
  - **Sidebar Section Headers**: Applied Finder-style subtle semibold weight and extra inter-section spacing (`8px`) while keeping section headers smaller (`11.5px`) than row items (`13.5px`).
- **Fixed**:
  - **English Optical Vertical Centering**: Introduced `text_optical_center_y` using fixed reference glyphs (`"H"` for Latin, `"中"` for CJK) across toolbar buttons, `Preview F3` pill, bottom function key bar, sidebar Quick Launch rows, and Preview Settings tabs so words with and without descenders align cleanly on one baseline with Lucide icons.
  - **Preview Header Filename Truncation**: Right-aligned preview header buttons now reserve space first so long archive/file names truncate cleanly with hover tooltips instead of overlapping controls.
  - **Path Bar Tooltips**: Localized remaining hardcoded English tooltips (`Parent directory`, `Refresh`, `Toggle hidden files`, `Edit path`) and path input placeholder.

### v0.2.2
- **Added**:
  - **Per-Pane View Modes**: Added switcher for `Details`, `List`, `Large Icons`, and `Cards` layouts per pane tab.
  - **Async Lazy Thumbnails**: Loaded image and PDF thumbnails asynchronously on demand in `Large Icons` mode with bounded caching (`256` entries).
- **Changed**:
  - Removed duplicate sidebar bottom action buttons and duplicate toolbar buttons already accessible in the pane headers.

### v0.2.1
- **Changed**:
  - Upgraded toolchain and core UI dependencies to **Rust `1.101` (2024 Edition)**, **`egui` / `eframe` / `egui_extras` `0.38.1`**, **`egui_commonmark` `0.27.0`**, **`lucide-icons` `1.96.0`**, and **`trash` `5.4.2`**, and updated the About dialog tech stack table.

### v0.2.0
- **Added**:
  - **PDF Preview**: Native `CoreGraphics` rendering on macOS with cross-platform `pdftoppm` fallback and dedicated PDF tab in Preview & Media Settings.
  - **Archive Preview & 7z Support**: Multi-level browsing, drag-to-extract, and context-menu extraction for `.zip`, `.tar.gz`, `.tgz`, and `.7z` (via system `bsdtar`/`tar`), plus an Archive settings tab.
  - **HEIC & Broad Image Format Support**: Added `HEIC` preview and expanded common image formats (`tga`, `pnm`, `hdr`, macOS `sips`).
  - **Detached Preview Window**: Added pop-out button to open previews in an independent resizable window.
- **Changed**:
  - Refined compact connected folder-tab contour, macOS neutral palette, optical glyph centering, emphasized `预览 F3` button, and single-line image preview toolbar.
  - Improved resize responsiveness (`sync_window_size`, `Galley` reuse) and enabled native Metal (macOS) / DirectX 12 & Vulkan (Windows) rendering backends.
- **Fixed**:
  - Replaced dev-only `tempfile::TempDir` with RAII `PdfStageTempDir` in non-macOS PDF fallback to fix Windows release builds.

### v0.1.15
- **Added**:
  - **Native Application Icons in Quick Launch (`应用直达`)**: Extracts real OS icons asynchronously in the background worker (`NSWorkspace::iconForFile:` → `NSBitmapImageRep` PNG on **macOS**; `SHGetFileInfoW` / `GetIconInfo` / `GetDIBits` with legacy mask alpha fallback & handle cleanup on **Windows**), caches `egui::TextureHandle` entries in `SidebarState`, and gracefully falls back to `Icon::Rocket` while loading or on unsupported platforms.
  - **Left Navigation Tabs in Preview & Media Settings**: Redesigned `ActiveModal::PreviewSettings` with a fixed-width left tab sidebar (`图片与 EXIF`, `Markdown`, `音频与封面`, `视频预览`) featuring Lucide icons, green/muted module-enabled status dots, and a fixed-height right content panel with zero hover/tab jitter.
- **Fixed**:
  - Optically centered icons and labels vertically using `mesh_bounds.center().y` in both the Preview & Media Settings left navigation tabs and Quick Launch native-icon rows.

### v0.1.14
- **Added**:
  - **Directory History Back/Forward & Hotlist**: Per-tab `forward_history` stack with path-bar Back/Forward buttons (`Alt+Left` / `Alt+Right`) and `Cmd/Ctrl+D` Hotlist modal combining favorites, quick-access locations, and recent history (with one-click add-to-favorites).
  - **Async Folder Size Calculation & Properties Modal**: Recursive `compute_dir_size` / `compute_entry_properties` with cooperative cancellation, Unix permission formatting, symlink target display, context-menu folder size fill-in (with automatic re-sorting when sorted by `Size`), and `Alt+Enter` Properties modal.
  - **Archive Creation (`Alt+F5`)**: Background `.zip` and `.tar.gz` creation via `create_archive` with atomic `.part` writes, cooperative cancellation, progress reporting, and self-containment/empty-source guards.
  - **Open Terminal in Current Directory (`F9`)**: Cross-platform `open_terminal_in_dir` supporting macOS `Terminal`, Windows `wt.exe`/`cmd.exe`, and common Linux terminal emulators.
  - **Create Empty File (`Shift+F4`)**: Atomic `create_new` modal dialog refusing overwrite of existing files or invalid names.
  - **Permanent Delete (`Shift+Delete`)**: Explicit warning-red confirmation modal (`ConfirmPermanentDelete`, **never** triggered by pressing `Enter`) bypassing Trash with cooperative cancellation; standard `F8`/`Delete` continues defaulting safely to OS Trash.
  - **File Clipboard Copy/Cut/Paste (`Cmd/Ctrl+C/X/V`)**: Internal `FileClipboardState` with native macOS `NSPasteboard` file URL sync (`autoreleasepool` + `isKindOfClass:` + `changeCount` generation guard so stale internal cuts never fire after external text copies), refreshing all affected source parent dirs on Move.
  - **Multi-line DNS Display**: Left sidebar Network Info card now splits multiple DNS servers onto separate right-aligned rows.
  - Synced `ShortcutsHelp` modal table with all new shortcuts.
- **Fixed**:
  - Prevented `Enter` from confirming permanent deletion in `ConfirmPermanentDelete`.
  - Pressing `Esc` to close the `Properties` modal now cancels in-flight recursive directory scans.
  - Guarded `HistoryBack`/`HistoryForward` on `TabLockMode::Locked` tabs so navigating opens a new tab without corrupting the locked tab's history stack or leaving `skip_history_push` set.

### v0.1.13
- **Added**:
  - Cross-platform `DiskSpaceInfo` (`total_bytes`, `used_bytes`, `available_bytes`, `usage_ratio()`) queried asynchronously on the background I/O worker (`statvfs` on Unix/macOS, `GetDiskFreeSpaceExW` on Windows) for both directory reads and archive browsing.
  - Sleek horizontal disk occupancy progress bar directly beneath each pane's path bar: no inline numbers by default, theme accent coloring with amber/red high-usage thresholds (`80%` / `90%`), and instant pointer-anchored hover tooltip showing **总容量**, **已用容量（含百分比）**, and **剩余容量** (with `TB` unit formatting support).
  - External OS file **Drag-In** (`hovered_files` / `dropped_files` via `egui 0.36` `DroppedFileHandle`) into either file pane with live border/badge highlight and the existing `ConfirmDropTransfer` modal (**复制** default, **移动**, **取消**).
  - Native **macOS Drag-Out** (`NSDraggingSession` via `objc2` + `raw-window-handle`) when dragging selected files/folders past the window edge to Finder, Desktop, or other apps, with native file icons, `Copy | Move` operation support, and automatic source pane refresh on Move.
  - Warning-red danger styling for the bottom `F8 删除` button in both Dark and Light themes to prevent accidental deletion.
- **Fixed**:
  - Fixed bottom status/toast bar (`status_message`, `Dismiss`, `新版本已就绪`, `Preview (F3)`) being clipped by both the bottom `function_key_bar` and overflowing dual-pane borders by moving status/task bars into nested `egui::Panel::bottom` panels inside `CentralPanel` and reserving exact footer/separator height in `render_pane`.
  - Fixed file window vertical jitter when hovering/leaving the `F8 删除` button by locking `function_key_bar` row height (`26px`), disabling widget expansion across all states, and using uniform `1.0px` strokes.

### v0.1.12
- **Added**:
  - Unified **Stage-and-Apply** online & silent update pipeline (`src/io/updater.rs`): manual update checks (`About` / `Check for Updates`) and startup silent checks now share the same background download, Zip-Slip validation, native macOS `ditto -x -k` extraction, quarantine clearance (`xattr -cr`), `codesign` verification/ad-hoc fallback, and staged payload preparation.
  - One-click **立即更新并重启** (Install & Restart) and **后台暂存（退出自动更新）** (Stage in Background) actions in the About/Update modal, plus a right-aligned **新版本 vX.Y.Z · 重启更新** badge button in the top icon toolbar when a staged update is ready.
  - Install-target permission & translocation detection (`InstallTarget`): supports native macOS `osascript` administrator elevation and Windows PowerShell `-Verb RunAs` UAC elevation when installed in protected directories (`/Applications`, `C:\Program Files`), and displays guidance when running under macOS `AppTranslocation`.
  - Persistent `update_mirror` storage in `state.json` (`PersistedAppState::update_mirror`) so startup silent updates automatically honor configured mirror prefixes.
- **Fixed**:
  - Fixed a POSIX `/bin/sh` syntax error (`; ;`) in `apply_staged_update` when `relaunch = false` (`on_exit()`), replacing inline shell commands with standalone detached `apply_update.sh` (`process_group(0)`, atomic `.update_bak` backup/rollback, and `last_update.log`) and `apply_update.ps1` (`CREATE_NO_WINDOW` with retry/rollback) scripts.
  - Fixed `status_bar_height` collapsing to `0.0` when `status_message` was empty, which previously clipped the bottom ready-to-update banner behind the dual file panes.
  - Prevented opening `Check for Updates` from overwriting an already-staged `ReadyToInstall` update back to manual `.zip` download mode.

### v0.1.11
- **Added**:
  - Modularized built-in preview & media architecture (`src/io/preview/`):
    - **Markdown Rendering (`egui_commonmark`)**: Rich CommonMark/GFM preview for `.md` / `.markdown` files with a toolbar `Raw` toggle to switch between rendered view and line-numbered source view, plus UTF-8 multi-byte character boundary-safe truncation.
    - **Enhanced Image Viewer & EXIF (`kamadak-exif`)**: Extracts camera make/model, lens, focal length, aperture, shutter speed, ISO, and capture date; auto-rotates images according to EXIF `Orientation`; plays animated GIF and WebP frames via scheduled `request_repaint_after`; supports previous/next image navigation in the active directory and a full-window Lightbox overlay (`Esc` to close, `Left`/`Right` to switch, `Space` to pause/resume animation).
    - **Audio Metadata & Cover Art (`lofty`)**: Extracts format, title, artist, album, track, year, genre, millisecond-accurate duration, bitrate, sample rate, channels, bit depth, and embedded front cover art across MP3, FLAC, WAV, OGG, Opus, M4A, AAC, AIFF, WavPack, APE, and Musepack.
    - **Video Metadata & Fast Playback Preview (`ffprobe` / `ffmpeg`)**: Extracts container, display resolution (accounting for portrait rotation tags), duration, bitrate, video/audio codecs, and frame rate; captures poster thumbnails and supports low-overhead silent streaming playback with play/pause, timeline seeking, one-click system player launch, MPEG-TS vs TypeScript `.ts` header disambiguation, and graceful fallback when `ffmpeg` is not installed.
  - **Preview & Media Settings Modal** (`选项 (Configuration)` → `预览与媒体模块设置...`, quick module toggle submenu, and Preview panel header button) with full persistence in `state.json` (`PreviewSettings`), including custom `ffmpeg` directory configuration and live tool detection.
- **Fixed**:
  - Fixed left navigation sidebar vertical height overflow that clipped bottom utility links (`快捷键速查` / `关于`) and caused the sidebar separator/resize line to extend across the bottom `F3 预览` function bar button.
  - Fixed horizontal/vertical hover jitter in the Preview & Media Settings modal by locking option pill stroke geometry across inactive/hovered/selected states and stabilizing scroll content width.

### v0.1.10
- **Added**:
  - Drag-and-drop folders onto the left sidebar **个人收藏** (Favorites) section to pin them, with right-click `"从个人收藏移除"` and persistence (`PersistedAppState::favorites`).
  - New **应用直达** (Quick Launch) sidebar section supporting dragging executables or macOS `.app` bundles as shortcut links (without copying/moving files), single-click launching, right-click removal, and persistence (`PersistedAppState::quick_apps`).
  - **网络信息** (Network Info) card above the bottom theme divider in the left sidebar showing local IPv4 address, subnet mask, default gateway, and DNS servers (queried asynchronously on the background worker across macOS, Windows, and Linux, with manual refresh).
  - Slow-click inline rename on already-selected filenames in the file list (`380ms` double-click guard), auto-selecting only the filename stem while keeping the extension unselected.
- **Changed**:
  - Set `item_spacing.y = 0.0` inside the file table to eliminate vertical hover dead zones between adjacent rows.
  - Changed the `..` parent-directory row from single-click to double-click activation, matching standard folder opening behavior.
  - Renamed the compiled binary target to `Luna-Commander` (`[[bin]]` in `Cargo.toml`, `package_macos_app.sh`, `Info.plist`, and `.github/workflows/release.yml`) and initialized macOS `NSProcessInfo` / `NSBundle` display name at startup so unbundled `cargo run` launches show `Luna-Commander` in the Dock instead of `tc-egui`.

### v0.1.9
- **Added**:
  - Mouse drag-and-drop for single or multiple selected files/folders onto the opposite pane or any target folder row, with drop-target highlights, a multi-item gathering animation into a stacked cursor preview, and a release modal (`ActiveModal::ConfirmDropTransfer`) to choose **Copy**, **Move**, or **Cancel**.
  - Total visible file size next to the item count in each pane's status footer, plus right-aligned available disk space (`磁盘可用: ...`) queried asynchronously in the background worker (`statvfs` on Unix, `GetDiskFreeSpaceExW` on Windows).
  - Pinned `..` parent-directory entry at the top of the file list (unaffected by sorting or quick filter) with single-click navigation back to the parent directory.
- **Changed**:
  - `TabState::visible_stats()` excludes the `..` parent entry from item count and size totals.

### v0.1.8
- **Added**:
  - Multi-resolution Windows application icon (`packaging/windows/AppIcon.ico`, 16px–256px) generated from `assets/Luna_Commander_Icon.jpeg` with anti-aliased rounded corners.
  - Windows resource embedding via `build.rs` and `winresource` (`[target.'cfg(windows)'.build-dependencies]`), embedding the app icon and `Luna Commander` product metadata into `Luna-Commander.exe`.
- **Changed**:
  - Configured `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` in `src/main.rs` so Windows release builds launch directly as a GUI application without opening a background console window.

### v0.1.7
- **Added**:
  - Automatic silent background update pipeline (`auto_silent_update`, enabled by default) with startup release check, background ZIP download, safe ZIP extraction (`zip-slip` protection), staged app bundle / executable replacement script on macOS & Windows, and status toast / modal prompt (`立即重启应用` / `稍后`).
  - `自动检查并静默下载更新` toggle in the `选项` (Options) menu and workspace persistence (`Preferences::auto_silent_update`).
  - Customized macOS system Application Menu (`Luna Commander`) replacing `winit`'s default `tc-egui` English menu with Chinese items: `关于 Luna Commander`, `检查更新...`, `隐藏 Luna Commander` (`Cmd+H`), `隐藏其他应用` (`Cmd+Opt+H`), `全部显示`, and `退出 Luna Commander` (`Cmd+Q`).
- **Changed**:
  - Update check modal (`ActiveModal::UpdateStatus`) now supports `SilentDownloading`, `ReadyToRestart`, and one-click restart-to-apply states in addition to manual download fallback.
- **Removed**:
  - Default `winit` English `tc-egui` macOS application menu items (`About tc-egui`, `Hide tc-egui`, `Quit tc-egui`, etc.).

### v0.1.6
- **Added**:
  - Locked-width `Ext` (extension) column between `Name` and `Size` with sorting support (`SortColumn::Extension`).
  - Total Commander–style tab locking (`Locked` & `LockedAllowChange`) via tab context menu, left-side lock icon, and persistence.
  - macOS `NSAlert`-style modal dialogs (`show_macos_modal`) with backdrop scrim (`Order::Middle` / `Order::Foreground`), semantic icon badges, and full Chinese localization.
  - Standard thin-bordered tables in `About` and `Shortcuts Help` modals with top-right `X` close buttons.
  - macOS HIG squircle runtime Dock/taskbar icon (`ViewportBuilder::with_icon`) and `AppIcon.icns` masking in `package_macos_app.sh`.
- **Changed**:
  - Top menu bar spacing, `6px` rounded pill highlight, and horizontal padding.
  - Toolbar icon/label vertical centering using glyph `mesh_bounds` alignment.
  - Pane breadcrumb bar separated from left action buttons inside a `24px` rounded container with hover frame highlights.
  - Bottom function key bar (`F3`–`F8`) margins & spacing, sidebar utility button hover highlights, and sidebar scrollbar right-edge alignment.
  - Search panel spacing, `Esc` closing across all focus states, and full-path hover tooltip on the maximized `Name` column.
- **Removed**:
  - Redundant `Path` column and duplicate elided-name tooltip in the search results table.
  - Basic features summary block and bottom-right close buttons in `About` and `Shortcuts Help` modals (replaced by top-right `X` close button).
