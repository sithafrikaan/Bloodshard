# BloodShard — Design Document & Roadmap

> **A gamer-first floating glass desktop shell for Windows 11 — built with a Blood `v0.0.23` core (`BS_ABI_VERSION = 4`) and a thin native Rust (`windows` 0.58) WinRT Composition + Direct2D host.**
> Zero Electron. Zero game injection. True hardware Windows 11 frosted backdrop blur, 180 Hz+ DWM VBlank spring pacing, edge-to-edge full-height maximized windows under the glass bar, and default Windows taskbar replacement backed by a 152 KB crash-safe watchdog (`--try` for side-by-side preview, `--restore` & `scripts/restore-taskbar.ps1` failsafes).

---

## Current Status & Verified Metrics (`v1.2.0`)

| Dimension | Verified `v1.2.0` Result | Target / Budget |
|---|---|---|
| **Shipped Binaries (`dist/`)** | `bloodshard.exe` (**1,492 KB**), `bloodshard_core.dll` (**563.5 KB**), `bloodshard_watchdog.exe` (**152 KB**) | Watchdog `< 1 MB` |
| **Test & Lint Suite** | `blood check` OK, **55/55** Blood tests, **47/47** Rust unit tests (**102 total**), **0 compiler warnings** | 100% green |
| **Working Set RAM** | **~30–33 MB** dual-monitor with live 26 px Gaussian frosted blur (Setup wizard drops to 0 KB on close); Watchdog **~4.9 MB** | `< 40 MB` / `< 50 MB` |
| **Idle CPU / Animation Cadence** | **0.00%** at rest (`Condvar`-parked); **179.6 Hz** (`5.57 ms/frame`) DWM VBlank interactive springs | `< 1%` idle / native Hz |
| **Edge-to-Edge Full-Height Work Area** | Both monitors expand to **100% full height** (`2560×1440` + `1440×2560`) under the floating glass bar while preserving docked side panels & zero Windows taskbar peek | Full-height maximized apps |
| **Watchdog Hard-Kill Recovery** | Automatic restore of `Shell_TrayWnd`, `Shell_SecondaryTrayWnd`, `EnableWindow(true)`, AND exact original `ABM_SETSTATE` + work areas after `Stop-Process -Force` | Instant guaranteed restore |
| **Anti-Cheat Safety** | Zero DLL injection, zero DX/Vulkan hooks, zero admin elevation, zero polling in fullscreen games | 100% anti-cheat safe |

---

## 1. Vision & Identity

