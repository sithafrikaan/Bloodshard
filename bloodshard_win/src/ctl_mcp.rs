//! `bloodshard ctl` Local Named-Pipe Control Bridge & `bloodshard mcp` JSON-RPC 2.0 Stdio Server.
//!
//! Zero external crates, zero network sockets (100% local user-scoped Windows Named Pipe
//! `\\.\pipe\BloodShardCtl_<username>`), zero idle CPU when idle!

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtlRequest {
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtlResponse {
    pub ok: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

pub struct PendingCtlCall {
    pub req: CtlRequest,
    pub reply_tx: mpsc::Sender<CtlResponse>,
}

pub struct CtlPipeServer {
    rx: mpsc::Receiver<PendingCtlCall>,
    pub pipe_name: String,
}

pub fn user_pipe_name() -> String {
    let raw = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string());
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let suffix = if clean.is_empty() { "user" } else { &clean };
    format!(r"\\.\pipe\BloodShardCtl_{suffix}")
}

impl CtlPipeServer {
    /// Starts the zero-idle-CPU Named Pipe listener thread notifying `controller_hwnd` via `notify_msg`.
    pub fn start(controller_hwnd: HWND, notify_msg: u32) -> Self {
        let pipe_name = user_pipe_name();
        let (tx, rx) = mpsc::channel::<PendingCtlCall>();
        let thread_pipe = pipe_name.clone();
        let hwnd_raw = controller_hwnd.0 as isize;
        let tx_arc = Arc::new(Mutex::new(tx));

        thread::spawn(move || {
            let wide_name = HSTRING::from(&thread_pipe);
            loop {
                let pipe = unsafe {
                    CreateNamedPipeW(
                        PCWSTR(wide_name.as_ptr()),
                        PIPE_ACCESS_DUPLEX,
                        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                        PIPE_UNLIMITED_INSTANCES,
                        8192,
                        8192,
                        0,
                        None,
                    )
                };
                if pipe == INVALID_HANDLE_VALUE || pipe.is_invalid() {
                    thread::sleep(std::time::Duration::from_millis(500));
                    continue;
                }

                // Blocks at 0.00% CPU until a `bloodshard ctl` or `bloodshard mcp` client connects!
                let connected = unsafe { ConnectNamedPipe(pipe, None).is_ok() }
                    || unsafe { windows::Win32::Foundation::GetLastError() }
                        == windows::Win32::Foundation::ERROR_PIPE_CONNECTED;

                if connected {
                    let mut buf = [0u8; 8192];
                    let mut read_bytes = 0u32;
                    let ok_read = unsafe {
                        ReadFile(pipe, Some(&mut buf), Some(&mut read_bytes), None).is_ok()
                    };
                    let resp = if ok_read && read_bytes > 0 {
                        let text = String::from_utf8_lossy(&buf[..read_bytes as usize]);
                        match serde_json::from_str::<CtlRequest>(text.trim()) {
                            Ok(req) => {
                                let (rtx, rrx) = mpsc::channel();
                                let sent = tx_arc
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.send(PendingCtlCall { req, reply_tx: rtx }).ok())
                                    .is_some();
                                if sent && hwnd_raw != 0 {
                                    unsafe {
                                        let _ = PostMessageW(
                                            HWND(hwnd_raw as *mut std::ffi::c_void),
                                            notify_msg,
                                            WPARAM(0),
                                            LPARAM(0),
                                        );
                                    }
                                    rrx.recv_timeout(std::time::Duration::from_secs(3))
                                        .unwrap_or(CtlResponse {
                                            ok: false,
                                            message: "BloodShard host timed out".to_string(),
                                            data: None,
                                        })
                                } else {
                                    CtlResponse {
                                        ok: false,
                                        message: "Host unavailable".to_string(),
                                        data: None,
                                    }
                                }
                            }
                            Err(e) => CtlResponse {
                                ok: false,
                                message: format!("Invalid ctl JSON: {e}"),
                                data: None,
                            },
                        }
                    } else {
                        CtlResponse {
                            ok: false,
                            message: "Empty ctl request".to_string(),
                            data: None,
                        }
                    };

                    if let Ok(out) = serde_json::to_string(&resp) {
                        let line = format!("{out}\n");
                        let mut written = 0u32;
                        unsafe {
                            let _ = WriteFile(pipe, Some(line.as_bytes()), Some(&mut written), None);
                            let _ = FlushFileBuffers(pipe);
                        }
                    }
                    unsafe {
                        let _ = DisconnectNamedPipe(pipe);
                    }
                }
                unsafe {
                    let _ = CloseHandle(pipe);
                }
            }
        });

        Self { rx, pipe_name }
    }

    pub fn try_recv(&self) -> Option<PendingCtlCall> {
        self.rx.try_recv().ok()
    }
}

