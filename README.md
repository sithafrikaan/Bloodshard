# BloodShard

> **A gamer-first floating glass desktop shell for Windows 11 — built with a [Blood](https://blood-lang.org/) core (`bloodshard_core.dll`) and a thin native Rust compositor host (`bloodshard.exe` + `152 KB` `bloodshard_watchdog.exe`).**
> Zero Electron. Zero DLL injection. Crash-safe taskbar replacement with automatic watchdog recovery.

![BloodShard Floating Obsidian Glass Bar](showcase/assets/shot_hero_bar.jpg)

> **Inspired by [fursonek/smooth](https://github.com/fursonek/smooth)** — built clean-room from scratch to explore the [Blood](https://blood-lang.org/) programming language and push Windows 11 desktop glass in a gamer-first, multi-monitor direction. See [showcase/index.html](showcase/index.html) and [showcase/BloodShard_Sizzle_Reel.mp4](showcase/BloodShard_Sizzle_Reel.mp4) for the interactive playground and 60fps product demo.

## Architecture (v0.08)

- **`bloodshard_core/` (Blood v0.0.23+):** Pure shell brain compiled to `bloodshard_core.dll` (`BS_ABI_VERSION = 3`) — owns stationary non-reflow hover physics across all 6 floating bar shards (including `BS_SHARD_TRAY`), silky damped springs for the Morph-out-of-Search-Icon launcher, wallpaper-adaptive Dark/Light glass palette + custom accent math, interactive Edit Mode magnetic snapping/detaching/fusing/nudging, sub-millisecond fuzzy search with frecency, instant calculator & `#hex` color swatch parser, audio-reactive equalizer smoothing, 16-sample network sparkline & GPU thermal-breathing pulse, and Living Pill events.
- **`abi/bloodshard_abi.h`:** Flat `@repr(C)` C ABI contract (29 structs, 81 `bs_*` exports) verified with Clang C11/C++17 `_Static_assert`s and Rust compile-time size assertions.
- **`bloodshard_win/` (Rust + Microsoft `windows` crate):** Thin native Windows 11 host rendering crisp per-monitor DPI frosted glass via **WinRT `Windows::UI::Composition` (`DWMWA_USE_HOSTBACKDROPBRUSH` + `CLSID_D2D1GaussianBlur`) + D3D11 + Direct2D + DirectWrite**:
  - **True 26 px Hardware Gaussian Frosted Glass:** Real-time Windows 11 Gaussian blur clipped cleanly behind every floating bar shard, fused capsule, Search drawer, Tabbed Pill Home Panel, Performance Popover, System Tray Overflow Popup, AI Popover, Alert Banner, and Studio window (live-toggleable in Studio).
  - **Dedicated System Tray Pill & Compact Frosted Overflow Popup:** Zero-injection `WS_EX_TOPMOST` `Shell_TrayWnd` `WM_COPYDATA` proxy (`SendNotifyMessageW(TaskbarCreated)` + `ChangeWindowMessageFilterEx(WM_COPYDATA, MSGFLT_ALLOW)`) + `NotifyIconSettings` companion surfaces Steam, Discord, Telegram, Stream Deck, Logitech G HUB, Google Drive, Gemini, iFi, NVIDIA, Windows Security, and more with **real native right-click context menus** (`WM_RBUTTONUP`), crisp vector Direct2D overflow icons (`Chevron` / `Dots` / `Grid` / `Minimal`), a tighter compact overflow grid, and a **scrollable Customize Tray** (`WM_MOUSEWHEEL` + scrollbar + `▲ / ▼`) so every tray app can be set to **Pill / Popup / Hide**.
  - **App Dock Hover Live Window Previews & Multi-Window Picker (`preview_ui.rs`):** Hovering any running App Dock icon smoothly opens a 26 px Gaussian frosted-glass preview strip directly above the icon with **hardware-composited live Windows DWM thumbnails** (`DwmRegisterThumbnail`, 0% CPU!) for **every open window** of that app (e.g. multiple File Explorer or Firefox windows), subtle multi-window indicator ticks on the dock, click-to-focus/restore, and inline `×` close buttons.
  - **Skinned BloodShard Frosted-Glass Context Menu (`context_menu.rs`):** Replaces the legacy Win32 `TrackPopupMenu` with a native 26 px Gaussian-blurred right-click menu matching BloodShard's theme, accent, UI font, and button style.
  - **Per-Monitor 4-Edge Placement (`Bottom` | `Top` | `Left` | `Right`) & Smart Game Auto-Hide:** Every connected display can independently anchor its floating glass bar to the **Bottom**, **Top**, **Left**, or **Right** edge (persisted per monitor under `[monitor_edges]` in `config.toml`), with full vertical glass rails on `Left`/`Right` edges and automatic inward popover/preview/context-menu anchoring. Fullscreen game auto-hide hides **only** on the monitor running your game (`hide_only_game_monitor = true`), keeping BloodShard live with GPU temps, clock, audio, and apps on your side panel.
  - **One-Click "Fit Clear of Bar" Window Bumper (`apps.rs`):** Both the Central Pill Home Panel header (`Fit Clear` for the active window) and every running app's right-click App Dock menu (`Fit Clear of Bar`) cleanly resize/bump windows overlapping BloodShard's bar edge (such as Discord tiled on the bottom of a portrait side monitor) clear of the bar with zero taskbar reservation needed.
  - **Streamlined 6-Tab Customization Studio (`studio_ui.rs`):** Eliminated duplicate global shard toggles in favor of six crystal-clear tabs: **Appearance** (glass theme, accent, UI font, button style, blur & reactive glows), **Displays & Bars** (taskbar/monitor mode + unified selected-display pill toggles & `Bottom | Top | Left | Right` edge picker), **Motion**, **Widgets** (Central Pill clock & Day/Date, Tray overflow icon, Rig Telemetry & thermal thresholds, AI Limits), **Search & Capture** (hotkey, Win-key override, stash folder picker, indexing), and **Profiles & Edit**.
  - **Solo `Win`-Key BloodShard Search (`Alt+Space` / `Win` tap):** Zero-injection low-level keyboard hook uses the unassigned `0xE8` Start-Menu mask key (zero accidental screenshots or `F24` hotkey triggers!) to open BloodShard Search on a solo `Win` tap while leaving all `Win+<key>` shortcuts 100% untouched.
  - **Edge-to-Edge Full-Height Apps + Zero-Peek Taskbar Guard + Watchdog:** Releases Explorer's 48 px bottom strip so maximized apps go full height under the floating glass bar while locking out Explorer bottom-edge peek (`SetWinEventHook` + `EnableWindow(false)`). The 152 KB `bloodshard_watchdog.exe` (`0.00%` CPU) restores everything automatically on exit, crash, or hard-kill (`--try` for side-by-side preview, `--restore` / `.\scripts\restore-taskbar.ps1` anytime).
  - **Interactive Performance Popover & Tabbed Pill Home Panel:** Clicking CPU / RAM / GPU / NET opens a live 60-second area/line performance graph + grouped Top-3 apps (`×` kill + `>top`). Clicking the Central Pill opens the 3-tab Home Panel (`Sound Suite` | `Stash` | `Calendar`) with 1-click WASAPI output switching, per-app volume mixer, Audio-Reactive equalizer, and real OLE `DoDragDrop` screenshot snips.

## Building

Prerequisites on Windows 11 x64:
- [Blood v0.0.23+](https://github.com/anomalyco/blood) (`%USERPROFILE%\.blood\bin\blood.exe`)
- LLVM/Clang (`clang.exe` + `lld-link.exe`, e.g. `scoop install llvm`)
- Rust (`cargo` / `rustc`) + Visual Studio C++ Build Tools

Build `bloodshard_core.dll`, `bloodshard.exe`, and `bloodshard_watchdog.exe`, run all tests, and stage into `dist\`:

```powershell
.\build.ps1
```

## Running

```powershell
# Default: replaces Windows taskbar cleanly (backed by bloodshard_watchdog.exe)
.\dist\bloodshard.exe

# Safe side-by-side preview (leaves Windows taskbar visible)
.\dist\bloodshard.exe --try

# Stop cleanly (restores Windows taskbar automatically)
.\dist\bloodshard.exe --quit

# Emergency taskbar restore anytime
.\dist\bloodshard.exe --restore
# or:
.\scripts\restore-taskbar.ps1

# Preview & test flags
.\dist\bloodshard.exe --all-monitors
.\dist\bloodshard.exe --top
.\dist\bloodshard.exe --left
.\dist\bloodshard.exe --right
.\dist\bloodshard.exe --expand-pill
.\dist\bloodshard.exe --open-ai-popover --demo-ai
.\dist\bloodshard.exe --open-launcher --query ">top"
.\dist\bloodshard.exe --open-studio --studio-tab 1
.\dist\bloodshard.exe --open-edit-mode
.\dist\bloodshard.exe --version
```

## Inspiration & Credits

- **[Smooth (`fursonek/smooth`)](https://github.com/fursonek/smooth):** BloodShard was directly inspired by Smooth's gorgeous floating glass bar, dynamic pill, and `--try` preview ergonomics. BloodShard is an independent clean-room implementation written from scratch with a Blood core and a gamer-focused feature set — huge shout-out to the Smooth project for sparking the idea!
- **[Blood Programming Language](https://blood-lang.org/):** Powers `bloodshard_core.dll` (spring physics, non-reflow shard layouts, fuzzy search, glass palette math, and Edit Mode snapping).

## License

Released under the [MIT License](LICENSE). Feel free to fork, remix, and build your own take!
