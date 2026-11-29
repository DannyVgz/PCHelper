# PCHelper

A lightweight, offline-first, cross-platform (**Windows 10/11** & **macOS**) desktop system-monitor widget built in **Rust** with **Slint**.

PCHelper sits on your desktop as a compact, draggable `360 x 220 px` card (or minimizes to a `260 x 34 px` top-docked bar) and only redraws when stats or animations change—keeping idle CPU and RAM usage low.

---

## Features

### 8 Carousel Pages
Navigate with `<` / `>`, click any icon in the footer (active icons enlarge), or enable auto-rotation:

1. **Storage:** Lists all recognized drives with used/total capacity, low-space amber alert below a configurable threshold, live disk read/write rates, and an **accordion file browser** (click any drive to inspect its top-level folders and files).
2. **System Performance:** Two-sample CPU usage (`sysinfo::MINIMUM_CPU_UPDATE_INTERVAL`), per-core bar graph, RAM usage, best-effort GPU VRAM & temperature, widget UI FPS + monitor refresh rate (`Hz`), and toggleable **Top 5 CPU / Top 5 RAM** processes.
3. **App Usage:** Tracks active foreground application time at 1-second resolution in a local SQLite database (`app_usage.db`), showing **Today** and **This Week** totals while automatically pausing on idle or screen lock.
4. **Network:** Live download/upload speeds with a 16-sample throughput graph, plus an optional ICMP ping to a user-configured host (**off by default**—the only feature that uses the network).
5. **Device Status:** System uptime, last boot time, and battery percentage/health/time remaining (battery section hides automatically on desktops without a battery).
6. **System Info:** Displays hardware/laptop model, OS version, CPU name, core/thread count & frequency, total RAM, GPU adapter & dedicated VRAM, and architecture/hostname.
7. **Notifications:** Displays a live **badge counter** (on both the footer bell icon and page header) and recent Windows toast notifications.
8. **Music:** Tracks active OS media playback sessions (Spotify, Chrome, Edge, Firefox, VLC, local `.mp4`/media players), lets you **select a source**, and provides **Previous / Play-Pause / Next** controls.

### Window, Themes & Controls
- **Top-Right Controls:** Minimize to top bar (`_`), Settings (`⚙`), and Exit (`✕`).
- **Top-Docked Compact Bar:** Clicking Minimize docks a `260 x 34 px` summary pill to the top of your screen. Slide it left/right along the top edge, or **pull downward (`75 px`)** to pop the full widget back out.
- **Themes & Opacity:** Choose between **Translucent Dark** (with adjustable card opacity) or 5 solid color presets (**Solid Slate**, **Solid Obsidian**, **Solid Midnight**, **Solid Forest**, **Solid Burgundy**).
- **Always-on-Top & Click-Through:** Toggleable in Settings. Click-through engages once Settings is closed so you are never locked out; left-click the tray icon (or right-click **Tray → Settings**) to disable it.
- **System Tray / Menu Bar:** Left-click to show/focus (and exit click-through); right-click for **Show/Hide**, **Settings**, and **Quit**.

---

## Setup & Installation

### Windows 10 / 11

#### Prerequisites
1. **Visual Studio 2022 / Build Tools** with the **Desktop development with C++** workload (MSVC v143 + Windows 10/11 SDK):
   ```powershell
   winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
   ```
2. **Rust (stable)** (`x86_64-pc-windows-msvc`):
   ```powershell
   winget install Rustlang.Rustup
   ```
   Open a new terminal after installing and verify with `rustc --version` and `cargo --version`.

#### Build & Run
```powershell
git clone <your-repo-url>
cd PCHelper
cargo run --release
```
- **Release mode (`cargo run --release`)** is recommended for daily use: it enables full compiler optimizations and hides the background console window.
- For development/testing on Windows, you can also use the included scripts:
  - `run.bat` — builds the debug binary and launches it
  - `stop.bat` — stops any running `pchelper.exe`

### macOS

#### Prerequisites
1. **Xcode Command Line Tools:**
   ```bash
   xcode-select --install
   ```
2. **Rust (stable):**
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```

#### Build & Run
```bash
git clone <your-repo-url>
cd PCHelper
cargo run --release
```

---

## How to Use

1. **Move & Position:** Drag anywhere on the card background to position the widget; your coordinates are remembered across launches.
2. **Browse Pages:** Use the `<` / `>` buttons or click any page icon in the bottom bar. Hovering over the card pauses auto-rotation (when **Pause on hover** is enabled).
3. **Minimize to Top Bar:** Click `_` in the top-right to dock a minimal live pill at the top of your screen. Slide horizontally along the top edge, or drag **downward** to expand back to full size.
4. **Customize Settings:** Click the gear icon (`⚙`) or use **Tray → Settings** to:
   - Toggle **Auto-rotate carousel** and adjust rotation interval / hover pause.
   - Choose a **Theme** (translucent or solid) and card opacity.
   - Enable/disable and reorder which pages appear in the carousel.
   - Configure **Low disk alert %**, **Refresh rate**, **Idle stop** timeout, **Always on top**, **Click-through**, and **Network ping**.
   - Toggle **Start with OS** to launch automatically on login (recommended: enable while running the `--release` build so startup points to `target\release\pchelper.exe`).
5. **Config & Data Locations:** Settings are saved as `settings.json` in your OS config directory and app-usage history as `app_usage.db` in your OS local data directory (via `directories`).

---

## Architecture

- `src/monitor/` — UI-independent data layer exposing plain Rust structs and collectors (`storage.rs`, `performance.rs`, `app_usage.rs`, `network.rs`, `device.rs`, `system_info.rs`, `notifications.rs`, `music.rs`).
- `src/platform/` — OS-specific integrations isolated behind `#[cfg(target_os = "...")]` (`windows.rs`, `macos.rs`).
- `src/settings.rs` — JSON configuration persistence and page ordering.
- `src/ui/` — Declarative Slint UI (`*.slint`).
- `src/main.rs` — Background collector threads pushing snapshots to the UI only when data changes via `slint::invoke_from_event_loop`.

Run unit tests with:
```powershell
cargo test
```

---

## Known Limitations

- **macOS build/runtime untested:** Developed and verified on Windows 10/11; `src/platform/macos.rs` is written against standard macOS APIs (`NSWorkspace`, `CoreGraphics`, `/sbin/ping`, `LaunchAgents` plist) but has not been compiled or runtime-tested on a Mac.
- **macOS feature gaps:** `gpu_summary()`, `gpu_adapter_info()`, `is_screen_locked()`, `read_notifications()`, and `list_media_sessions()` return safe fallbacks on macOS.
- **Windows notifications:** Reads `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db` in read-only mode; if Windows holds an exclusive lock or the file is absent, a status note is shown instead.
- **SMART drive health:** Reliable cross-platform SMART reads require elevated privileges and vendor/OS-specific IOCTLs; left as `TODO(SMART)` in `src/monitor/storage.rs` rather than faking values.
- **Temperatures on Windows:** `sysinfo::Components` often does not expose CPU/motherboard temperatures without elevated WMI/driver access; shown only when reported by the OS.
- **Click-through mode:** Mouse events pass through the widget when enabled; use the **tray icon** (left-click or right-click → **Settings**) to restore interaction.

---

## License & Attribution

UI powered by **Slint** (<https://slint.dev>) under the Slint Royalty-Free License.