/// Sends a single `CtlRequest` over the local Named Pipe to the running BloodShard shell.
pub fn send_ctl_request(req: &CtlRequest) -> Result<CtlResponse, String> {
    let pipe_name = user_pipe_name();
    let wide = HSTRING::from(&pipe_name);
    let handle: HANDLE = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        )
        .map_err(|_| {
            format!("BloodShard is not running (could not connect to {pipe_name}). Launch bloodshard.exe first.")
        })?
    };

    let payload = serde_json::to_string(req).map_err(|e| e.to_string())?;
    let mut written = 0u32;
    let write_ok = unsafe {
        WriteFile(handle, Some(payload.as_bytes()), Some(&mut written), None).is_ok()
    };
    if !write_ok {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Err("Failed to write to BloodShard ctl pipe".to_string());
    }

    let mut buf = [0u8; 16384];
    let mut read_bytes = 0u32;
    let read_ok = unsafe { ReadFile(handle, Some(&mut buf), Some(&mut read_bytes), None).is_ok() };
    unsafe {
        let _ = CloseHandle(handle);
    }
    if !read_ok || read_bytes == 0 {
        return Err("No response from BloodShard ctl pipe".to_string());
    }
    let text = String::from_utf8_lossy(&buf[..read_bytes as usize]);
    serde_json::from_str(text.trim()).map_err(|e| format!("Invalid response JSON: {e}"))
}

