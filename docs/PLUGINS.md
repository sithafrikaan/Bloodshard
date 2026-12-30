# BloodShard v1.0 — Extensions, Sandboxed Plugins, `ctl` CLI & MCP AI Bridge

BloodShard v1.0 ships three clean-room, zero-injection extensibility surfaces — 100% anti-cheat safe, zero admin rights required, and 0.00% idle CPU at rest.

---

## 1. Hot-Reloaded TOML Extensions (Zero Code Required)

Drop any `.toml` file into `%LOCALAPPDATA%\BloodShard\extensions\`. BloodShard automatically creates a starter `quicklinks.toml` on first launch and hot-reloads changes every ~10 seconds.

```toml
# %LOCALAPPDATA%\BloodShard\extensions\my_links.toml

# Parameterized quicklink (type "docs <query>" in BloodShard Search)
[[entry]]
title = "Rust Std Docs"
subtitle = "Quicklink: type 'docs <symbol>'"
keywords = "rust stdlib documentation"
trigger = "docs"
url = "https://doc.rust-lang.org/std/?search={query}"

# Static launch command (searchable by title & keywords)
[[entry]]
title = "GitHub Dashboard"
subtitle = "Open GitHub in browser"
keywords = "github repos notifications"
trigger = ""
url = "https://github.com/"
```

---

## 2. Sandboxed Out-of-Process Plugins (JSON over Stdio)

For custom computed cards, place a subfolder inside `%LOCALAPPDATA%\BloodShard\plugins\<name>\` containing `plugin.toml` and any executable (Rust, Blood, Go, Python wrapper, etc.):

```toml
# %LOCALAPPDATA%\BloodShard\plugins\hello\plugin.toml
name = "Hello"
trigger = "hello"
description = "Demo sandboxed BloodShard plugin"
executable = "hello_plugin.exe"
timeout_ms = 2000
```

**Protocol:**
1. BloodShard spawns `executable` out-of-process (never DLL-injected!) with a strict timeout (`250..5000 ms`).
2. BloodShard writes one JSON line to **stdin**:
   ```json
   {"query": "world"}
   ```
3. The plugin writes one JSON object to **stdout**:
   ```json
   {
     "badge": "HELLO",
     "title": "Hello, world!",
     "subtitle": "Returned from sandboxed stdio plugin · Enter to copy",
     "copy_value": "Hello, world!"
   }
   ```

---

## 3. `bloodshard ctl` Local Control CLI

BloodShard listens on a local, user-scoped Windows Named Pipe (`\\.\pipe\BloodShardCtl_<username>`) with 0.00% idle CPU. Script your desktop shell from PowerShell, Stream Deck, AutoHotkey, or build hooks:

```powershell
# Inspect live shell status (monitors, theme, accent, profile, dimmer, clips, extensions)
.\dist\bloodshard.exe ctl status

# Theme & live accent control
.\dist\bloodshard.exe ctl theme dark
.\dist\bloodshard.exe ctl theme light
.\dist\bloodshard.exe ctl accent "#06B6D4"

# Profiles, displays, wallpapers & OLED dimmer
.\dist\bloodshard.exe ctl profile Gaming
.\dist\bloodshard.exe ctl display-profile "Display Setup 1"
.\dist\bloodshard.exe ctl wallpaper-apply
.\dist\bloodshard.exe ctl wallpaper-next
.\dist\bloodshard.exe ctl dim toggle

# Audio & Dynamic Pill notifications
.\dist\bloodshard.exe ctl audio Headset
.\dist\bloodshard.exe ctl mute
.\dist\bloodshard.exe ctl notify "Build Complete" "0 warnings · 93 tests passed"
.\dist\bloodshard.exe ctl search ">clip "
```

---

## 4. `bloodshard mcp` Built-In Model Context Protocol (MCP) Server

Run `bloodshard.exe mcp` as a stdio JSON-RPC 2.0 MCP server so AI assistants (Claude Desktop, Antigravity, Cursor, etc.) can inspect and control BloodShard safely through typed tools:

```json
{
  "mcpServers": {
    "bloodshard": {
      "command": "D:\\AI\\AntiGravity\\BloodShard\\dist\\bloodshard.exe",
      "args": ["mcp"]
    }
  }
}
```

### Exposed MCP Tools (8)
| Tool | Description |
|---|---|
| `bloodshard_status` | Live shell status JSON (monitors, theme, accent, profile, dimmer, clipboard & extension counts) |
| `bloodshard_set_theme` | Switch between `dark` and `light` frosted glass |
| `bloodshard_set_accent` | Apply any `#RRGGBB` accent color live |
| `bloodshard_switch_profile` | Switch BloodShard visual/layout profile (`Default`, `Work`, `Gaming`, `Minimal`, custom) |
| `bloodshard_set_monitor_dimmer` | Set OLED Inactive Monitor Dimmer (`on` / `off` / `toggle`) |
| `bloodshard_apply_wallpapers` | Re-apply configured per-monitor wallpapers & resync glass tint (optional `advance_slide`) |
| `bloodshard_notify_pill` | Push a live notification banner into BloodShard's central Dynamic Pill |
| `bloodshard_open_search` | Open Search Anything with an optional initial query |
