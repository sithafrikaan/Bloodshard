# BloodShard v1.2.0

> **A gamer-first floating frosted-glass desktop shell, 180 Hz+ native VBlank spring engine, interactive First-Time Setup Wizard, Control Center, Expanded Command Hub, multi-monitor wallpaper collage & display suite, supercharged Search Anything, clipboard manager, developer mini-suite, and AI MCP bridge for Windows 11 — powered by a pure [Blood](https://blood-lang.org/) core (`bloodshard_core.dll`, ABI v4) and a thin native Rust compositor host (`bloodshard.exe` + `152 KB` `bloodshard_watchdog.exe`).**
> Zero Electron. Zero DLL injection. Zero admin rights. 0.00% idle CPU. ~31 MB dual-monitor RAM. Crash-safe taskbar replacement with automatic watchdog recovery.

![BloodShard v1.2.0 Floating Obsidian Glass Bar](showcase/assets/shot_hero_bar.jpg)

> **Inspired by [fursonek/smooth](https://github.com/fursonek/smooth) and [anomalyco/switchblade](https://github.com/anomalyco/switchblade)** — built 100% clean-room from scratch in [Blood](https://blood-lang.org/) + native Rust to unite floating Obsidian frosted-glass desktop bars, interactive first-run onboarding, multi-monitor display & wallpaper control, instant answers & developer tools, and AI automation into one ultra-lightweight shell. See [showcase/index.html](showcase/index.html), [showcase/BloodShard_Sizzle_Reel.mp4](showcase/BloodShard_Sizzle_Reel.mp4), and [docs/PLUGINS.md](docs/PLUGINS.md).

---

## Visual Tour

### First-Time Setup ("Forge Your Shell")
A dedicated 180 Hz frosted-glass onboarding wizard where **your actual live desktop bar builds itself shard by shard in real time** — starting with a breathing crystal welcome & live greeting preview, launching your Central Pill down onto the bar, forging shards live with presets, dialing in your glass/accent/icons, configuring multi-monitor edges & Watchdog taskbar safety, and finishing with an animated 4-card feature tour & celebration ripple. Drops to **0 KB RAM** once closed (re-runnable anytime via `--setup` or **Studio → Profiles & Edit**).

| Welcome & Live Arrival Beacon | Animated Feature Tour & Forged Bar |
| :---: | :---: |
| ![First-Time Setup Welcome](showcase/assets/shot_v12_onboarding.jpg) | ![First-Time Setup Tour](showcase/assets/shot_v12_onboarding_tour.jpg) |

### Expanded Command Hub, Animated Power Menu & Controls Center
- **Taller Central Pill ("Expanded Command Hub"):** Custom greeting header, live **GSMTC Album Artwork** + timeline progress Now Playing card (zero timer bloat), **`Sound Suite` | `Stash` | `To-Do`** tabs (with classic Compact mode in Studio), **Docked 7-Day Week Strip & Schedule Preview** (natural quick-add opening pre-filled Google Calendar / Outlook Web + optional passive 30-minute `.ics` sync paused in games), and a bottom-right **180 Hz Animated Power Menu** (`Lock`, `Sleep`, `Sign Out`, 2-click safety-confirmed `Restart` & `Shut Down`, `Quit BloodShard`) with **4 selectable vector icon styles** (`Classic`, `Bolt`, `Ring`, `Minimal`).
- **Dedicated `Controls` Quick Settings Shard:** Unfolds cleanly into 2×2 Hero Tiles (Ethernet/Wi-Fi speed, Bluetooth, inline 1-click WASAPI Sound Output switcher, 1-click Windows Power Plan switcher), wide Master Volume slider (+ optional 2nd OLED Dimmer or DDC/CI Brightness slider), and a 4×2 Quick Action Grid (Dark/Light, OLED Dimmer, Snip, Cursor Color Picker, Night Light, Mic Mute, Solo Comms, Display Cast).

| Expanded Command Hub & Animated Power Menu | Dedicated Controls Quick Settings Flyout |
| :---: | :---: |
| ![Expanded Command Hub and Power Menu](showcase/assets/shot_v12_command_hub.jpg) | ![Controls Quick Settings Flyout](showcase/assets/shot_v12_controls.jpg) |

### Search Anything, Live DevTools & Rig Telemetry
Sub-millisecond pure-Blood fuzzy search across Steam/Epic/GOG/Xbox games, UWP & Start Menu apps, Windows Settings, live windows, Voidtools Everything IPC, zero-polling Clipboard History (`>clip`), Top-5 process killer (`>top`), on-demand Weather/FX/Speedtest, and pure-Blood **FIPS 180-4 SHA-256**, **UUID v4**, **OKLCH/HEX Color Swatches**, Timezones & Unit Conversions — automatically suppressed while playing fullscreen games.

| Pure-Blood Search & DevTools (SHA-256) | Live Rig Telemetry & Performance Popover |
| :---: | :---: |
| ![Search Anything DevTools](showcase/assets/shot_v12_search_devtools.jpg) | ![Rig Telemetry Popover](showcase/assets/shot_perf_popover.jpg) |

### Unified 7-Tab Obsidian Studio, Interactive Monitor Canvas & 1–5 Panel Wallpaper Collages
Configure every monitor independently (`Bottom`, `Top`, `Left`, `Right` vertical glass rails), choose per-monitor shards, set virtual split zones (7 presets), toggle **Magnetic Window Snapping** & **OLED Inactive Monitor Dimmer**, or assemble crisp **1–5 panel per-monitor wallpaper collages** (with live drag-to-pan preview, Flush / Obsidian Gap / Soft Blend seams, filters, slideshows, and Anti-Reset Guard).

| Displays & Interactive Monitor Canvas | 1–5 Panel Multi-Monitor Wallpaper Studio |
| :---: | :---: |
| ![Displays and Interactive Monitor Canvas](showcase/assets/shot_v12_studio_displays.jpg) | ![Multi-Panel Wallpaper Collage Studio](showcase/assets/shot_v12_studio_wallpapers.jpg) |

### Live DWM Hover Previews, Native Tray Menus, Edit Mode & 4-Edge Rails
Hover any running App Dock icon for live hardware Windows DWM thumbnails (`DwmRegisterThumbnail`, 0% CPU), right-click Steam/Discord/tray apps for their real native context menus, drag & magnetically fuse shards in **Edit Mode**, or dock vertical glass rails on portrait side displays.

| Live DWM Window Previews | Skinned Glass Context Menu | Interactive Edit Mode |
| :---: | :---: | :---: |
| ![Live DWM Window Preview Strip](showcase/assets/shot_preview_strip.jpg) | ![Skinned Frosted Glass Context Menu](showcase/assets/shot_context_menu.jpg) | ![Interactive Edit Mode with Snap Guides](showcase/assets/shot_edit_mode.jpg) |

---

## Architecture — Pure Blood Core + Thin Native Rust Host

### 1. Pure-Blood Core Engine (`bloodshard_core/`, ABI v4 — 55/55 Blood Tests)
- **`display_engine.blood`:** Bar-aware virtual monitor splitting (7 presets automatically deducting 4-edge bar clearance), magnetic window snapping solver, portrait/landscape wallpaper crop & bezel geometry, and window auto-placement triggers.
- **`clipboard.blood`:** Password-manager & secret exclusion guard (KeePass, Bitwarden, 1Password, AWS/GitHub/Stripe/JWT/PEM secrets), clip classifier (`Text`/`Link`/`Color`/`JSON`), and text transforms.
- **`answers.blood`:** Sub-millisecond World Timezones (`now in tokyo`), Hinnant leap-year Date Math (`days until dec 25`), gamer/dev Unit Conversions (`144 fps to ms`, `1000 mbps to mb/s`), and pure-Blood **OKLCH / HSL / RGB / HEX** color science.
- **`devtools.blood`:** RFC 4122 **UUID v4** (`uuid`), Base64, URL codec, Unix timestamp ↔ ISO-8601, JSON pretty-printer, radix converter (`hex 255`), and NIST-verified pure-Blood **SHA-256** (`sha256 bloodshard`).
- **`layout.blood`, `motion.blood`, `shapes.blood`, `launcher.blood`, `edit_mode.blood`, `shell_state.blood`:** Stationary non-reflow shard hover physics, damped springs, wallpaper-adaptive Dark/Light glass palette, Edit Mode magnetic snapping/fusing/nudging, fuzzy search with frecency, audio-reactive equalizer smoothing, and GPU thermal-breathing pulse.

### 2. Native Windows 11 Compositor & Shell Suite (`bloodshard_win/` — 47/47 Rust Tests)
- **True 26 px Hardware Gaussian Frosted Glass & 180 Hz+ DWM VBlank Pacing:** WinRT `Windows::UI::Composition` (`DWMWA_USE_HOSTBACKDROPBRUSH` + `CLSID_D2D1GaussianBlur`, `SPEED` optimization) driven by a Dual-Mode `DwmFlush` VBlank pacer locking interactive springs to native monitor refresh (up to 180/240 Hz), dropping ambient audio EQ to ~35 fps, and parking on a `Condvar` at **0.00% CPU** at rest.
- **Per-Monitor 4-Edge Bars & Smart Game Auto-Hide:** Anchor each display independently to `Bottom`, `Top`, `Left`, or `Right`. Fullscreen game auto-hide hides **only** on the monitor running your game (`hide_only_game_monitor = true`), keeping live GPU temps, audio, clock, and apps visible on your side panel.
- **Extensions, Sandboxed Plugins, `bloodshard ctl` & `bloodshard mcp` (`plugins.rs`, `ctl_mcp.rs`):** Hot-reloaded TOML extensions, sandboxed out-of-process JSON-stdio plugins, a local Named Pipe CLI (`bloodshard ctl status|theme|accent|profile|dim|notify|...`), and a built-in stdio JSON-RPC 2.0 MCP server (`bloodshard mcp`) for AI assistants. See [docs/PLUGINS.md](docs/PLUGINS.md).

---

## Building

Prerequisites on Windows 11 x64:
- [Blood v0.0.23+](https://github.com/anomalyco/blood) (`%USERPROFILE%\.blood\bin\blood.exe`)
- LLVM/Clang (`clang.exe` + `lld-link.exe`, e.g. `scoop install llvm`)
- Rust (`cargo` / `rustc`) + Visual Studio C++ Build Tools

Build `bloodshard_core.dll`, `bloodshard.exe`, and `bloodshard_watchdog.exe`, run all **102 unit tests** (55 Blood + 47 Rust), and stage into `dist\`:

```powershell
.\build.ps1
```

## Running

```powershell
# Default: replaces Windows taskbar cleanly (backed by 152 KB bloodshard_watchdog.exe)
.\dist\bloodshard.exe

# Safe side-by-side preview (leaves Windows taskbar visible)
.\dist\bloodshard.exe --try

# Launch the interactive First-Time Setup Wizard anytime
.\dist\bloodshard.exe --setup

# Stop cleanly (restores Windows taskbar automatically)
.\dist\bloodshard.exe --quit

# Emergency taskbar restore anytime
.\dist\bloodshard.exe --restore

# Script & AI Control Bridge
.\dist\bloodshard.exe ctl status
.\dist\bloodshard.exe ctl theme dark
.\dist\bloodshard.exe ctl dim toggle
.\dist\bloodshard.exe mcp

# Direct inspection & preview flags
.\dist\bloodshard.exe --expand-pill                  # Expanded Command Hub
.\dist\bloodshard.exe --open-power-menu              # Hub + Animated Power Menu
.\dist\bloodshard.exe --open-controls                # Quick Settings Control Center
.\dist\bloodshard.exe --open-studio --studio-tab 1   # Displays & Interactive Monitor Canvas
.\dist\bloodshard.exe --open-studio --studio-tab 6   # 1–5 Panel Wallpaper Collage Studio
.\dist\bloodshard.exe --open-launcher --query "sha256 bloodshard"
.\dist\bloodshard.exe --open-launcher --query ">clip "
.\dist\bloodshard.exe --version
```

## Inspiration & Credits

- **[Smooth (`fursonek/smooth`)](https://github.com/fursonek/smooth):** Sparked BloodShard's floating frosted-glass bar, dynamic pill, Control Center ergonomics, and `--try` preview workflow.
- **[Switchblade (`anomalyco/switchblade`)](https://github.com/anomalyco/switchblade):** Inspired BloodShard's clean-room Search power-ups (clipboard history + paste queue, instant answers, developer mini-suite, live web tools, extensions/plugins, and `ctl`/`mcp` automation bridge).
- **[Blood Programming Language](https://blood-lang.org/):** Powers `bloodshard_core.dll` (ABI v4: display & wallpaper geometry, spring physics, clipboard privacy guard, instant answers, SHA-256/DevTools, fuzzy search, glass palette math, and Edit Mode snapping).

## License

Released under the [MIT License](LICENSE). Feel free to fork, remix, and build your own take!