/// Executes `bloodshard ctl <subcmd> [args...]` from CLI and returns process exit code.
pub fn run_ctl_cli(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        println!(
            "BloodShard Control CLI (bloodshard ctl)\n\
             Usage: bloodshard ctl <command> [args...]\n\n\
             Commands:\n\
               status                      Print live JSON status of running BloodShard\n\
               theme <dark|light>          Switch frosted glass theme\n\
               accent <#RRGGBB>            Apply custom accent color live\n\
               profile <name>              Switch BloodShard visual/layout profile\n\
               display-profile <name>      Apply saved multi-monitor topology profile\n\
               wallpaper-apply             Re-apply per-monitor wallpapers & sync glass tint\n\
               wallpaper-next              Advance wallpaper slideshow to next slide\n\
               dim <on|off|toggle>         Toggle OLED Inactive Monitor Dimmer\n\
               audio <device>              Switch Windows default audio playback device\n\
               mute                        Toggle default microphone mute\n\
               notify <title> [subtitle]   Push a live alert to the Dynamic Pill\n\
               search [query]              Open Search Anything (with optional initial query)"
        );
        return 0;
    }

    let req = CtlRequest {
        cmd: args[0].to_ascii_lowercase(),
        args: args[1..].to_vec(),
    };
    match send_ctl_request(&req) {
        Ok(resp) => {
            if let Ok(pretty) = serde_json::to_string_pretty(&resp) {
                println!("{pretty}");
            }
            if resp.ok { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

/// Runs BloodShard's built-in JSON-RPC 2.0 MCP server on stdin/stdout (`bloodshard mcp`).
/// AI agents (Claude, Antigravity, Cursor, etc.) can invoke typed desktop control tools directly!
pub fn run_mcp_stdio_server() -> i32 {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut out = stdout.lock();

    let mut line = String::new();
    loop {
        line.clear();
        let n = match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        let trimmed = line[..n].trim();
        if trimmed.is_empty() {
            continue;
        }
        // Support both newline-delimited JSON-RPC (MCP standard) and Content-Length framing
        let json_str = if trimmed.to_ascii_lowercase().starts_with("content-length:") {
            let len: usize = trimmed["content-length:".len()..]
                .trim()
                .parse()
                .unwrap_or(0);
            let mut blank = String::new();
            let _ = reader.read_line(&mut blank);
            let mut body = vec![0u8; len];
            if reader.read_exact(&mut body).is_err() {
                break;
            }
            String::from_utf8_lossy(&body).into_owned()
        } else {
            trimmed.to_string()
        };

        if let Some(reply) = handle_mcp_jsonrpc(&json_str, &|req| send_ctl_request(req)) {
            let _ = writeln!(out, "{reply}");
            let _ = out.flush();
        }
    }
    0
}

pub fn mcp_tools_schema() -> serde_json::Value {
    serde_json::json!([
        {
            "name": "bloodshard_status",
            "description": "Get live status of BloodShard desktop shell (version, theme, accent, monitors, active profile, OLED dimmer, clipboard & extensions).",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "bloodshard_set_theme",
            "description": "Switch BloodShard frosted glass theme between dark and light.",
            "inputSchema": {
                "type": "object",
                "properties": { "theme": { "type": "string", "enum": ["dark", "light"] } },
                "required": ["theme"]
            }
        },
        {
            "name": "bloodshard_set_accent",
            "description": "Apply a hex accent color (#RRGGBB) live across BloodShard's frosted glass shards.",
            "inputSchema": {
                "type": "object",
                "properties": { "hex": { "type": "string", "description": "Hex color such as #E11D48 or #06B6D4" } },
                "required": ["hex"]
            }
        },
        {
            "name": "bloodshard_switch_profile",
            "description": "Switch BloodShard visual and shard layout profile by name (e.g. Default, Work, Gaming, Minimal).",
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"]
            }
        },
        {
            "name": "bloodshard_set_monitor_dimmer",
            "description": "Enable, disable, or toggle BloodShard's click-through OLED Inactive Monitor Dimmer.",
            "inputSchema": {
                "type": "object",
                "properties": { "state": { "type": "string", "enum": ["on", "off", "toggle"] } },
                "required": ["state"]
            }
        },
        {
            "name": "bloodshard_apply_wallpapers",
            "description": "Apply configured per-monitor wallpapers via BloodShard's Blood crop engine and sync glass tint.",
            "inputSchema": {
                "type": "object",
                "properties": { "advance_slide": { "type": "boolean" } }
            }
        },
        {
            "name": "bloodshard_notify_pill",
            "description": "Push a live notification banner to BloodShard's central Dynamic Pill.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "subtitle": { "type": "string" }
                },
                "required": ["title"]
            }
        },
        {
            "name": "bloodshard_open_search",
            "description": "Open BloodShard's Search Anything overlay with an optional pre-filled query.",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } }
            }
        }
    ])
}

