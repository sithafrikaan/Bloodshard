# BloodShard v1.1.0

> **A gamer-first floating frosted-glass desktop shell, 180 Hz+ native VBlank spring engine, multi-monitor wallpaper collage & display suite, Control Center, Expanded Command Hub, supercharged Search Anything, clipboard manager, developer mini-suite, and AI MCP bridge for Windows 11 — powered by a pure [Blood](https://blood-lang.org/) core (`bloodshard_core.dll`, ABI v4) and a thin native Rust compositor host (`bloodshard.exe` + `152 KB` `bloodshard_watchdog.exe`).**
> Zero Electron. Zero DLL injection. Zero admin rights. 0.00% idle CPU. ~33 MB dual-monitor RAM. Crash-safe taskbar replacement with automatic watchdog recovery.

![BloodShard Floating Obsidian Glass Bar](showcase/assets/shot_hero_bar.jpg)

> **Inspired by [fursonek/smooth](https://github.com/fursonek/smooth) and [anomalyco/switchblade](https://github.com/anomalyco/switchblade)** — built 100% clean-room from scratch in [Blood](https://blood-lang.org/) + native Rust to unite floating Obsidian frosted-glass desktop bars, multi-monitor display & wallpaper control, instant answers & developer tools, and AI automation into one ultra-lightweight shell. See [showcase/index.html](showcase/index.html), [showcase/BloodShard_Sizzle_Reel.mp4](showcase/BloodShard_Sizzle_Reel.mp4), and [docs/PLUGINS.md](docs/PLUGINS.md).

## What's Inside BloodShard v1.1.0

### 1. Pure-Blood Core Engine (`bloodshard_core/`, ABI v4 — 55/55 Blood Tests)
- **`display_engine.blood`:** Bar-aware virtual monitor splitting (7 presets: `Off`, `50/50`, `70/30`, `3-Col`, `25/50/25`, `Top/Bottom`, `Quad 2×2` — automatically deducts BloodShard's 4-edge bar clearance so snapped windows never get covered!), magnetic window snapping solver, portrait/landscape wallpaper crop & bezel geometry (`Fill`/`Fit`/`Stretch`/`Center`/`Tile`/`Span`), and window auto-placement trigger matching.
- **`clipboard.blood`:** Password-manager & secret exclusion guard (blocks KeePass, Bitwarden, 1Password, CredentialUI, AWS/GitHub/Stripe/JWT/PEM secrets), clip classifier (`Text`/`Link`/`Color`/`JSON`), and text transforms (`UPPER`, `lower`, `Trim`, `Single-line`, `JSON Pretty`).
- **`answers.blood`:** Sub-millisecond World Timezones (`now in tokyo`, `3pm pst in gmt`), Hinnant leap-year Date Math (`days until dec 25`, `2 weeks from today`), gamer/dev Unit Conversions (`1000 mbps to mb/s`, `144 fps to ms`, `100 c to f`, `km/mi`, `kg/lb`, `GB/GiB`), and pure-Blood **OKLCH / HSL / RGB / HEX** color science (`oklch #E11D48`).
- **`devtools.blood`:** RFC 4122 **UUID v4** (`uuid`), Base64 (`b64` / `b64d`), URL codec (`urlenc` / `urldec`), Unix timestamp ↔ ISO-8601 (`ts`, `ts 1700000000`), JSON pretty-printer (`json {...}`), programmer radix converter (`hex 255`, `dec 0xDEAD`), and pure-Blood FIPS 180-4 **SHA-256** (`sha256 abc`, verified against NIST vectors).
- **`layout.blood`, `motion.blood`, `shapes.blood`, `launcher.blood`, `edit_mode.blood`, `shell_state.blood`:** Stationary non-reflow shard hover physics, silky damped springs, wallpaper-adaptive Dark/Light glass palette, Edit Mode magnetic snapping/fusing/nudging, multi-token fuzzy search with frecency, audio-reactive equalizer smoothing, and GPU thermal-breathing pulse.

### 2. Native Windows 11 Compositor, Command Hub & Display Suite (`bloodshard_win/` — 45/45 Rust Tests)
- **True 26 px Hardware Gaussian Frosted Glass & 180 Hz+ DWM VBlank Fluidity:** WinRT `Windows::UI::Composition` (`DWMWA_USE_HOSTBACKDROPBRUSH` + `CLSID_D2D1GaussianBlur`, `SPEED` optimization) + Direct2D + DirectWrite driven by a Dual-Mode `DwmFlush` VBlank pacer that locks interactive springs to your display's native refresh rate (60/120/144/180/240 Hz), drops background audio EQ to a lean ~35 fps cadence, and parks on a `Condvar` at **0.00% CPU** at rest.
- **Dedicated `Controls` Quick Settings Shard & Flyout (`quick_settings.rs`, `hub_ui.rs`):** Per-monitor toggleable Quick Settings glass capsule unfolding into 2×2 Hero Tiles (Live Ethernet/Wi-Fi speed, Bluetooth, inline 1-click WASAPI Sound Output switcher, 1-click Windows Power Plan cycler), wide tactile Master Volume capsule slider (+ optional 2nd OLED Dimmer or DDC/CI Monitor Brightness slider), 4×2 Quick Action Grid (Dark/Light, OLED Dimmer, Snip, Cursor Color Picker, Night Light, Mic Mute, Solo Comms, Display Cast), and Lock/Studio/Sleep footer.
- **Upgraded Taller Central Pill "Expanded Command Hub" & Animated Power Menu (`hub_ui.rs`, `media.rs`, `calendar_hub.rs`):** Custom Greeting Name header, live **GSMTC Album Artwork** + timeline progress Now Playing hero card (no timer clutter), **`Sound Suite` | `Stash` | `To-Do`** tabs (with classic Compact mode option in Studio), **Docked 7-Day Week Strip & Schedule Preview** (natural time quick-add opening pre-filled Google Calendar / Outlook Web + optional passive 30-minute read-only `.ics` sync paused while gaming), and a bottom-right **Animated Frosted-Glass Power Menu** (`Lock`, `Sleep`, `Sign Out`, 2-click safety-confirmed `Restart` & `Shut Down`, `Quit BloodShard`) with **4 selectable vector icon styles** (`Classic`, `Bolt`, `Ring`, `Minimal`).
- **Per-Monitor 4-Edge Bars & Smart Game Auto-Hide:** Anchor any connected monitor independently to `Bottom`, `Top`, `Left`, or `Right` (full vertical glass rails). Fullscreen game auto-hide hides **only** on the monitor running your game (`hide_only_game_monitor = true`), keeping live GPU temps, audio, clock, and apps visible on your side panel.
- **Per-Monitor Multi-Panel Wallpaper Collage Engine & Anti-Reset Guard (`wallpaper_engine.rs`):** COM `IDesktopWallpaper` + WIC pre-rendered per-monitor wallpapers supporting **1 to 5 independent panels per monitor** (vertical or horizontal split — ideal for stacking landscape images cleanly on portrait side panels or ultra-wides) with Seam Blend (`Hard`, `Soft Fade`, `Glass Gap`), live preview thumbnails in Studio, Fit modes, Color Filters (`Grayscale`/`Sepia`/`Night Dim`/`High Contrast`), Zoom/Brightness/Contrast, folder slideshows, instant live glass-tint resync, and automatic recovery after `WM_DISPLAYCHANGE`, session unlock (`WTS_SESSION_UNLOCK`), or sleep wake (`WM_POWERBROADCAST`).
- **Bar-Aware Magnetic Window Snapping, Window Profiles & OLED Monitor Dimmer (`window_mgr.rs`, `monitor_fader.rs`):** Zero-idle-CPU `SetWinEventHook` snapping & auto-placement triggers, Search quick commands (`>snap`, `>next mon`, `>center`, `>ontop`, `>trans`, `>layout save/restore`, `>disp save/apply`, `>dim`), and a click-through OLED Inactive Monitor Dimmer that **never** dims an active fullscreen game monitor.
- **Zero-Polling Clipboard History & On-Demand Live Web Tools (`clipboard_mgr.rs`, `live_tools.rs`):** `AddClipboardFormatListener` (`>clip` + opt-in `Win+V`) with Paste Queue & transforms, plus strictly on-demand WinHTTP tools: Currency FX (`100 usd to zar`), Weather (`weather cape town`), Dictionary (`define serendipity`), Translator (`tr es hello`), and Cloudflare Speedtest (`>speed`).
- **Unified 7-Tab Obsidian Customization Studio (`studio_ui.rs`):** Includes the **Interactive Obsidian Glass Monitor Canvas** in **Displays & Bars** (click displays to edit bar edge, virtual split gridlines, live Hz & orientation, magnetic snap & OLED dimmer) and the dedicated **Wallpapers** tab!
- **Extensions, Sandboxed Plugins, `bloodshard ctl` & `bloodshard mcp` (`plugins.rs`, `ctl_mcp.rs`):** Hot-reloaded TOML extensions, sandboxed out-of-process JSON-stdio plugins, a local Named Pipe CLI (`bloodshard ctl status|theme|accent|profile|dim|notify|...`), and a built-in stdio JSON-RPC 2.0 MCP server (`bloodshard mcp`) for AI assistants. See [docs/PLUGINS.md](docs/PLUGINS.md).

## Building

Prerequisites on Windows 11 x64:
- [Blood v0.0.23+](https://github.com/anomalyco/blood) (`%USERPROFILE%\.blood\bin\blood.exe`)
- LLVM/Clang (`clang.exe` + `lld-link.exe`, e.g. `scoop install llvm`)
- Rust (`cargo` / `rustc`) + Visual Studio C++ Build Tools

Build `bloodshard_core.dll`, `bloodshard.exe`, and `bloodshard_watchdog.exe`, run all 100 unit tests (55 Blood + 45 Rust), and stage into `dist\`:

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

# Script & AI Control Bridge
.\dist\bloodshard.exe ctl status
.\dist\bloodshard.exe ctl theme dark
.\dist\bloodshard.exe ctl dim toggle
.\dist\bloodshard.exe mcp

# Preview & inspection flags
.\dist\bloodshard.exe --expand-pill                  # Open Expanded Command Hub
.\dist\bloodshard.exe --open-power-menu              # Open Hub with animated Power Menu
.\dist\bloodshard.exe --open-controls                # Open Quick Settings Control Center
.\dist\bloodshard.exe --open-studio --studio-tab 1   # Displays & Interactive Monitor Canvas
.\dist\bloodshard.exe --open-studio --studio-tab 6   # Per-Monitor Wallpaper Collage Studio
.\dist\bloodshard.exe --open-launcher --query "sha256 bloodshard"
.\dist\bloodshard.exe --open-launcher --query ">clip "
.\dist\bloodshard.exe --version
```

## Inspiration & Credits

- **[Smooth (`fursonek/smooth`)](https://github.com/fursonek/smooth):** Sparked BloodShard's floating frosted-glass bar, dynamic pill, and `--try` ergonomics.
- **[Switchblade (`anomalyco/switchblade`)](https://github.com/anomalyco/switchblade):** Inspired BloodShard v1.0's clean-room Search power-ups (clipboard history + paste queue, instant answers, developer mini-suite, live web tools, extensions/plugins, and `ctl`/`mcp` automation bridge).
- **[Blood Programming Language](https://blood-lang.org/):** Powers `bloodshard_core.dll` (ABI v4: display & wallpaper geometry, spring physics, clipboard privacy guard, instant answers, SHA-256/DevTools, fuzzy search, glass palette math, and Edit Mode snapping).

## License

Released under the [MIT License](LICENSE). Feel free to fork, remix, and build your own take!