**BloodShard** takes the clean, modern desktop feel of floating wallpaper-tinted glass islands and a central dynamic pill (inspired by [fursonek/smooth](https://github.com/fursonek/smooth)) and re-imagines it **gamer-first**:

- **Built for gaming rigs first:** Fullscreen-safe auto-hide, zero DLL injection (100% anti-cheat safe), live GPU/CPU/temp/network telemetry with thermal-breathing glow, 1-click Headset ↔ Speakers WASAPI audio switching, per-app volume mixer, live Mic-Mute & Solo Comms controls, unified 4-layer Search Anything launcher (Steam/Epic/GOG/Xbox/UWP/Apps/Windows/Settings/Files + instant calculator + `>top`/`>kill` offenders), and OLE drag-and-drop screenshot snips.
- **Native & featherweight:** Compact native Rust + Blood binaries drawing directly through Windows' own compositor (`DirectComposition` / `Direct2D` / `D3D11`). Verified at **6.63 MB RAM** and **0.000% idle CPU** at rest with **0 FPS impact** when a game is focused.
- **AI-aware without clutter:** Keeps a clean, optional **AI Plan Limits** ring (for Claude Code, Codex, T3 Code, or any local JSON/HTTPS feed) tucked neatly on the bar with an **in-app frosted-glass popover** on click — invisible if you disable it, handy when you want it.
- **Taskbar safety as a hard invariant:** Starting in `v0.04`, default launch cleanly replaces the Windows taskbar across all monitors (`Shell_TrayWnd` + `Shell_SecondaryTrayWnd`) while spawning the dedicated **119 KB `bloodshard_watchdog.exe`** that guarantees your Windows taskbar returns automatically within **~35 ms** on exit, panic, crash, or Task Manager hard-kill. Safe side-by-side preview remains one flag away (`--try`), backed by `bloodshard --restore` and `scripts/restore-taskbar.ps1`.

---

## 2. Target Machine & Toolchain (`JH-Main`)

Verified on **25 Dec 2026**:
- **OS:** Windows 11 x64 (`10.0.22631`), multi-monitor (`2560×1440` primary + `1440×2560` portrait secondary)
- **Blood Core Toolchain:** `anomalyco/blood` **v0.0.23** (`%USERPROFILE%\.blood\bin\blood.exe`) + **LLVM/Clang 23.1.7** (`clang.exe` + `lld-link.exe` via Scoop) compiling directly to native Windows x64 `bloodshard_core.dll` via `--emit cdylib`.
- **Windows Host Toolchain:** **Rust** (`cargo`/`rustc` with Microsoft's official `windows` 0.58 crate) + Visual Studio 2019 C++ Build Tools + Windows 10/11 SDK.

---

## 3. Architecture — Hybrid Blood Core + Thin Rust Windows Host

Rather than hand-wrapping 90+ Windows COM/WinRT interfaces directly inside pre-alpha Blood `0.x`, BloodShard uses a clean two-layer architecture where **Blood owns all product logic, animation physics, layout, search ranking, and state**, and a **thin native Rust Windows host** handles OS/COM/WinRT plumbing:

```
┌─────────────────────────────────────────────────────────────────────┐
│  bloodshard_core  (Blood v0.0.23 -> bloodshard_core.dll, 441.5 KB)  │
│  ─────────────────────────────────────────────────────────────────  │
│  • motion      — Interruptible spring physics (hover, pill, morph)  │
│  • shapes      — Wallpaper palette tinting, accents, thermal ramps  │
│  • layout      — Stationary non-reflow shard geometry & hit-testing │
│  • edit_mode   — Magnetic snap guides, shard fusing & detaching     │
│  • launcher    — Sub-ms fuzzy search, frecency, calc, color swatch  │
│  • shell_state — Bar shards, Pill events, audio-reactive, sparkline │
│  • config      — Full v3 config model & TOML parse/serialize/reset  │
│  • abi         — 80 `@export` C ABI fns (`BS_ABI_VERSION = 3`)      │
│  • tests       — 41 unit tests (40 pure VM + native ABI roundtrip)  │
└───────────────────────────────┬─────────────────────────────────────┘
                                │ Flat C ABI (`abi/bloodshard_abi.h`, v3)
                                │ 29 `@repr(C)` structs, zero hidden pointers
┌───────────────────────────────▼─────────────────────────────────────┐
│  bloodshard_win  (Thin Native Rust Host — `windows` 0.58, 775 KB)   │
│  ─────────────────────────────────────────────────────────────────  │
│  • Shared `GraphicsCore` (D3D11 + Direct2D + DirectWrite + DComp)   │
│  • Multi-display `EnumDisplayMonitors`, per-monitor DPI & `rcWork`  │
│  • Fixed-canvas 120fps Search overlay + 6-tab Customization Studio  │
│  • Zero-injection game/fullscreen detector & hotkey suppression     │
│  • 4-layer indexer (AppsFolder/Registry/Settings/Everything/Games)  │
│  • WASAPI Sound Suite (device swap, per-app mixer, mic, peak meter) │
│  • Casual 3s ICMP ping + `GetIfTable2` throughput + Agent Bridge    │
│  • WIC PNG snip stash + native OLE `DoDragDrop` (`CF_HDROP`)        │
│  • `TaskbarGuard` + 119 KB crash-safe `bloodshard_watchdog.exe`     │
└─────────────────────────────────────────────────────────────────────┘
```

### Why this split works so well
1. **Blood shines where it's strongest:** Pure state machines, spring physics, stationary layout math, edit-mode magnetic snapping, fuzzy search ranking, instant math/unit evaluation, and deterministic unit testing without needing Windows mocks.
2. **Windows APIs stay maintainable:** COM/WinRT/OLE (`DirectComposition`, `WASAPI`, `CPolicyConfigClient`, `SMTC`, `DWM`, `WIC`, `DoDragDrop`) are cleanly handled via Microsoft's official `windows` Rust crate with zero external bloat.
3. **Anti-cheat safe by design:** BloodShard **never** injects DLLs into other processes, never hooks DirectX/Vulkan in games, suppresses global Search hotkeys whenever a game is focused, and sleeps completely when a fullscreen game has focus.

---

## 4. Visual Design & UX Language

- **Floating Glass Shards (Islands):** Crisp rounded wallpaper-tinted glass islands (Search Trigger, App Dock, Central Dynamic Pill, Rig Telemetry + Network, Optional AI Limits Ring) in both **Dark** (default) and **Light** themes, with Blood-crimson active/alert accents (or custom Studio swatches / wallpaper accent).
- **Stationary Tactile Spring Motion:** Hovering a shard or dock icon never pushes neighboring shards horizontally (`dx == 0`, `dw == 0`) — feedback is pure vertical spring lift, subtle click depression, in-place icon scale, and elevated glass rim glow across **Snappy**, **Smooth**, **Calm**, or custom stiffness/damping curves (respecting Windows' "Turn off animations" setting).
- **The Dynamic Central Pill:**
  - **At rest:** Compact status strip (clock, live audio-reactive 5-bar waveform & rim glow, live media status, Mic-Mute badge).
  - **Live events:** Smoothly expands for Coding Agent / Build notifications (`scripts/notify-pill.ps1`), 8-second Screenshot Fly-Ins (draggable straight into Discord/Explorer via OLE `DoDragDrop`), and audio switcher toasts.
  - **Clicked:** Morphs smoothly into the **Gamer Sound Suite & Home Panel** (1-click Headset ↔ Speakers switcher, per-app volume sliders, Mic-Mute, Solo Comms, media controls, Quick Profiles, Customize Studio, Edit Layout).
- **Fullscreen-First Discipline:** Detects exclusive fullscreen, borderless fullscreen, and active game windows without injection — immediately hiding the bar, suppressing Search hotkeys, and pausing background polling so games keep 100% of frame pacing and GPU headroom.

---

## 5. Milestone Plan

### `v0.01` — First Playable Glass Bar (`--try` Mode Only) ✅ *Delivered*
*Goal: Get BloodShard running live on `JH-Main` right beside the existing Windows taskbar with Smooth's signature look and zero risk to Windows.*

- [x] **Hybrid project scaffold** (`bloodshard_core` in Blood v0.0.23 + thin Rust DirectComposition host) compiling cleanly to `dist/bloodshard.exe` + `dist/bloodshard_core.dll`.
- [x] **`--try` mode:** Floats cleanly above the Windows taskbar; touches zero system settings, takes zero global hotkeys unless opted in.
- [x] **Wallpaper-tinted frosted glass bar** (Dark & Light themes) with interruptible Blood spring animations.
- [x] **4 starter glass shards:** App Dock, Central Dynamic Pill, Rig Telemetry (CPU/RAM/NVIDIA GPU temp), and optional AI Limits Ring.
- [x] **`%LOCALAPPDATA%\BloodShard\config.toml`** hot-reload config, plus `--quit` and `--version`.

---

### `v0.02` — Multi-Display, "Search Anything" Launcher & Live Customization Studio ✅ *Delivered*
*Goal: Turn BloodShard into an everyday desktop companion across multi-monitor setups with side-panel awareness, a sub-millisecond Blood-powered glass launcher that never interrupts games, and a full live-preview Customization Studio.*

- [x] **Multi-Display & Side-Panel Awareness:**
  - Full `EnumDisplayMonitors` support with **Primary**, **Specific Monitor**, and **All Monitors** modes at native per-monitor DPI.
  - Strict **`rcWork` work-area placement** with configurable edge margin and horizontal offset so docked left/right side panels and taskbars are never overlapped.
- [x] **Gorgeous "Search Anything" Glass Launcher:**
  - Floating frosted-glass search overlay powered by `launcher.blood` fuzzy search & ranking with highlighted character matches (`title_match_mask`) and category filter chips (`All`, `Games`, `Apps`, `Windows`, `Commands`).
  - Local discovery across **Steam**, **Epic Games**, **GOG / Xbox / Start Menu apps**, **live open windows**, and **built-in BloodShard commands** + quick web triggers (`yt `, `gh `, `g `).
  - Pure-Blood **instant calculator & unit converter** hero card (arithmetic `+ - * / ^ ( )`, `fps ↔ ms`, `gb ↔ mb`, `c ↔ f`, hex ↔ dec, `% of`).
  - **Zero-injection Game-Focus & Fullscreen Hotkey Suppression:** Configurable Search hotkey (`Alt+Space` default, `Ctrl+Space`, `Win+Space`, or Disabled) gated by `game_detect.rs` → `bs_should_suppress_hotkey()`.
  - Dedicated **Search** glass trigger shard (`BS_SHARD_SEARCH`) on the bar.
- [x] **Live Customization Studio:**
  - Native DirectComposition frosted-glass Settings window with instant live preview on all active bars and automatic `config.toml` persistence across **Glass & Theme**, **Displays & Layout**, **Motion**, **Shards**, and **Launcher**.

---

### `v0.03` — Gamer Sound Suite, Supercharged Search, Interactive Edit Mode & Living Pill ✅ *Delivered*
*Goal: Deliver Windows-class dock pinning, 4-layer native Search with morph animation & process offenders, full WASAPI gamer audio control, drag/snap/detach/fuse Edit Mode with Named Profiles, thermal-breathing & casual network telemetry, and the Living Pill bridge.*

- [x] **Windows-Style App Dock Pinning:**
  - Ordered persistent `pinned_dock` merged with live open windows, right-click context menu (**Pin/Unpin**, **Move Left/Right**, **Launch New Instance**, **Close Window**), and drag-and-drop `.exe`/`.lnk` pinning (`WM_DROPFILES`).
- [x] **4-Layer Supercharged Search Anything + Morph-out-of-Icon:**
  - **Layer 1:** `shell:AppsFolder` (UWP / Microsoft Store apps), Registry `App Paths`, and curated Windows Settings (`ms-settings:*`).
  - **Layer 2:** Lightweight Windows Search `SystemIndex` file queries (cached/throttled, graceful fallback).
  - **Layer 3:** Automatic Voidtools `Everything` IPC detection (`WM_COPYDATA`) for instant `<2ms` file results when running.
  - **Layer 4:** Steam/Epic/GOG/Xbox games, Start Menu shortcuts, open windows, Blood **frecency ranking**, and quick commands (`>top`, `>kill`, `audio`, `vol`, `mute`, `profile`, `edit mode`).
  - Empty-query **Start-Menu Pinned Grid**, **`>top`/`>kill` Top-5 Process Offenders** live RAM bar graph, and **Live Color Swatch** card (`#RRGGBB` / `rgb(...)` with HEX/RGB/HSL + one-click *"Apply as BloodShard Accent"*).
- [x] **WASAPI Gamer Sound Suite & Audio-Reactive Pill:**
  - 1-click **Headset ↔ Speakers** default playback switcher (`CPolicyConfigClient`), live **Per-App Volume Mixer**, **Mic-Mute** toggle & live status badge, 1-click **Solo Comms / Focus** toggle, and zero-overhead **Audio-Reactive Pill** (5-bar equalizer + subtle glass rim glow via `IAudioMeterInformation::GetPeakValue()`).
- [x] **Interactive Edit Mode & Named Profiles:**
  - Pure-Blood `edit_mode.blood` drag engine with **Magnetic Snapping** (`BsSnapGuide` live alignment rails, `Alt` to bypass), **Detaching** shards across monitors, **Fusing** adjacent shards into a unified glass capsule, and **Arrow-Key Nudging** (`1px` / `Shift=10px`).
  - **Named Profiles** (`Default`, `Work`, `Gaming`, `Minimal`, plus custom profiles) persisted in `%LOCALAPPDATA%\BloodShard\profiles.toml` with a 6th Studio tab (**Profiles & Edit**). Opt-in **Auto-Switch Profiles** is **OFF by default**.
- [x] **GPU Thermal-Breathing & Casual Network Telemetry:**
  - Smooth GPU thermal-breathing rim glow when temperature crosses `temp_warn_c`, plus low-overhead **Network Ping (`ms`) + 16-sample micro-sparkline + `↓/↑ Mbps`** router throughput (polled at most every 3s, 0% polling while a fullscreen game is focused).
- [x] **Screenshot Fly-In, Single-Monitor PrintScreen & Coding Agent Pill Bridge:**
  - 8-second Dynamic Pill **Screenshot Fly-In** from clipboard (`CF_DIB`/`CF_BITMAP`) and Steam screenshot folders, plus opt-in **Single-Monitor PrintScreen** (**OFF by default**).
  - Zero-socket **Coding Agent / Build Pill Bridge** watching `%LOCALAPPDATA%\BloodShard\pill_event.json` with one-line `scripts/notify-pill.ps1` helper and click-to-focus target window.

---

### `v0.04` — Default Taskbar Replacement + Watchdog, Butter-Smooth Anchored Search & UX Polish ✅ *Delivered*
*Goal: Graduate BloodShard to a true drop-in Windows 11 taskbar replacement backed by a `< 1 MB` crash-safe watchdog, eliminate all visual jitter, and deliver real OLE drag-and-drop snips and an in-app AI Limits popover.*

- [x] **Default Windows Taskbar Replacement + `< 1 MB` Crash-Safe Watchdog:**
  - Default launch cleanly hides `Shell_TrayWnd` and all secondary `Shell_SecondaryTrayWnd` bars, placing BloodShard right at the bottom edge of the monitor (`rc_monitor.bottom - edge_margin`, still respecting horizontal `rc_work` for docked side panels).
  - Spawns minimal **119 KB**, **0.61 MB RAM**, **0.000% CPU** `bloodshard_watchdog.exe <pid>` (`WaitForSingleObject` on parent PID) — verified restoring both Windows taskbars in **35 ms** after `Stop-Process -Force` hard-kill.
  - Failsafe recovery via `bloodshard.exe --restore` and `scripts/restore-taskbar.ps1`; safe side-by-side preview remains available via `--try`.
- [x] **Butter-Smooth Fixed-DComp-Canvas Anchored Search Morph:**
  - Anchors the Search Anything overlay directly above the Search glass shard (`12 px` gap, clamped inside `rc_work`), animating GPU Direct2D rounded-rect geometry + `CreateRoundedRectangleGeometry` clip layer inside a single fixed transparent DirectComposition HWND at 120 fps (`8 ms` timer, zero mid-animation `SetWindowPos` calls) for both open and smooth fold-back close.
- [x] **Stationary Non-Reflow Hover Physics:**
  - All shard horizontal slots (`x`, `w`) stay 100% stationary on hover (unit-tested `dx == 0.0`, `dw == 0.0`); tactile feedback uses vertical spring lift, in-place icon scale/pill, and elevated glass rim glow.
- [x] **True Windows OLE `DoDragDrop` Screenshot Snips:**
  - Persists every snip via WIC PNG encoder under `%LOCALAPPDATA%\BloodShard\stash\snip_*.png` (auto-pruned to latest 25); dragging `>= 5 px` invokes native OLE `DoDragDrop` (`CF_HDROP`) straight into Discord, Slack, Chrome, or Explorer, while short click copies to clipboard with flash (never auto-opening an external viewer unless explicit `Open` micro-button is clicked).
- [x] **In-App AI Limits Popover:**
  - Clicking the AI Limits shard toggles a frosted-glass in-app popover (`↻ Refresh`, `✦ Configure in Studio`, `×` close) instead of opening JSON files in VS Code.

---

### `v0.05` — True Frosted Backdrop Blur, Edge-to-Edge Full-Height Apps & Beyond Smooth ✅ *Delivered*
*Goal: Deliver authentic Windows 11 real-time frosted glass behind every shard and overlay, let maximized apps run true edge-to-edge full height underneath the floating glass bar, make Search morph instantaneously out of the clicked Search pill with real Windows `HICON` icons, and upgrade the Central Pill into a tabbed Home Panel.*

- [x] **True Real-Time Windows 11 Frosted Backdrop Blur (`DWMWA_USE_HOSTBACKDROPBRUSH` + `CLSID_D2D1GaussianBlur`):**
  - Upgraded `WindowSurface` (`compositor.rs`) to WinRT `Windows::UI::Composition::Compositor` enabling `DWMWA_USE_HOSTBACKDROPBRUSH` (attr 17) before `CreateDesktopWindowTarget`, wiring `CreateHostBackdropBrush()` through a pure-Rust COM `CLSID_D2D1GaussianBlur` (`σ = 26 px`, `BorderMode = HARD`) `CompositionEffectBrush` clipped via `CompositionRoundedRectangleGeometry` behind every floating bar shard, fused capsule, Search drawer, Tabbed Pill Home Panel, Performance Popover, AI Popover, Alert Banner, and Customization Studio (with automatic legacy `IDCompositionDevice` fallback and live `Live Frosted Backdrop Blur` toggle in Studio Tab 0).
- [x] **Edge-to-Edge Full-Height Maximized Apps + Zero-Peek Taskbar Suppression + Optional Edge Peek:**
  - When replacing the taskbar with `full_height_windows = true` (default), `TaskbarGuard` persists Explorer's original `ABM_GETSTATE` in `%LOCALAPPDATA%\BloodShard\taskbar_state.json`, releases Explorer's 48 px bottom reservation via `SHAppBarMessage(ABM_SETSTATE, ABS_AUTOHIDE)` so maximized apps (Firefox, VS Code, etc.) stretch **100% edge-to-edge full height** (`2560×1440` + `1440×2560`) underneath the frosted glass bar while preserving docked left/right side panels, and locks out bottom-edge Windows taskbar pop-up via `EnableWindow(false)` + out-of-context `SetWinEventHook(EVENT_OBJECT_SHOW / EVENT_OBJECT_LOCATIONCHANGE)`.
  - Fixed `game_detect.rs` so maximized captioned desktop windows (`IsZoomed`) and browsers (`firefox.exe`, `chrome.exe`, `msedge.exe`, `brave.exe`, etc.) **never** trigger fullscreen-game auto-hide — pills hover cleanly above browsers and only disappear for actual games. Added an opt-in **Auto-Hide (Edge Peek)** toggle (`auto_hide_bar = false` default) in Studio Tab 1 so moving the cursor to the screen edge smoothly peeks the bar when enabled.
  - `TaskbarGuard`, `bloodshard_watchdog.exe` (152 KB), and `scripts/restore-taskbar.ps1` all re-enable (`EnableWindow(true)`) and restore BOTH taskbar visibility AND original `ABM_SETSTATE` / work areas automatically on exit, crash, or hard-kill.
- [x] **Interactive Performance Popover (Live 60s Graphs & Grouped Top-3 Apps):**
  - Clicking **CPU**, **RAM**, **GPU**, or **NET** on the Telemetry shard opens a dedicated frosted-glass **Performance Popover** directly on that metric's tab (`[CPU]` `[RAM]` `[GPU]` `[NET]`), featuring a smooth 60-second rolling Direct2D area/line graph, grouped **Top 3 resource consumers** (summing multi-process apps like Firefox/Discord) with proportional usage bars and inline `×` kill buttons, plus a `More (>top)` shortcut into Search.
- [x] **Zero-Lag Anchored Search Morph + Real Windows `HICON` Icons + User Footer:**
  - Moved 4-layer Search static indexing (`shell:AppsFolder`, Registry, Steam/Epic/GOG/Xbox, Start Menu) onto a non-blocking background worker thread (`mpsc::channel`) so opening Search takes `< 2 ms` with zero UI-thread stall.
  - Anchors directly to the exact clicked bar's monitor & `search_shard_screen_rect_dip()` (or cursor monitor on hotkey), renders frame 0 *before* `ShowWindow`, resets `last_tick = Instant::now()`, and uses tuned Blood spring curves (`Smooth: 210/26`, `Snappy: 320/32`, `Calm: 180/27`) so Search grows smoothly straight upward & rightward out of the Search glass pill.
  - Renders cached real Windows `HICON` bitmaps (`SHGetFileInfoW` / `WM_GETICON` -> WIC -> `ID2D1Bitmap1`) on Pinned tiles & Result rows, plus a Smooth-inspired bottom user avatar + greeting name + `✦ Studio` / `Lock` footer.
- [x] **Upgraded Tabbed Pill Home Panel (`Sound Suite` | `Stash (N)` | `Calendar`):**
  - Smooth-inspired greeting header (`Good morning/afternoon/evening, <name> · HH:MM`) paired with 3 switchable tabs: our full WASAPI **Sound Suite** (default), a persistent **Stash** tab listing recent WIC PNG snips with native OLE `DoDragDrop` drag-anywhere rows (`Folder` / `Clear` / `Open`), and a live **Calendar** monthly grid with today highlighted.
- [x] **Studio Polish (`v0.05`):**
  - Live `Live Frosted Backdrop Blur` toggle in Tab 0 (*Glass & Theme*) and live `Replace Taskbar`, `Full-Height Apps`, and `Start w/ Windows` (`HKCU\...\Run`) toggles in Tab 1 (*Displays & Layout*).

---

### `v0.06` — System Tray Pill, Per-Monitor Custom Shards & Windows-Key Search ✅ *Delivered*
*Goal: Resurrect Windows 11 system tray icons into a customizable frosted-glass pill + overflow popup, allow per-monitor custom shard layouts across primary/side displays, and let a solo Windows-key tap open BloodShard Search directly (even peeking cleanly over fullscreen games).*

- [x] **Dedicated System Tray Glass Pill (`BS_SHARD_TRAY`) & Frosted Overflow Popup:**
  - Added `BS_SHARD_TRAY = 6` as a first-class Blood core shard (`layout.blood`, `shell_state.blood`, `edit_mode.blood`, `abi.blood`, `bs_set_tray_state`) with dynamic width, stationary spring hover lift, and Edit Mode drag/snap/fuse/nudge support.
  - Built zero-injection `tray.rs` combining a native `Shell_TrayWnd` `WM_COPYDATA` proxy + `TaskbarCreated` broadcast (always forwarding cleanly to Explorer's real taskbar) with a `HKCU\Control Panel\NotifyIconSettings` running-process companion so apps like Steam, Discord, Windows Security, iFi Audio, NVIDIA, Elgato Stream Deck, Logitech G HUB, Google Drive, Telegram, and Gemini all appear with real crisp `HICON` icons.
  - Left-click opens the app, right-click triggers the app's **real native Windows context menu**, `Shift+Right-Click` quickly toggles inline Pill ↔ Overflow Popup, and the popup's **`✎ Pin`** Customize mode lets you set **Pill / Popup / Hide** per icon (persisted in `%LOCALAPPDATA%\BloodShard\tray_prefs.json`).
- [x] **Per-Monitor Custom Pills (`[monitor_shards]` + Studio UI):**
  - Each connected monitor (`Display 1`, `Display 2`, etc.) can now choose its own exact set of pills (`Search`, `Apps`, `Pill`, `Perf`, `Tray`, `AI`) right from **Studio → Displays & Layout** (click any Display card to customize its pills independently while keeping `All Monitors` active, with 1-click `Reset` to global defaults).
- [x] **Zero-Injection Windows-Key (`Win` Tap) Search Interceptor (`win_key.rs`):**
  - In-process `SetWindowsHookExW(WH_KEYBOARD_LL)` hook intercepts solo `Win` key taps to suppress Windows Start Menu and smoothly open **BloodShard Search Anything** instead (even peeking BloodShard's glass bar + Search cleanly over fullscreen games like Path of Exile 2, then hiding cleanly back on close!).
  - Every `Win+<key>` shortcut (`Win+Shift+S`, `Win+D`, `Win+E`, `Win+L`, `Win+Tab`, `Win+V`, `Win+Arrow`) passes through 100% untouched. Live-toggleable via **Studio → Launcher → Replace Windows Key**.

---

### `v0.07` – `v0.10` — Full Windows 11 Shell Experience
- [ ] **Visual `Win+V` Clipboard Stash:** Searchable clipboard history (text, links, colours, files, image thumbnails) with password-manager privacy exclusion and quick-crop/annotate for screenshots.
- [ ] **Live Window Previews & Draggable Repositioning:** Hover an app icon for live DWM window thumbnails; drag a preview to snap/move it across monitors.
- [ ] **Upgraded `Alt+Tab`:** Live window grid with type-to-filter, number-key jump, and `Delete` to close.
- [ ] **Quick Settings Shard (`Win+A`):** Wi-Fi, Bluetooth, external monitor DDC/CI brightness, power plan switcher (Balanced ↔ High Performance), colour picker, and system tray icons.
- [ ] **Fullscreen Auto-Hide Polish & Per-Game Exclusions:** Custom per-game exclusion lists and deeper game-mode profiling.
- [ ] **In-App Updates:** Optional GitHub release check with one-click rollback-safe self-update.

---

## 6. User Feedback & Solutions Log (`v0.01` → `v0.04`)

Every major refinement in BloodShard came directly from real-world usage on `JH-Main`:

### After `v0.01`
- **Multi-display & docked side-panel awareness:**
  - *Solution:* Added full `EnumDisplayMonitors` + per-monitor DPI support (`Primary` / `Specific` / `All Monitors`), positioning bars strictly inside `rcWork` horizontally so docked left/right side panels are never overlapped.
- **Search Anything launcher that beats Windows Search & never interrupts games:**
  - *Solution:* Built pure-Blood `launcher.blood` fuzzy ranking + instant math/unit calculator paired with zero-injection `game_detect.rs` (`SHQueryUserNotificationState` + borderless rect + game-library process heuristics) feeding `bs_should_suppress_hotkey()`.
- **Early native Customization Studio GUI:**
  - *Solution:* Delivered a native DirectComposition frosted-glass Studio (`studio_ui.rs`, now 6 tabs) with instant live preview on all bars and debounced TOML persistence early in `v0.02–v0.03`.

### After `v0.02`
- **Windows-style App Dock pinning:**
  - *Solution:* Added persistent ordered `pinned_dock` in `profiles.toml` merged with live running windows, right-click Pin/Unpin/Reorder/Launch/Close menu, and `WM_DROPFILES` drag-and-drop pinning.
- **Supercharged Search indexing + Start-Menu Pinned Grid + Search Superpowers:**
  - *Solution:* Built a 4-layer native indexer (`shell:AppsFolder` UWP + Registry `App Paths` + `ms-settings:*` + Windows Search `SystemIndex` + Voidtools `Everything` IPC + Steam/Epic/GOG/Xbox/Open Windows), an empty-query 4-column Pinned Grid, `>top`/`>kill` Top-5 Process Offenders RAM bar graph, and `#RRGGBB`/`rgb()` live Color Swatch with 1-click *Apply as Accent* (skipped built-in timers per user preference).
- **Gamer Audio Suite (fast device switching), Audio-Reactive Pill & GPU Thermal Glow:**
  - *Solution:* Implemented native WASAPI `CPolicyConfigClient` 1-click Headset ↔ Speakers switching, grouped per-app volume sliders, live Mic-Mute badge, 1-click Solo Comms, ~0% CPU `IAudioMeterInformation` real audio-reactive waveform, and sinusoidal GPU thermal-breathing rim glow.
- **Edit Mode (drag, magnetic snap, detach/fuse, nudge keys) & Named Profiles (manual by default):**
  - *Solution:* Built pure-Blood `edit_mode.blood` with glowing `BsSnapGuide` rails, flush `<= 4 px` capsule fusing, cross-monitor detaching, `1 px`/`10 px` arrow-key nudging, and named profiles (`Default`, `Work`, `Gaming`, `Minimal`, custom), with **Auto-Switch Context Profiles** and **Single-Monitor PrintScreen** strictly **OFF by default** (opt-in in Studio).
- **Casual network ping/router speed & Coding Agent Pill Bridge:**
  - *Solution:* Added 3-second throttled `IcmpSendEcho` + `GetIfTable2` `↓/↑ Mbps` paused completely in fullscreen games, plus zero-socket `pill_event.json` watching with `scripts/notify-pill.ps1`.

### After `v0.03` (with Smooth Reference Inspiration & Live Screenshots)
- **Search overlay floated in the middle of the screen with janky animation (vs silky Central Pill):**
  - *Solution:* Anchored the Search card `12 px` directly above the Search shard (clamped inside `rcWork`) and refactored `LauncherWindow` to a **single fixed DirectComposition transparent HWND** (0 `SetWindowPos` calls mid-morph) driven at 120 fps (`8 ms` timer) via Direct2D GPU rounded-rect morph + `CreateRoundedRectangleGeometry` clip layer on both open and fold-back close.
- **Hover animation pushed neighboring shards horizontally:**
  - *Solution:* Removed all hover horizontal width expansion in `layout.blood` (verified with a Blood unit test asserting `dx == 0.0`, `dw == 0.0` across all sibling shards); hover is now pure vertical spring lift, rim/shadow elevation, and in-place dock icon scale/pill.
- **Screenshot snip opened the image viewer immediately instead of dragging anywhere:**
  - *Solution:* Encoded every captured snip to `%LOCALAPPDATA%\BloodShard\stash\snip_*.png` via WIC (auto-pruned to 25); drag `>= 5 px` triggers native Windows OLE `DoDragDrop` (`CF_HDROP`), short click `< 5 px` copies to clipboard with a `"Copied to clipboard!"` flash, and opening the file requires clicking the explicit `Open` micro-button.
- **BloodShard sat on top of the Windows taskbar instead of replacing it at the monitor bottom:**
  - *Solution:* Made full Windows taskbar replacement the default (`TaskbarGuard` hides `Shell_TrayWnd` + all `Shell_SecondaryTrayWnd`, anchors bottom bar to `rc_monitor.bottom` while keeping horizontal bounds inside `rc_work`), backed by the 119 KB `bloodshard_watchdog.exe` (35 ms hard-kill recovery) + `--restore` + `scripts/restore-taskbar.ps1` + opt-in `--try`.
### After `v0.04` (Smooth Reference Inspiration, Full-Height Apps & Search Morph Verification)
- **Maximized apps (Firefox, etc.) still stopped 48 px above the bottom edge where the hidden taskbar used to sit:**
  - *Solution:* Added `SHAppBarMessage(ABM_SETSTATE, ABS_AUTOHIDE)` alongside `ShowWindow(SW_HIDE)` inside `TaskbarGuard` (with original `saved_abm_state` persisted to `taskbar_state.json` and restored by `TaskbarGuard`, `bloodshard_watchdog.exe`, and `scripts/restore-taskbar.ps1`). Verified live on both monitors expanding from `2560×1392` / `1440×2512` to true full-height `2560×1440` / `1440×2560` and snapping cleanly back after hard-kill.
- **Glass surfaces lacked true real-time Gaussian blur behind shards/overlays compared to Smooth:**
  - *Solution:* Replaced plain translucent fills with hardware-accelerated Windows 11 `Windows::UI::Composition` `HostBackdropBrush` visuals clipped to every shard's rounded-rectangle geometry (`set_backdrop_regions`), toggleable live via `Live Frosted Backdrop Blur` in Studio.
- **Search still appeared centered/unanimated on live clicks:**
  - *Solution:* Eliminated the 4 root causes: (1) moved 4-layer static Search indexing to an async background thread so opening takes `< 2 ms`, (2) anchored to the exact clicked bar's monitor & Search shard rect instead of `GetForegroundWindow()`, (3) rendered frame 0 *before* `ShowWindow` (`reveal()`), and (4) reset `last_tick = Instant::now()` on open + tuned Blood's `morph_params` spring. Added real Windows `HICON` icons + user avatar/Studio/Lock footer and upgraded the Central Pill into a 3-tab Home Panel (`Sound Suite` | `Stash` | `Calendar`).

---

## 7. Stretch Goals (Post-`v0.10` & Early Deliveries)

1. **Per-Game Auto-Profiles:** *(Foundation delivered in `v0.03` — opt-in Auto-Switch Context Profiles OFF by default; automatic per-game audio/power/DND actions planned for post-`v0.10`.)*
2. **Discord & Voice Squad Pill:** Live mini-indicator in the pill showing who is speaking in your current voice channel, with one-click Mute / Deafen without alt-tabbing.
3. **Live Game & Download Progress in the Pill:** Steam/Epic patch progress ring right in the dynamic pill, match-ready/queue-pop alerts, and optional live sport/F1 timing tickers.
4. **Network Ping & Throughput Sparkline:** *(Delivered early in `v0.03` — 3s throttled ICMP ping sparkline + `↓/↑ Mbps` router throughput, paused during fullscreen games.)*
5. **Custom Shader Glass & Shard Themes:** Hand-crafted themes (*Obsidian Blood*, *Frosted Glass*, *Cyber Amber*, *Wallpaper Adaptive*) plus optional subtle GPU particle flourishes on clicks/alerts (disabled in Calm mode).
6. **Grok Bot / Coding Agent Pill Bridge:** *(Delivered early in `v0.03` — zero-socket `%LOCALAPPDATA%\BloodShard\pill_event.json` bridge + `scripts/notify-pill.ps1` + click-to-focus target window.)*
7. **Micro-Island Plugin SDK:** Drop a tiny Blood-WASM module or JSON feed into `%LOCALAPPDATA%\BloodShard\islands\` to add your own custom glass shard to the bar.

---

## 8. Hard Non-Negotiables & Performance Budget

| Constraint | Target | `v0.05` Verified |
|---|---|---|
| **Anti-cheat safety** | Zero DLL injection, zero game hooks, zero admin rights required | ✅ Verified |
| **Idle CPU** | `< 1%` of one core at rest; `0%` polling while a fullscreen game is focused | ✅ **0.00%** |
| **Memory footprint** | `< 40 MB` single screen, `< 50 MB` multi-monitor | ✅ **29.14 MB** dual-monitor (with live WinRT blur) |
| **Startup time** | `< 150 ms` from launch to visible glass bar | ✅ **~125 ms** (idle desktop) |
| **Taskbar & work-area safety** | Full mode + full-height work area backed by `< 1 MB` watchdog + `--restore` + `scripts/restore-taskbar.ps1`; `--try` touches nothing | ✅ **151 KB** watchdog, full tray + work-area hard-kill restore |
| **Privacy** | Zero telemetry, no account; all network features opt-in | ✅ Verified |

---

## 9. Current Runbook & Next Up (`v0.06`)

### Build, Run & Failsafe Commands
```powershell
# Clean end-to-end build (Blood core check/test/cdylib + Rust tests/release + watchdog)
.\build.ps1

# Run in default taskbar-replacement mode (watchdog active, bottom-of-monitor glass bar)
.\dist\bloodshard.exe

# Safe side-by-side preview mode (leaves Windows taskbar untouched)
.\dist\bloodshard.exe --try

# Cleanly stop a running BloodShard instance (restores Windows taskbars)
.\dist\bloodshard.exe --quit

# Immediate taskbar recovery failsafes (if ever needed)
.\dist\bloodshard.exe --restore
.\scripts\restore-taskbar.ps1

# Trigger a live Dynamic Pill agent/build notification
.\scripts\notify-pill.ps1 -Title "Build Succeeded" -Subtitle "All checks green" -Status success
```

### Top Candidates for `v0.06`
1. **Visual `Win+V` Clipboard Stash** (searchable text/links/colors/image thumbnails with password-manager exclusion & quick-crop/annotate for snips).
2. **Live DWM Window Previews** on App Dock hover (live thumbnails + drag-to-snap across monitors).
3. **Quick Settings Shard (`Win+A`)** (Wi-Fi, Bluetooth, DDC/CI monitor brightness, Balanced ↔ High Performance power plan switcher, color picker).
4. **System Tray Icon Overflow** — **Shipped in v0.06 & refined in v0.07!**

---

## v0.07 Changelog (Live Polish, Native Tray Menus, Hover Window Previews & Skinned Context Menus)

- **Fixed Solo `Win`-Key Accidental Dual-Monitor Screenshot Bug (`win_key.rs`):** Replaced the `VK_F24` Start-Menu suppression pulse with the unassigned Windows virtual key `0xE8` (standard PowerToys / AutoHotkey Start-Menu mask key). Verified live on Windows 11: tapping `Win` opens BloodShard Search cleanly with **zero** clipboard changes and **zero** stray screenshots in `stash`.
- **Configurable Screenshot Stash Location (`config.rs`, `stash_bridge.rs`, `studio_ui.rs`):** Added `[launcher] stash_dir` in `config.toml` (defaulting to `%LOCALAPPDATA%\BloodShard\stash`) plus a **Screenshot Stash Location** card in Studio → *Launcher* with a native Windows folder picker (`IFileOpenDialog` / `FOS_PICKFOLDERS`), `Open`, and `Reset` buttons.
- **Native Right-Click Context Menus for Steam, Discord, Telegram & More (`tray.rs`, `main.rs`):** Fixed `Shell_TrayWnd` proxy Z-order (`WS_EX_TOPMOST` + `SetWindowPos(HWND_TOPMOST)` + `ChangeWindowMessageFilterEx(WM_COPYDATA, MSGFLT_ALLOW)` + `SendNotifyMessageW(HWND_BROADCAST, TaskbarCreated)`) and moved right-click dispatch to `WM_RBUTTONUP` so `Steam`, `Discord`, `Telegram`, `Stream Deck`, `Logitech G HUB`, `Google Drive`, `Gemini`, `Grok bot`, and `SCSKiller` register live and open their real native context menus on right-click.
- **Vector Tray Overflow Icons + Compact Popup + Scrollable Customize Tray (`renderer.rs`, `config.rs`, `studio_ui.rs`):** Replaced the misaligned Unicode `⌃`/`⌄` glyph with anti-aliased Direct2D vector geometry with 4 customizable styles in Studio → *Shards* (`Chevron`, `Dots`, `Grid`, `Minimal`). Tightened the Overflow Popup grid (`34×32` compact cells, `18×18` crisp icons) and made Customize Tray scrollable (`WM_MOUSEWHEEL`, cyan scrollbar thumb, clickable `▲ / ▼` page buttons) so all tray apps are reachable.
- **Richer Studio Appearance Controls (`compositor.rs`, `studio_ui.rs`):** Added live **UI Font Family** switching (`Segoe UI Variable`, `Segoe UI`, `Cascadia Code`, `Bahnschrift`) and **Button & Tile Style** (`Rounded`, `Capsule`, `Sharp`) in Studio → *Glass & Theme*.
- **App Dock Multi-Window Hover Live Previews (`apps.rs`, `preview_ui.rs`, `renderer.rs`):** `AppEntry` now tracks every open window per grouped app (with a subtle double-pill indicator on dock icons when `windows.len() > 1`). Hovering any running App Dock icon opens a frosted-glass preview strip with **live hardware Windows DWM thumbnails** (`DwmRegisterThumbnail`, 0% CPU), per-window titles, active glow, click-to-focus/restore, and inline `×` close buttons.
- **Skinned Frosted-Glass Context Menu (`context_menu.rs`):** Replaced the legacy Win32 `TrackPopupMenu` with a native 26 px Gaussian-blurred right-click menu matching BloodShard's exact glass theme, accent, UI font, and button style.

---

## v0.08 Changelog (Per-Monitor 4-Edge Bars, Fit Clear of Bar & Studio UX Cleanup)

- **Per-Monitor 4-Edge Placement (`Bottom` | `Top` | `Left` | `Right`) (`config.rs`, `renderer.rs`, `main.rs`, `studio_ui.rs`):**
  - Extended `BarPosition` to all four screen edges (`Bottom`, `Top`, `Left`, `Right`) and added per-monitor edge overrides persisted under `[monitor_edges]` in `config.toml` (plus `--left` and `--right` CLI flags).
  - You can now keep your primary monitor at **Bottom** while placing your portrait side monitor at **Top**, **Left**, or **Right** so lower-half apps (like Discord) are never covered.
  - Built a full vertical glass rail renderer (`54 DIP` wide vertical stack of Search, App Dock with side running ticks, compact Central Pill with time + Day/Date + mic dot, vertical Telemetry bars, vertical System Tray with inward-pointing chevron & native right-click menus, and AI Ring). All popovers (Sound Suite, Telemetry, Tray Overflow, AI Limits), live DWM Hover Window Previews, and skinned Frosted Context Menus automatically anchor inward onto the desktop from any of the four edges.
  - *Honest note on vertical bars:* Interactive free-drag **Edit Mode** (`Edit Bar`) currently applies to horizontal (`Bottom` / `Top`) bars; vertical `Left`/`Right` bars auto-stack cleanly along their vertical edge.
- **One-Click "Fit Clear of Bar" Window Bumper (`apps.rs`, `renderer.rs`, `context_menu.rs`, `main.rs`):**
  - Added `compute_bar_safe_rect` + `fit_window_clear_of_bar`: restores maximized windows to the bar-safe work rectangle, or trims/bumps only the overlapping edge of tiled/half-screen windows (e.g. Discord on the bottom half of a side panel) cleanly clear of BloodShard's bar without giving up edge-to-edge fullscreen elsewhere.
  - Accessible in 1 click via the **`Fit Clear`** button in the Central Pill Home Panel header (for the last active window) and **`Fit Clear of Bar`** in every running app's right-click App Dock menu.
- **Redesigned Customization Studio UX Pass (`studio_ui.rs`):**
  - Eliminated the redundant/confusing global "Shards" visibility toggles that conflicted with per-monitor settings.
  - Reorganized Studio into six clean, zero-duplication tabs:
    1. **Appearance** — Dark/Light glass, accent swatches, UI Font Family, Button Style, opacity/tint/radius/glow sliders, and live blur/reactive toggles.
    2. **Displays & Bars** — Taskbar replacement, Full-Height Apps, Auto-Hide, Start w/ Windows, Display Mode, Connected Display cards, and a unified **Selected Display Bar & Pills + Screen Edge (`Bottom | Top | Left | Right`)** card with per-monitor `Reset`.
    3. **Motion** — Spring presets, custom stiffness/damping, Search Morph style, Hover Lift.
    4. **Widgets** — Central Pill Clock (`24h`, `Seconds`, `Day & Date`), System Tray Overflow Icon (`Chevron | Dots | Grid | Minimal`), Rig Telemetry & Network (`CPU`, `RAM`, `GPU`, `Net Ping`, thermal alert thresholds), and AI Limits status.
    5. **Search & Capture** — Search hotkey, solo `Win`-key override, Game Suppression, Auto-Hide in Fullscreen Games, Screenshot Fly-In, Single-Monitor PrtSc, Screenshot Stash Folder picker, and Search Index sources.
    6. **Profiles & Edit** — Saved named profiles, Edit Mode launcher, Magnetic Snap toggle & threshold, and opt-in Context Auto-Switch.
- **Steam/Discord Native Tray Right-Click Hardening (shipped in late `v0.07` hotfix):** Re-pins `Shell_TrayWnd` proxy `HWND_TOPMOST` after every `WM_COPYDATA` forward, preserves Valve Steam's burst `NIM_DELETE` callback metadata without removing Explorer's icon, grants `AllowSetForegroundWindow(ASFW_ANY)`, and detects `NOTIFYICON_VERSION_4` for Qt/WinUI apps (verified 5/5 live runs).




---

## v1.0.0 — Unified Display Suite, Search Power-Ups, DevTools & AI MCP Bridge (Shipped)

- **ABI Upgraded to `BS_ABI_VERSION = 4`** (`55/55` pure-Blood tests + `38/38` Rust host tests, 0 warnings):
  - **Milestone 1 (Pure-Blood Display & Wallpaper Engine — UltraDisplay Rewrite):** Added `bloodshard_core/display_engine.blood` + `display_config.rs`, `wallpaper_engine.rs`, `window_mgr.rs`, and `monitor_fader.rs`. Delivers bar-aware virtual monitor splitting (7 presets), zero-idle-CPU magnetic window snapping (`SetWinEventHook`), app auto-placement triggers, window position profiles, live Display Hz/Orientation/Monitor Profiles, COM `IDesktopWallpaper` + WIC per-monitor wallpaper engine with filters/slideshows/Anti-Reset Guard (`WM_DISPLAYCHANGE` + `WTS_SESSION_UNLOCK` + `WM_POWERBROADCAST`), and click-through OLED Inactive Monitor Dimmer (never dims active fullscreen games).
  - **Milestone 2 (Clean-Room Search Power-Ups, Clipboard & DevTools):** Added pure-Blood `clipboard.blood`, `answers.blood`, and `devtools.blood` (NIST-verified FIPS 180-4 SHA-256, RFC 4122 UUID v4, Base64, URL codec, Unix TS ↔ ISO-8601, JSON pretty-printer, radix converter, world timezones, Hinnant leap-year date math, gamer/dev units, OKLCH color science, and password-manager/secret guard) + zero-polling `clipboard_mgr.rs` (`AddClipboardFormatListener`, Paste Queue, opt-in `Win+V`) + on-demand WinHTTP `live_tools.rs` (Currency FX, Open-Meteo Weather, Dictionary, Translator, Cloudflare Speedtest) rendered as Obsidian Glass cards inside `launcher_ui.rs`.
  - **Milestone 3 (Extensions, `ctl`/`mcp` Bridge & Unified 7-Tab Studio v1.0):** Added hot-reloaded TOML extensions & sandboxed out-of-process JSON-stdio plugin runner (`plugins.rs`), local user-scoped Named Pipe CLI (`bloodshard ctl`) & built-in JSON-RPC 2.0 stdio MCP server (`bloodshard mcp` in `ctl_mcp.rs`), upgraded `studio_ui.rs` to 7 tabs featuring the **Interactive Obsidian Glass Monitor Canvas** (`Displays & Bars`) and dedicated **`Wallpapers`** tab, and upgraded the Central Pill **Stash** tab to **Stash & Clips** with quick Clips & OLED Dimmer controls.

---

## v1.1.0 — 180 Hz Fluidity Pass, Multi-Panel Wallpaper Collages, Controls Center, Expanded Command Hub & Animated Power Menu (Shipped)

- **180 Hz+ Native DWM VBlank Fluidity & Performance Audit (`main.rs`, `compositor.rs`, `launcher_ui.rs`, `shell_state.blood`):**
  - Replaced legacy `SetTimer` 15.6 ms quantization with a Dual-Mode `DwmFlush` VBlank pacer (`PacerMode::FullRefresh` at native monitor refresh up to 180/240 Hz for interactive springs, `PacerMode::AmbientEq` lean ~35 fps for background audio EQ, and `Condvar`-parked `PacerMode::Idle` at 0.00% CPU).
  - Suspended mid-animation `SetWindowRgn` GDI rebuilds, eliminated `PushLayer` offscreen render targets during Search morphs, enabled `D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED`, cached reusable `WindowSurface.solid_brush`, added `SearchIndex` dirty-generation tracking, deferred `on_slow_tick` during active springs, and fixed Windows `SPI_GETCLIENTAREAANIMATION = 0` reduced-motion suppression plus Display 2 top-bar Z-order over maximized browsers.
- **Multi-Panel Wallpaper Collages & Live Studio Preview (`wallpaper_engine.rs`, `display_config.rs`, `studio_ui.rs`):**
  - Expanded per-monitor wallpapers to **1–5 independent panel slots** (vertical or horizontal split, e.g., stacking 2 crisp 16:9 wallpapers on a portrait side panel without quality loss) with selectable **Seam Blend** (`Hard`, `Soft Fade`, `Glass Gap`), live interactive preview thumbnails in Studio, and instant `IDesktopWallpaper` + Explorer apply.
- **Dedicated `Controls` Quick Settings Shard & Flyout (`quick_settings.rs`, `hub_ui.rs`, `renderer.rs`):**
  - Added per-monitor toggleable `Controls` glass shard unfolding into 2×2 Hero Tiles (Ethernet/Wi-Fi, Bluetooth, inline WASAPI Sound Output switcher, 1-click Windows Power Plan switcher), wide Master Volume slider + optional 2nd OLED Dimmer / DDC/CI Brightness slider, 4×2 Quick Action Grid (Dark/Light, OLED Dimmer, Snip, Cursor Color Picker, Night Light, Mic Mute, Solo Comms, Display Cast), and Lock/Studio/Sleep footer.
- **Upgraded Taller Central Pill "Expanded Command Hub" & Animated Power Menu (`hub_ui.rs`, `media.rs`, `calendar_hub.rs`, `studio_ui.rs`):**
  - Added live **GSMTC Album Artwork** + timeline progress bar in the Now Playing Hero card, **`Sound Suite` | `Stash` | `To-Do`** tabs (with Compact fallback toggle), **Docked 7-Day Week Strip & Schedule Preview** (natural time quick-add opening pre-filled Google Calendar / Outlook Web + passive 30-min read-only `.ics` feed paused during games), custom editable **Greeting Name** in Studio → *Appearance*, and a dedicated bottom footer housing a 180 Hz spring-animated **Power Menu** (`Lock`, `Sleep`, `Sign Out`, 2-click safety-confirmed `Restart` & `Shut Down`, `Quit BloodShard`) with **4 selectable vector icon styles** (`Classic`, `Bolt`, `Ring`, `Minimal`) right under `Tray Overflow Icon` in Studio → *Widgets*.
- **Test Suite:** Expanded to **100 passing tests** (**55/55** Blood + **45/45** Rust) with **0 compiler warnings**.

---

## v1.2.0 — Dedicated 180 Hz First-Time Setup Experience ("Forge Your Shell") (Shipped)

- **Dedicated Frosted-Glass Onboarding Window (`onboarding_ui.rs`, `main.rs`, `renderer.rs`):**
  - Built a standalone 26 px hardware-blurred WinRT `HostBackdropBrush` + Direct2D 6-stage interactive setup wizard (`780 × 560 DIP`) synchronized with the live desktop bar below it and completely dropped (`None`) on close for **0 KB residual RAM**.
  - **Stage 0 (Welcome & Identity):** Breathing faceted crystal emblem with orbiting sparkle ring, inline editable Greeting Name input, and live `"✦ Ready for your first shard"` pulsing arrival beacon at the bottom center of Display 1.
  - **Stage 1 (Forge Your First Shard):** Interactive Central Pill hero card with live EQ animation; clicking **`✦ Forge Central Pill`** launches a glowing shard arc downward onto the real desktop bar and springs the live Central Pill into existence with an expanding accent halo.
  - **Stage 2 (Assemble Your Bar):** 3 quick-forge presets (`Gamer Full Rig`, `Clean Essentials`, `Minimal Zen`) + 6 live interactive shard cards (`Search Anything`, `App Dock`, `Rig Telemetry`, `System Tray`, `Controls Center`, `AI Plan Ring`).
  - **Stage 3 (Make It Yours):** Real-time Dark/Light glass toggle, 7 accent swatches (including Wallpaper Adaptive), 180 Hz Spring Motion Feel + live `▶ Test Spring` track, and live vector pickers for **Power Menu Icon** & **Tray Overflow Icon**.
  - **Stage 4 (Displays & Taskbar Safety):** Interactive Connected Monitor Canvas (`Bottom | Top | Left | Right` edges), `All Displays / Primary Only`, safe non-destructive choice between **Replace Windows Taskbar (152 KB Watchdog Protected)** vs **Side-by-Side Preview**, and **Start with Windows**.
  - **Stage 5 (Master Your Shell & Finale):** Animated 4-card visual tour (glowing **Studio** pointer, live animated **Edit Mode** two-shard snap & fuse demo, cycling **Search Anything** ticker, **`⚡ Send Live Test Notification to My Pill`** interactive button) culminating in a **180 Hz left-to-right celebration ripple** across every forged shard on the live bar.
- **Smart First-Run Trigger & Re-Run Anytime (`config.rs`, `studio_ui.rs`):** Auto-launches only on fresh installs (`onboarding_completed = false` when no `config.toml` exists yet), keeping the Windows taskbar visible until confirmed, and is accessible anytime via `--setup` or **`✦ Run First-Time Setup Wizard`** in **Studio → Profiles & Edit**.
- **Test Suite:** Expanded to **102 passing tests** (**55/55** Blood + **47/47** Rust) with **0 compiler warnings**.