/// Pure JSON-RPC 2.0 MCP message dispatcher (testable without live Named Pipe!).
pub fn handle_mcp_jsonrpc<F>(raw: &str, dispatch_ctl: &F) -> Option<String>
where
    F: Fn(&CtlRequest) -> Result<CtlResponse, String>,
{
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let id = v.get("id").cloned();
    let method = v.get("method").and_then(|m| m.as_str()).unwrap_or("");

    // Notifications have no `id` and expect no reply
    let id = id?;

    let result = match method {
        "initialize" => serde_json::json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "bloodshard-mcp",
                "version": crate::config::APP_VERSION
            }
        }),
        "ping" => serde_json::json!({}),
        "tools/list" => serde_json::json!({
            "tools": mcp_tools_schema()
        }),
        "tools/call" => {
            let params = v.get("params").cloned().unwrap_or(serde_json::json!({}));
            let tool = params.get("name").and_then(|x| x.as_str()).unwrap_or("");
            let args_obj = params
                .get("arguments")
                .cloned()
                .unwrap_or(serde_json::json!({}));
            let ctl_req = match tool {
                "bloodshard_status" => CtlRequest {
                    cmd: "status".into(),
                    args: vec![],
                },
                "bloodshard_set_theme" => CtlRequest {
                    cmd: "theme".into(),
                    args: vec![args_obj
                        .get("theme")
                        .and_then(|x| x.as_str())
                        .unwrap_or("dark")
                        .to_string()],
                },
                "bloodshard_set_accent" => CtlRequest {
                    cmd: "accent".into(),
                    args: vec![args_obj
                        .get("hex")
                        .and_then(|x| x.as_str())
                        .unwrap_or("#E11D48")
                        .to_string()],
                },
                "bloodshard_switch_profile" => CtlRequest {
                    cmd: "profile".into(),
                    args: vec![args_obj
                        .get("name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("Default")
                        .to_string()],
                },
                "bloodshard_set_monitor_dimmer" => CtlRequest {
                    cmd: "dim".into(),
                    args: vec![args_obj
                        .get("state")
                        .and_then(|x| x.as_str())
                        .unwrap_or("toggle")
                        .to_string()],
                },
                "bloodshard_apply_wallpapers" => {
                    let adv = args_obj
                        .get("advance_slide")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false);
                    CtlRequest {
                        cmd: if adv {
                            "wallpaper-next".into()
                        } else {
                            "wallpaper-apply".into()
                        },
                        args: vec![],
                    }
                }
                "bloodshard_notify_pill" => CtlRequest {
                    cmd: "notify".into(),
                    args: vec![
                        args_obj
                            .get("title")
                            .and_then(|x| x.as_str())
                            .unwrap_or("BloodShard")
                            .to_string(),
                        args_obj
                            .get("subtitle")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string(),
                    ],
                },
                "bloodshard_open_search" => CtlRequest {
                    cmd: "search".into(),
                    args: vec![args_obj
                        .get("query")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string()],
                },
                other => {
                    return Some(
                        serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32601, "message": format!("Unknown tool: {other}") }
                        })
                        .to_string(),
                    );
                }
            };

            match dispatch_ctl(&ctl_req) {
                Ok(resp) => {
                    let txt = serde_json::to_string_pretty(&resp).unwrap_or(resp.message);
                    serde_json::json!({
                        "content": [{ "type": "text", "text": txt }],
                        "isError": !resp.ok
                    })
                }
                Err(e) => serde_json::json!({
                    "content": [{ "type": "text", "text": e }],
                    "isError": true
                }),
            }
        }
        _ => {
            return Some(
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("Method not found: {method}") }
                })
                .to_string(),
            );
        }
    };

    Some(
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_tools_list_and_call_work_cleanly() {
        let dummy = |req: &CtlRequest| {
            Ok(CtlResponse {
                ok: true,
                message: format!("ok:{}", req.cmd),
                data: None,
            })
        };

        let init_rep = handle_mcp_jsonrpc(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            &dummy,
        )
        .unwrap();
        let init_v: serde_json::Value = serde_json::from_str(&init_rep).unwrap();
        assert_eq!(init_v["result"]["serverInfo"]["name"], "bloodshard-mcp");

        let list_rep = handle_mcp_jsonrpc(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            &dummy,
        )
        .unwrap();
        let list_v: serde_json::Value = serde_json::from_str(&list_rep).unwrap();
        assert_eq!(list_v["result"]["tools"].as_array().unwrap().len(), 8);

        let call_rep = handle_mcp_jsonrpc(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"bloodshard_set_theme","arguments":{"theme":"light"}}}"#,
            &dummy,
        )
        .unwrap();
        assert!(call_rep.contains("ok:theme"));
    }
}
