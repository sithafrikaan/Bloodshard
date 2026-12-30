/*
 * BloodShard Shared C ABI Contract (v3 — Milestone v0.03)
 *
 * Producer: bloodshard_core (Blood v0.0.23, built with `--emit cdylib`)
 * Consumer: bloodshard_win  (Rust native Windows 11 host via LoadLibrary / libloading)
 *
 * ABI Invariants:
 *  1. Every struct is flat C11 / `@repr(C)` / `#[repr(C)]` with explicit padding
 *     and zero hidden pointers.
 *  2. All struct inputs are passed as non-null `const T *` (Blood borrowed `x: T`).
 *  3. All struct outputs are passed as non-null `T *out` (Blood `mut out: T`),
 *     returning `int32_t` (`1` = ok / populated, `0` = invalid handle / empty / out-of-range).
 *  4. Byte slices (`const uint8_t *ptr, size_t len` / `uint8_t *ptr, size_t len`)
 *     accept `(NULL, 0)` as empty; `(NULL, >0)` traps inside Blood.
 *  5. WINDOWS DLL LIFETIME WARNING (verified on Blood 0.0.23 / Win11 x64):
 *     Blood's cdylib runtime registers a thread/process exit hook inside the DLL.
 *     NEVER call `FreeLibrary` (or drop `libloading::Library`) on `bloodshard_core.dll`
 *     before process exit, or Windows will fault (`0xC0000005`) during process teardown.
 *     Call `bs_shutdown(handle)` cleanly and keep the DLL mapped until process exit
 *     (e.g. `std::mem::forget(lib)` or `OnceLock<Library>` in Rust).
 */

#ifndef BLOODSHARD_ABI_H
#define BLOODSHARD_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ========================================================================== */
/* Version & Constants                                                        */
/* ========================================================================== */

#define BS_ABI_VERSION          4u

/* Bar vertical placement */
#define BS_BAR_BOTTOM           0u
#define BS_BAR_TOP              1u

/* Theme mode */
#define BS_THEME_DARK           0u
#define BS_THEME_LIGHT          1u

/* Spring motion presets */
#define BS_MOTION_SNAPPY        0u
#define BS_MOTION_SMOOTH        1u
#define BS_MOTION_CALM          2u

/* Multi-display placement modes */
#define BS_MONITOR_PRIMARY      0u
#define BS_MONITOR_SPECIFIC     1u
#define BS_MONITOR_ALL          2u

/* Global launcher hotkey presets */
#define BS_HOTKEY_ALT_SPACE     0u
#define BS_HOTKEY_CTRL_SPACE    1u
#define BS_HOTKEY_WIN_SPACE     2u
#define BS_HOTKEY_DISABLED      3u

/* Search launcher open animation styles (v3) */
#define BS_SEARCH_ANIM_MORPH      0u  /* Morph upward/outward from Search icon rect */
#define BS_SEARCH_ANIM_CENTER_POP 1u  /* Classic center spring pop-in */
#define BS_SEARCH_ANIM_INSTANT    2u  /* Zero animation / immediate show */

/* Floating glass shard / surface IDs */
#define BS_SHARD_APPS           0u
#define BS_SHARD_PILL           1u
#define BS_SHARD_TELEMETRY      2u
#define BS_SHARD_AI             3u
#define BS_SHARD_HOME_PANEL     4u
#define BS_SHARD_SEARCH         5u
#define BS_SHARD_TRAY           6u
#define BS_SHARD_COUNT          7u

/* Pointer mouse buttons */
#define BS_BUTTON_LEFT          0u
#define BS_BUTTON_RIGHT         1u
#define BS_BUTTON_MIDDLE        2u

/* Thermal / limit alert severity */
#define BS_ALERT_NORMAL         0u
#define BS_ALERT_WARM           1u
#define BS_ALERT_HOT            2u
#define BS_ALERT_CRITICAL       3u

/* Launcher item categories */
#define BS_CAT_ALL              (-1)
#define BS_CAT_GAME             0u
#define BS_CAT_APP              1u
#define BS_CAT_WINDOW           2u
#define BS_CAT_COMMAND          3u

/* Customization Studio tabs */
#define BS_STUDIO_TAB_GLASS      0u
#define BS_STUDIO_TAB_DISPLAYS   1u
#define BS_STUDIO_TAB_MOTION     2u
#define BS_STUDIO_TAB_SHARDS     3u
#define BS_STUDIO_TAB_LAUNCHER   4u
#define BS_STUDIO_TAB_PROFILES   5u
#define BS_STUDIO_TAB_WALLPAPERS 6u
#define BS_STUDIO_TAB_COUNT      7u

/* Edit Mode snap guide orientations & kinds (v3) */
#define BS_GUIDE_VERTICAL       0u
#define BS_GUIDE_HORIZONTAL     1u

#define BS_GUIDE_SHARD_EDGE     0u
#define BS_GUIDE_CENTERLINE     1u
#define BS_GUIDE_SCREEN_EDGE    2u
#define BS_GUIDE_FUSE_TARGET    3u

/* Dynamic Pill live event kinds (v3) */
#define BS_PILL_EVENT_NONE             0u
#define BS_PILL_EVENT_AGENT_NOTICE     1u
#define BS_PILL_EVENT_SCREENSHOT_FLYIN 2u
#define BS_PILL_EVENT_AUDIO_TOAST      3u

/* Home Panel interactive button indices (BsPillRender.hovered_button) */
#define BS_HOME_BTN_NONE        (-1)
#define BS_HOME_BTN_MEDIA_PREV  0
#define BS_HOME_BTN_MEDIA_PLAY  1
#define BS_HOME_BTN_MEDIA_NEXT  2
#define BS_HOME_BTN_THEME       3
#define BS_HOME_BTN_MOTION      4
#define BS_HOME_BTN_CONFIG      5
#define BS_HOME_BTN_QUIT        6
#define BS_HOME_BTN_STUDIO      7

/* Host action kinds returned by bs_poll_action() */
#define BS_ACTION_NONE              0u
#define BS_ACTION_FOCUS_APP         1u  /* payload_u64 = app_id */
#define BS_ACTION_LAUNCH_APP        2u  /* payload_u64 = app_id */
#define BS_ACTION_MEDIA_PLAY_PAUSE  3u
#define BS_ACTION_MEDIA_PREV        4u
#define BS_ACTION_MEDIA_NEXT        5u
#define BS_ACTION_OPEN_CONFIG       6u
#define BS_ACTION_SAVE_CONFIG       7u  /* host should persist updated config.toml */
#define BS_ACTION_QUIT              8u
#define BS_ACTION_TOGGLE_MIC        9u
#define BS_ACTION_OPEN_LAUNCHER     10u /* host should open Search Anything overlay */
#define BS_ACTION_OPEN_STUDIO       11u /* host should open Customization Studio window */
#define BS_ACTION_PIN_TOGGLE        12u /* payload_u64 = item_id to pin/unpin */
#define BS_ACTION_TOGGLE_EDIT_MODE  13u /* v3: toggle interactive shard Edit Mode */
#define BS_ACTION_APPLY_ACCENT      14u /* v3: payload_u64 = (r<<16)|(g<<8)|b */

/* Fixed upper bounds */
#define BS_MAX_APPS             16u
#define BS_MAX_ACTIONS          16u
#define BS_MAX_LAUNCHER_RESULTS 12u
#define BS_MAX_SNAP_GUIDES      8u
#define BS_AUDIO_BAR_COUNT      5u
#define BS_NET_SPARKLINE_LEN    16u

/* Opaque handle returned by bs_init() (0 = invalid / null) */
typedef uint64_t BsHandle;

/* ========================================================================== */
/* Flat Value Structs                                                         */
/* ========================================================================== */

/* Straight-alpha RGBA in [0.0, 1.0], layout-compatible with D2D1_COLOR_F. */
typedef struct BsColor {
    float r;
    float g;
    float b;
    float a;
} BsColor;

/* Rounded rectangle in logical DIP coordinates relative to the bar overlay surface. */
typedef struct BsRect {
    float x;
    float y;
    float w;
    float h;
    float radius;
} BsRect;

/* v1 legacy config struct (kept for compatibility; maps into BsConfigV3). */
typedef struct BsConfig {
    uint32_t bar_position;        /* BS_BAR_BOTTOM | BS_BAR_TOP */
    uint32_t theme;               /* BS_THEME_DARK | BS_THEME_LIGHT */
    uint32_t motion_preset;       /* BS_MOTION_SNAPPY | BS_MOTION_SMOOTH | BS_MOTION_CALM */
    uint8_t  show_apps;           /* 0 or 1 */
    uint8_t  show_pill;           /* 0 or 1 */
    uint8_t  show_telemetry;      /* 0 or 1 */
    uint8_t  show_ai;             /* 0 or 1 */
    uint8_t  reduced_motion;      /* 0 or 1 (OS "Turn off animations" setting) */
    uint8_t  auto_hide_fullscreen;/* 0 or 1 */
    uint8_t  _pad0;
    uint8_t  _pad1;
    float    bar_margin_px;       /* Gap from work-area edge in logical DIPs (default 10.0) */
    float    glass_opacity;       /* Override glass fill opacity [0.0..1.0]; 0.0 = theme default */
} BsConfig;

/* v2 config struct (kept for backward compatibility; maps into BsConfigV3). */
typedef struct BsConfigV2 {
    /* Core placement, theme, motion */
    uint32_t bar_position;                 /* BS_BAR_BOTTOM | BS_BAR_TOP */
    uint32_t theme;                        /* BS_THEME_DARK | BS_THEME_LIGHT */
    uint32_t motion_preset;                /* BS_MOTION_SNAPPY | BS_MOTION_SMOOTH | BS_MOTION_CALM */
    uint8_t  show_apps;                    /* 0 or 1 (default 1) */
    uint8_t  show_pill;                    /* 0 or 1 (default 1) */
    uint8_t  show_telemetry;               /* 0 or 1 (default 1) */
    uint8_t  show_ai;                      /* 0 or 1 (default 1) */
    uint8_t  reduced_motion;               /* 0 or 1 (OS "Turn off animations") */
    uint8_t  auto_hide_fullscreen;         /* 0 or 1 (mirrors auto_hide_in_fullscreen_game) */
    uint8_t  show_search_shard;            /* 0 or 1 (default 1) */
    uint8_t  clock_24h;                    /* 0 = 12h, 1 = 24h (default 1) */

    /* Glass & Theme */
    uint8_t  accent_r;                     /* Custom accent R (default 225 / 0xE1) */
    uint8_t  accent_g;                     /* Custom accent G (default 29  / 0x1D) */
    uint8_t  accent_b;                     /* Custom accent B (default 72  / 0x48) */
    uint8_t  use_wallpaper_accent;         /* 0 = custom accent RGB, 1 = derive from wallpaper */
    float    glass_opacity;                /* [0.35..0.98], default 0.78 */
    float    wallpaper_tint_strength;      /* [0.0..1.0], default 0.35 */
    float    corner_radius;                /* [8.0..28.0] DIPs, default 18.0 */
    float    border_glow;                  /* [0.0..1.0], default 0.45 */

    /* Displays & Layout */
    uint32_t monitor_mode;                 /* BS_MONITOR_PRIMARY | SPECIFIC | ALL */
    uint32_t target_monitor;               /* 0-based monitor index when BS_MONITOR_SPECIFIC */
    float    edge_margin;                  /* Gap from rcWork edge in DIPs (default 10.0) */
    float    horizontal_offset;            /* Horizontal nudge in DIPs (-400..400, default 0.0) */
    float    bar_scale;                    /* [0.75..1.5], default 1.0 */
    float    shard_spacing;                /* Gap between glass shards in DIPs (default 10.0) */

    /* Motion Physics */
    float    custom_stiffness;             /* 0.0 = use motion_preset, else custom stiffness */
    float    custom_damping;               /* 0.0 = use motion_preset, else custom damping */
    float    hover_lift;                   /* App icon hover lift in DIPs (default 5.0) */

    /* Shards, Clock & Telemetry */
    uint8_t  clock_show_seconds;           /* 0 or 1 (default 0) */
    uint8_t  show_cpu;                     /* 0 or 1 (default 1) */
    uint8_t  show_ram;                     /* 0 or 1 (default 1) */
    uint8_t  show_gpu;                     /* 0 or 1 (default 1) */
    float    temp_warn_c;                  /* Warm/amber threshold Celsius (default 75.0) */
    float    temp_crit_c;                  /* Hot/crimson threshold Celsius (default 88.0) */

    /* Launcher & Game Safety */
    uint32_t launcher_hotkey;              /* BS_HOTKEY_* (default BS_HOTKEY_ALT_SPACE) */
    uint8_t  suppress_hotkey_in_game;      /* 0 or 1 (default 1 — NEVER interrupt games!) */
    uint8_t  auto_hide_in_fullscreen_game; /* 0 or 1 (default 1) */
    uint8_t  index_games;                  /* 0 or 1 (default 1) */
    uint8_t  index_apps;                   /* 0 or 1 (default 1) */
    uint8_t  index_windows;                /* 0 or 1 (default 1) */
    uint8_t  index_commands;               /* 0 or 1 (default 1) */
    uint8_t  _pad0;
    uint8_t  _pad1;
} BsConfigV2;

/* v3 full Customization Studio & v0.03 feature config struct. */
typedef struct BsConfigV3 {
    /* Core placement, theme, motion */
    uint32_t bar_position;                 /* BS_BAR_BOTTOM | BS_BAR_TOP */
    uint32_t theme;                        /* BS_THEME_DARK | BS_THEME_LIGHT */
    uint32_t motion_preset;                /* BS_MOTION_SNAPPY | BS_MOTION_SMOOTH | BS_MOTION_CALM */
    uint8_t  show_apps;                    /* 0 or 1 (default 1) */
    uint8_t  show_pill;                    /* 0 or 1 (default 1) */
    uint8_t  show_telemetry;               /* 0 or 1 (default 1) */
    uint8_t  show_ai;                      /* 0 or 1 (default 1) */
    uint8_t  reduced_motion;               /* 0 or 1 (OS "Turn off animations") */
    uint8_t  auto_hide_fullscreen;         /* 0 or 1 (mirrors auto_hide_in_fullscreen_game) */
    uint8_t  show_search_shard;            /* 0 or 1 (default 1) */
    uint8_t  clock_24h;                    /* 0 = 12h, 1 = 24h (default 1) */

    /* Glass & Theme */
    uint8_t  accent_r;                     /* Custom accent R (default 225 / 0xE1) */
    uint8_t  accent_g;                     /* Custom accent G (default 29  / 0x1D) */
    uint8_t  accent_b;                     /* Custom accent B (default 72  / 0x48) */
    uint8_t  use_wallpaper_accent;         /* 0 = custom accent RGB, 1 = derive from wallpaper */
    float    glass_opacity;                /* [0.35..0.98], default 0.78 */
    float    wallpaper_tint_strength;      /* [0.0..1.0], default 0.35 */
    float    corner_radius;                /* [8.0..28.0] DIPs, default 18.0 */
    float    border_glow;                  /* [0.0..1.0], default 0.45 */

    /* Displays & Layout */
    uint32_t monitor_mode;                 /* BS_MONITOR_PRIMARY | SPECIFIC | ALL */
    uint32_t target_monitor;               /* 0-based monitor index when BS_MONITOR_SPECIFIC */
    float    edge_margin;                  /* Gap from rcWork edge in DIPs (default 10.0) */
    float    horizontal_offset;            /* Horizontal nudge in DIPs (-400..400, default 0.0) */
    float    bar_scale;                    /* [0.75..1.5], default 1.0 */
    float    shard_spacing;                /* Gap between glass shards in DIPs (default 10.0) */

    /* Motion Physics */
    float    custom_stiffness;             /* 0.0 = use motion_preset, else custom stiffness */
    float    custom_damping;               /* 0.0 = use motion_preset, else custom damping */
    float    hover_lift;                   /* App icon hover lift in DIPs (default 5.0) */

    /* Shards, Clock & Telemetry */
    uint8_t  clock_show_seconds;           /* 0 or 1 (default 0) */
    uint8_t  show_cpu;                     /* 0 or 1 (default 1) */
    uint8_t  show_ram;                     /* 0 or 1 (default 1) */
    uint8_t  show_gpu;                     /* 0 or 1 (default 1) */
    float    temp_warn_c;                  /* Warm/amber threshold Celsius (default 75.0) */
    float    temp_crit_c;                  /* Hot/crimson threshold Celsius (default 88.0) */

    /* Launcher & Game Safety */
    uint32_t launcher_hotkey;              /* BS_HOTKEY_* (default BS_HOTKEY_ALT_SPACE) */
    uint8_t  suppress_hotkey_in_game;      /* 0 or 1 (default 1 — NEVER interrupt games!) */
    uint8_t  auto_hide_in_fullscreen_game; /* 0 or 1 (default 1) */
    uint8_t  index_games;                  /* 0 or 1 (default 1) */
    uint8_t  index_apps;                   /* 0 or 1 (default 1) */
    uint8_t  index_windows;                /* 0 or 1 (default 1) */
    uint8_t  index_commands;               /* 0 or 1 (default 1) */

    /* v3 Living Pill, Telemetry, Edit Mode & Opt-In Safety Flags */
    uint8_t  search_morph_anim;            /* BS_SEARCH_ANIM_* (default 0 = MorphFromIcon) */
    uint8_t  audio_reactive_pill;          /* 0 or 1 (default 1) */
    uint8_t  thermal_pulse_glow;           /* 0 or 1 (default 1) */
    uint8_t  show_network_stats;           /* 0 or 1 (default 1) */
    uint8_t  auto_switch_profiles;         /* 0 or 1 (default 0 — OFF by default!) */
    uint8_t  single_monitor_prtsc;         /* 0 or 1 (default 0 — OFF by default!) */
    uint8_t  screenshot_flyin_enabled;     /* 0 or 1 (default 1) */
    uint8_t  edit_mode_snap;               /* 0 or 1 (default 1) */
    uint8_t  _pad0;
    uint8_t  _pad1;
    float    edit_mode_snap_px;            /* Magnetic snap radius in DIPs (default 12.0) */
} BsConfigV3;

typedef struct BsScreenMetrics {
    float   work_width;           /* Monitor rcWork width in logical DIPs */
    float   work_height;          /* Monitor rcWork height in logical DIPs */
    float   dpi_scale;            /* Scale factor (e.g. 1.0, 1.25, 1.5, 2.0) */
    float   taskbar_inset;        /* Extra inset in logical DIPs if needed (0.0 with rcWork) */
    uint8_t fullscreen_active;    /* 1 when a fullscreen / borderless game has focus */
    uint8_t _pad0;
    uint8_t _pad1;
    uint8_t _pad2;
} BsScreenMetrics;

typedef struct BsTelemetryIn {
    float   cpu_pct;              /* 0.0..100.0 */
    float   ram_pct;              /* 0.0..100.0 */
    float   gpu_pct;              /* 0.0..100.0, or < 0.0 if unavailable */
    float   cpu_temp_c;           /* Celsius, or < 0.0 if unavailable */
    float   gpu_temp_c;           /* Celsius, or < 0.0 if unavailable */
    float   net_down_mbps;        /* Optional downlink Mbps */
    float   net_up_mbps;          /* Optional uplink Mbps */
    uint8_t gpu_available;        /* 0 or 1 */
    uint8_t temp_available;       /* 0 or 1 */
    uint8_t _pad0;
    uint8_t _pad1;
} BsTelemetryIn;

typedef struct BsMediaIn {
    uint8_t has_session;          /* 0 or 1 */
    uint8_t is_playing;           /* 0 or 1 */
    uint8_t mic_muted;            /* 0 or 1 */
    uint8_t volume_pct;           /* 0..100 */
    float   progress;             /* 0.0..1.0 track progress */
} BsMediaIn;

typedef struct BsAiLimitsIn {
    uint8_t  available;           /* 0 or 1 */
    uint8_t  _pad0;
    uint8_t  _pad1;
    uint8_t  _pad2;
    float    used_ratio;          /* 0.0..1.0 fraction of plan quota consumed */
    uint32_t remaining_mins;      /* Minutes until window reset (0 if unknown) */
} BsAiLimitsIn;

typedef struct BsAppItemIn {
    uint64_t app_id;              /* Opaque host identifier (e.g. HWND or pinned slot id) */
    uint8_t  is_running;          /* 0 or 1 */
    uint8_t  is_focused;          /* 0 or 1 */
    uint8_t  is_pinned;           /* 0 or 1 */
    uint8_t  has_alert;           /* 0 or 1 */
    uint32_t _pad0;
} BsAppItemIn;

typedef struct BsPalette {
    BsColor glass_fill;
    BsColor glass_fill_hover;
    BsColor glass_border;
    BsColor panel_fill;
    BsColor text_primary;
    BsColor text_secondary;
    BsColor accent;               /* Blood-crimson or custom Studio accent */
    BsColor accent_glow;
    BsColor shadow;
    BsColor ok_color;
    BsColor warn_color;
    BsColor crit_color;
} BsPalette;

typedef struct BsShardRender {
    BsRect  rect;
    BsColor fill;
    BsColor border;
    float   opacity;              /* 0.0..1.0 */
    float   elevation;            /* 0.0..1.0 shadow elevation */
    float   hover_t;              /* 0.0..1.0 spring hover factor */
    uint8_t visible;              /* 0 or 1 */
    uint8_t hovered;              /* 0 or 1 */
    uint8_t active;               /* 0 or 1 */
    uint8_t _pad0;
} BsShardRender;

typedef struct BsAppItemRender {
    uint64_t app_id;
    BsRect   rect;                /* Base slot rect (apply offset_y and scale around center) */
    float    offset_y;            /* Spring vertical lift in DIPs (negative = lifted upward) */
    float    scale;               /* Spring scale factor (~1.0 rest, ~1.14 hover, ~0.92 press) */
    float    hover_t;             /* 0.0..1.0 */
    float    press_t;             /* 0.0..1.0 */
    float    indicator_width;     /* Running/focused pill bar width in DIPs */
    BsColor  indicator_color;
    uint8_t  is_running;
    uint8_t  is_focused;
    uint8_t  is_pinned;
    uint8_t  is_hovered;
    uint32_t _pad0;
} BsAppItemRender;

typedef struct BsPillRender {
    BsRect   pill_rect;
    BsRect   panel_rect;
    float    open_t;              /* 0.0..1.0 spring-animated Home Panel open factor */
    uint8_t  is_open;             /* 0 or 1 target open state */
    uint8_t  has_media;           /* 0 or 1 */
    uint8_t  is_playing;          /* 0 or 1 */
    uint8_t  mic_muted;           /* 0 or 1 */
    float    media_progress;      /* 0.0..1.0 */
    uint32_t hour;
    uint32_t minute;
    uint32_t second;
    uint32_t theme;
    uint32_t motion_preset;
    BsRect   btn_media_prev;
    BsRect   btn_media_play_pause;
    BsRect   btn_media_next;
    BsRect   btn_theme_toggle;
    BsRect   btn_motion_cycle;
    BsRect   btn_open_config;
    BsRect   btn_quit;
    BsRect   btn_open_studio;     /* v2: Customize Studio button in Home Panel */
    int32_t  hovered_button;      /* BS_HOME_BTN_* */
} BsPillRender;

typedef struct BsTelemetryRender {
    float    cpu_pct;             /* Smoothed CPU % */
    float    ram_pct;             /* Smoothed RAM % */
    float    gpu_pct;             /* Smoothed GPU % */
    float    cpu_temp_c;
    float    gpu_temp_c;
    float    max_temp_c;
    uint32_t alert_level;         /* BS_ALERT_* */
    BsColor  cpu_color;
    BsColor  ram_color;
    BsColor  gpu_color;
    BsColor  temp_color;
    uint8_t  gpu_available;
    uint8_t  temp_available;
    uint8_t  _pad0;
    uint8_t  _pad1;
} BsTelemetryRender;

typedef struct BsAiRender {
    float    ring_progress;       /* Smoothed 0.0..1.0 */
    BsColor  ring_color;
    BsColor  track_color;
    uint32_t remaining_mins;
    uint32_t alert_level;         /* BS_ALERT_* */
    uint8_t  available;
    uint8_t  visible;
    uint8_t  _pad0;
    uint8_t  _pad1;
} BsAiRender;

typedef struct BsSurfaceBounds {
    float surface_width;          /* Logical DIP width of overlay window */
    float surface_height;         /* Logical DIP height of overlay window (bar + Home Panel) */
    float bar_y;                  /* Y coordinate of floating shards inside overlay window */
    float bar_height;             /* Height of floating bar shards in logical DIPs */
    float visible_opacity;        /* Global opacity [0.0..1.0] (fades to 0 on fullscreen hide) */
    float bar_hide_offset;        /* v2: Spring slide offset in DIPs for fullscreen auto-hide */
} BsSurfaceBounds;

typedef struct BsAction {
    uint32_t kind;                /* BS_ACTION_* */
    uint32_t _pad0;
    uint64_t payload_u64;
} BsAction;

/* v2: Search Anything launcher UI & animation state. */
typedef struct BsLauncherState {
    uint8_t  open;                /* 0 or 1 target open state */
    uint8_t  has_calc_result;     /* 0 or 1 (non-empty calc/unit conversion preview available) */
    uint8_t  _pad0;
    uint8_t  _pad1;
    float    open_progress;       /* 0.0..1.0 spring-animated pop-in factor */
    uint32_t selected_index;      /* Currently highlighted result index */
    uint32_t result_count;        /* Number of ranked matches (<= BS_MAX_LAUNCHER_RESULTS) */
    int32_t  category_filter;     /* BS_CAT_ALL (-1) or BS_CAT_* (0..3) */
    uint32_t total_items;         /* Total items currently indexed in Blood core */
} BsLauncherState;

/* v2: Single ranked match from Blood's fuzzy search engine. */
typedef struct BsLauncherHit {
    uint64_t item_id;             /* Host item ID passed to bs_launcher_add_item */
    uint64_t title_match_mask;    /* Bit i set if character i (0..63) of title matched */
    int32_t  score;               /* Higher = better fuzzy rank (includes frecency boost) */
    uint8_t  category;            /* BS_CAT_GAME..BS_CAT_COMMAND */
    uint8_t  pinned;              /* 0 or 1 */
    uint8_t  _pad0;
    uint8_t  _pad1;
} BsLauncherHit;

/* v2: Customization Studio window animation & active tab state. */
typedef struct BsStudioState {
    uint8_t  open;                /* 0 or 1 target open state */
    uint8_t  _pad0;
    uint8_t  _pad1;
    uint8_t  _pad2;
    float    open_progress;       /* 0.0..1.0 spring-animated pop-in factor */
    uint32_t active_tab;          /* BS_STUDIO_TAB_* */
} BsStudioState;

/* v3: Per-shard Edit Mode override (custom position, detached monitor, fused capsule group). */
typedef struct BsShardLayoutOverride {
    uint32_t shard_id;            /* BS_SHARD_* */
    uint32_t monitor_index;       /* Target display index (for detached shards) */
    float    x;                   /* Custom X in logical DIPs */
    float    y;                   /* Custom Y in logical DIPs */
    int32_t  fused_group;         /* -1 = standalone, >= 0 = shared fused glass capsule ID */
    uint8_t  has_custom_pos;      /* 0 = auto layout, 1 = use (x, y) */
    uint8_t  _pad[3];
} BsShardLayoutOverride;

/* v3: Live magnetic snap alignment rail rendered during Edit Mode drag. */
typedef struct BsSnapGuide {
    float   x1;
    float   y1;
    float   x2;
    float   y2;
    uint8_t orientation;          /* BS_GUIDE_VERTICAL | BS_GUIDE_HORIZONTAL */
    uint8_t kind;                 /* BS_GUIDE_SHARD_EDGE | CENTERLINE | SCREEN_EDGE | FUSE_TARGET */
    uint8_t _pad[2];
} BsSnapGuide;

/* v3: Interactive Edit Mode state. */
typedef struct BsEditState {
    uint8_t  active;              /* 0 or 1 */
    uint8_t  dragging;            /* 0 or 1 */
    uint8_t  snap_enabled;        /* 0 or 1 */
    uint8_t  _pad0;
    int32_t  selected_shard;      /* -1 = none, else BS_SHARD_* */
    uint32_t guide_count;         /* Active snap guides (<= BS_MAX_SNAP_GUIDES) */
    float    drag_x;              /* Current dragged shard X */
    float    drag_y;              /* Current dragged shard Y */
} BsEditState;

/* v3: Host WASAPI audio state fed into Blood core. */
typedef struct BsAudioInput {
    float   master_vol;           /* 0.0..1.0 */
    float   audio_peak;           /* 0.0..1.0 from IAudioMeterInformation::GetPeakValue */
    uint8_t mic_muted;            /* 0 or 1 */
    uint8_t solo_comms_active;    /* 0 or 1 */
    uint8_t device_count;         /* Active render endpoint count */
    uint8_t session_count;        /* Active audio session count */
} BsAudioInput;

/* v3: Blood-smoothed audio-reactive equalizer bars & rim glow for the Dynamic Pill. */
typedef struct BsAudioRender {
    float   bars[BS_AUDIO_BAR_COUNT]; /* 5 normalized bar heights [0.0..1.0] */
    float   rim_glow;             /* Reactive glass rim intensity [0.0..1.0] */
    uint8_t mic_muted;            /* 0 or 1 */
    uint8_t solo_comms_active;    /* 0 or 1 */
    uint8_t reactive_active;      /* 1 when audio_reactive_pill enabled and audio active */
    uint8_t _pad0;
} BsAudioRender;

/* v3: Casual network ping sparkline & GPU thermal-breathing pulse phase. */
typedef struct BsNetworkRender {
    float    ping_ms;             /* Latest ICMP ping ms (< 0.0 if offline) */
    float    down_mbps;           /* Router downlink Mbps */
    float    up_mbps;             /* Router uplink Mbps */
    float    sparkline[BS_NET_SPARKLINE_LEN]; /* Oldest..newest ping ms samples */
    uint32_t sample_count;        /* Valid samples in sparkline (0..16) */
    float    thermal_pulse;       /* [0.0..1.0] smooth GPU thermal-breathing rim glow */
    uint8_t  online;              /* 0 or 1 */
    uint8_t  _pad[3];
} BsNetworkRender;

/* v3: Live Search Anything color swatch preview (#RRGGBB, #RGB, rgb(r,g,b)). */
typedef struct BsColorPreview {
    uint8_t valid;                /* 0 or 1 */
    uint8_t r;                    /* 0..255 */
    uint8_t g;                    /* 0..255 */
    uint8_t b;                    /* 0..255 */
    float   h;                    /* Hue [0.0..360.0) */
    float   s;                    /* Saturation [0.0..1.0] */
    float   l;                    /* Lightness [0.0..1.0] */
} BsColorPreview;

/* v3: Dynamic Pill live event state (Agent Bridge, Screenshot Fly-In, Audio Toast). */
typedef struct BsPillEventState {
    uint8_t active;               /* 0 or 1 */
    uint8_t kind;                 /* BS_PILL_EVENT_* */
    uint8_t accent_r;
    uint8_t accent_g;
    uint8_t accent_b;
    uint8_t _pad[3];
    float   expand_progress;      /* [0.0..1.0] spring-animated banner expansion */
    float   remaining_secs;       /* Seconds left before auto-dismiss */
} BsPillEventState;

/* ========================================================================== */
/* Compile-Time Layout Assertions (C11 / C++11)                               */
/* ========================================================================== */

#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
#define BS_STATIC_ASSERT(cond, msg) _Static_assert((cond), msg)
#elif defined(__cplusplus) && (__cplusplus >= 201103L || (defined(_MSVC_LANG) && _MSVC_LANG >= 201103L))
#define BS_STATIC_ASSERT(cond, msg) static_assert((cond), msg)
#else
#define BS_STATIC_ASSERT(cond, msg)
#endif

BS_STATIC_ASSERT(sizeof(BsColor) == 16,                "BsColor size mismatch");
BS_STATIC_ASSERT(sizeof(BsRect) == 20,                 "BsRect size mismatch");
BS_STATIC_ASSERT(sizeof(BsConfig) == 28,               "BsConfig size mismatch");
BS_STATIC_ASSERT(sizeof(BsConfigV2) == 100,            "BsConfigV2 size mismatch");
BS_STATIC_ASSERT(sizeof(BsConfigV3) == 112,            "BsConfigV3 size mismatch");
BS_STATIC_ASSERT(sizeof(BsScreenMetrics) == 20,        "BsScreenMetrics size mismatch");
BS_STATIC_ASSERT(sizeof(BsTelemetryIn) == 32,          "BsTelemetryIn size mismatch");
BS_STATIC_ASSERT(sizeof(BsMediaIn) == 8,               "BsMediaIn size mismatch");
BS_STATIC_ASSERT(sizeof(BsAiLimitsIn) == 12,           "BsAiLimitsIn size mismatch");
BS_STATIC_ASSERT(sizeof(BsAppItemIn) == 16,            "BsAppItemIn size mismatch");
BS_STATIC_ASSERT(sizeof(BsPalette) == 192,             "BsPalette size mismatch");
BS_STATIC_ASSERT(sizeof(BsShardRender) == 68,          "BsShardRender size mismatch");
BS_STATIC_ASSERT(sizeof(BsAppItemRender) == 72,        "BsAppItemRender size mismatch");
BS_STATIC_ASSERT(sizeof(BsPillRender) == 236,          "BsPillRender size mismatch");
BS_STATIC_ASSERT(sizeof(BsTelemetryRender) == 96,      "BsTelemetryRender size mismatch");
BS_STATIC_ASSERT(sizeof(BsAiRender) == 48,             "BsAiRender size mismatch");
BS_STATIC_ASSERT(sizeof(BsSurfaceBounds) == 24,        "BsSurfaceBounds size mismatch");
BS_STATIC_ASSERT(sizeof(BsAction) == 16,               "BsAction size mismatch");
BS_STATIC_ASSERT(sizeof(BsLauncherState) == 24,        "BsLauncherState size mismatch");
BS_STATIC_ASSERT(sizeof(BsLauncherHit) == 24,          "BsLauncherHit size mismatch");
BS_STATIC_ASSERT(sizeof(BsStudioState) == 12,          "BsStudioState size mismatch");
BS_STATIC_ASSERT(sizeof(BsShardLayoutOverride) == 24,  "BsShardLayoutOverride size mismatch");
BS_STATIC_ASSERT(sizeof(BsSnapGuide) == 20,            "BsSnapGuide size mismatch");
BS_STATIC_ASSERT(sizeof(BsEditState) == 20,            "BsEditState size mismatch");
BS_STATIC_ASSERT(sizeof(BsAudioInput) == 12,           "BsAudioInput size mismatch");
BS_STATIC_ASSERT(sizeof(BsAudioRender) == 28,          "BsAudioRender size mismatch");
BS_STATIC_ASSERT(sizeof(BsNetworkRender) == 88,        "BsNetworkRender size mismatch");
BS_STATIC_ASSERT(sizeof(BsColorPreview) == 16,         "BsColorPreview size mismatch");
BS_STATIC_ASSERT(sizeof(BsPillEventState) == 16,       "BsPillEventState size mismatch");

/* ========================================================================== */
/* Exported Functions                                                         */
/* ========================================================================== */

/* --- Lifecycle & Frame Stepping --- */
extern uint32_t bs_abi_version(void);
extern BsHandle bs_init(void);
extern void     bs_shutdown(BsHandle handle);
extern int32_t  bs_tick(BsHandle handle, float dt_secs);
extern int32_t  bs_is_animating(BsHandle handle);

/* --- Configuration, Theme & Screen Metrics --- */
extern int32_t  bs_set_config(BsHandle handle, const BsConfig *cfg);
extern int32_t  bs_get_config(BsHandle handle, BsConfig *out_cfg);
extern int32_t  bs_load_config_toml(BsHandle handle, const uint8_t *toml_ptr, size_t toml_len);
extern uint32_t bs_serialize_config_toml(BsHandle handle, uint8_t *out_ptr, size_t out_cap);

/* v2 Configuration & Reset */
extern int32_t  bs_set_config_v2(BsHandle handle, const BsConfigV2 *cfg);
extern int32_t  bs_get_config_v2(BsHandle handle, BsConfigV2 *out_cfg);
extern int32_t  bs_reset_config(BsHandle handle);
extern int32_t  bs_parse_toml_config_v2(BsHandle handle, const uint8_t *toml_ptr, size_t toml_len);
extern uint32_t bs_serialize_toml_config_v2(BsHandle handle, uint8_t *out_ptr, size_t out_cap);

/* v3 Configuration */
extern int32_t  bs_set_config_v3(BsHandle handle, const BsConfigV3 *cfg);
extern int32_t  bs_get_config_v3(BsHandle handle, BsConfigV3 *out_cfg);
extern int32_t  bs_parse_toml_config_v3(BsHandle handle, const uint8_t *toml_ptr, size_t toml_len);
extern uint32_t bs_serialize_toml_config_v3(BsHandle handle, uint8_t *out_ptr, size_t out_cap);

extern int32_t  bs_set_wallpaper_rgb(BsHandle handle, uint8_t r, uint8_t g, uint8_t b);
extern int32_t  bs_set_screen_metrics(BsHandle handle, const BsScreenMetrics *metrics);

/* --- Game-Focus & Fullscreen Suppression (v2) --- */
extern int32_t  bs_set_game_state(BsHandle handle, uint8_t is_game_focused, uint8_t is_fullscreen);
extern uint8_t  bs_should_suppress_hotkey(BsHandle handle);

/* --- Live Host State Feeds --- */
extern int32_t  bs_set_clock(BsHandle handle, uint32_t hour, uint32_t minute, uint32_t second,
                             uint32_t weekday, uint32_t day, uint32_t month);
extern int32_t  bs_set_telemetry(BsHandle handle, const BsTelemetryIn *telemetry);
extern int32_t  bs_set_media(BsHandle handle, const BsMediaIn *media);
extern int32_t  bs_set_ai_limits(BsHandle handle, const BsAiLimitsIn *ai);
extern int32_t  bs_set_app_count(BsHandle handle, uint32_t count);
extern int32_t  bs_set_app_item(BsHandle handle, uint32_t index, const BsAppItemIn *item);

/* --- Sound Suite & Audio-Reactive Pill (v3) --- */
extern int32_t  bs_set_audio_state(BsHandle handle, const BsAudioInput *audio);
extern int32_t  bs_get_audio_render(BsHandle handle, BsAudioRender *out_audio);

/* --- Network Sparkline & Thermal-Breathing Pulse (v3) --- */
extern int32_t  bs_set_network_stats(BsHandle handle, float ping_ms, float down_mbps,
                                     float up_mbps, uint8_t online);
extern int32_t  bs_get_network_render(BsHandle handle, BsNetworkRender *out_net);

/* --- Pointer & UI Input --- */
/* Returns BS_SHARD_* (0..5) if (x, y) hits a visible shard/panel, or -1 for click-through. */
extern int32_t  bs_hit_test(BsHandle handle, float x, float y);
extern int32_t  bs_on_pointer_move(BsHandle handle, float x, float y);
extern int32_t  bs_on_pointer_down(BsHandle handle, float x, float y, uint32_t button);
extern int32_t  bs_on_pointer_up(BsHandle handle, float x, float y, uint32_t button);
extern int32_t  bs_on_pointer_leave(BsHandle handle);
extern int32_t  bs_toggle_pill(BsHandle handle);
extern int32_t  bs_cycle_theme(BsHandle handle);
extern int32_t  bs_cycle_motion(BsHandle handle);

/* --- Render Queries & Host Action Queue --- */
extern int32_t  bs_get_surface_bounds(BsHandle handle, BsSurfaceBounds *out_bounds);
extern int32_t  bs_get_palette(BsHandle handle, BsPalette *out_palette);
extern int32_t  bs_get_shard(BsHandle handle, uint32_t shard_id, BsShardRender *out_shard);
extern uint32_t bs_get_app_count(BsHandle handle);
extern int32_t  bs_get_app_item(BsHandle handle, uint32_t index, BsAppItemRender *out_item);
extern int32_t  bs_get_pill(BsHandle handle, BsPillRender *out_pill);
extern int32_t  bs_get_telemetry(BsHandle handle, BsTelemetryRender *out_telemetry);
extern int32_t  bs_get_ai(BsHandle handle, BsAiRender *out_ai);
extern int32_t  bs_poll_action(BsHandle handle, BsAction *out_action);

/* --- Search Anything Launcher API (v2 + v3) --- */
extern int32_t  bs_launcher_clear_items(BsHandle handle);
extern int32_t  bs_launcher_add_item(BsHandle handle, uint64_t id, uint32_t category, uint8_t pinned,
                                     const uint8_t *title_ptr, size_t title_len,
                                     const uint8_t *sub_ptr, size_t sub_len);
extern int32_t  bs_launcher_set_open(BsHandle handle, uint8_t open);
extern int32_t  bs_launcher_set_category_filter(BsHandle handle, int32_t category);
extern int32_t  bs_launcher_set_query(BsHandle handle, const uint8_t *query_ptr, size_t query_len);
extern int32_t  bs_launcher_move_selection(BsHandle handle, int32_t delta);
extern int32_t  bs_launcher_set_selection(BsHandle handle, uint32_t index);
extern int32_t  bs_launcher_get_state(BsHandle handle, BsLauncherState *out_state);
extern int32_t  bs_launcher_get_result(BsHandle handle, uint32_t rank_index, BsLauncherHit *out_hit);
extern uint32_t bs_launcher_get_calc_preview(BsHandle handle, uint8_t *out_ptr, size_t out_cap);

/* v3 Launcher Frecency, Color Swatch & Morph-out-of-Icon */
extern int32_t  bs_launcher_record_launch(BsHandle handle, uint64_t item_id);
extern int32_t  bs_launcher_get_color_preview(BsHandle handle, BsColorPreview *out_color);
extern int32_t  bs_launcher_set_origin_rect(BsHandle handle, float x, float y, float w, float h);
extern int32_t  bs_launcher_get_morph_rect(BsHandle handle, float target_x, float target_y,
                                           float target_w, float target_h,
                                           BsRect *out_rect, float *out_radius, float *out_alpha);

/* --- Customization Studio API (v2) --- */
extern int32_t  bs_studio_set_open(BsHandle handle, uint8_t open);
extern int32_t  bs_studio_set_tab(BsHandle handle, uint32_t tab_id);
extern int32_t  bs_studio_get_state(BsHandle handle, BsStudioState *out_state);

/* --- Interactive Edit Mode: Magnetic Snap, Detach, Fuse & Nudge (v3) --- */
extern int32_t  bs_edit_set_active(BsHandle handle, uint8_t active);
extern int32_t  bs_edit_get_state(BsHandle handle, BsEditState *out_state);
extern int32_t  bs_edit_select_shard(BsHandle handle, int32_t shard_id);
extern int32_t  bs_edit_begin_drag(BsHandle handle, uint32_t shard_id, float pointer_x, float pointer_y);
extern int32_t  bs_edit_drag_to(BsHandle handle, float pointer_x, float pointer_y, uint8_t bypass_snap);
extern int32_t  bs_edit_end_drag(BsHandle handle);
extern int32_t  bs_edit_nudge(BsHandle handle, float dx, float dy);
extern int32_t  bs_edit_reset_layout(BsHandle handle);
extern int32_t  bs_edit_get_shard_override(BsHandle handle, uint32_t shard_id,
                                           BsShardLayoutOverride *out_override);
extern int32_t  bs_edit_set_shard_override(BsHandle handle, const BsShardLayoutOverride *override_in);
extern int32_t  bs_edit_get_guide(BsHandle handle, uint32_t index, BsSnapGuide *out_guide);

/* --- Dynamic Pill Live Event / Agent Bridge & Screenshot Fly-In (v3) --- */
extern int32_t  bs_pill_push_event(BsHandle handle, uint8_t kind, float ttl_secs,
                                   uint8_t r, uint8_t g, uint8_t b);
extern int32_t  bs_pill_clear_event(BsHandle handle);
extern int32_t  bs_pill_get_event_state(BsHandle handle, BsPillEventState *out_event);

/* --- UltraDisplay Blood Engine Exports (v4) --- */
typedef struct {
    int32_t left;
    int32_t top;
    int32_t right;
    int32_t bottom;
} BsPixelRect;

typedef struct {
    BsPixelRect rect;
    uint8_t     snapped_x;
    uint8_t     snapped_y;
    uint8_t     _pad0;
    uint8_t     _pad1;
} BsWindowSnapOut;

extern uint32_t bs_display_zone_count(uint32_t preset);
extern int32_t  bs_display_get_zone(const BsPixelRect *work, uint32_t bar_edge, int32_t bar_inset_px,
                                    uint32_t preset, int32_t padding_px, uint32_t zone_index,
                                    BsPixelRect *out_zone);
extern int32_t  bs_display_solve_snap(const BsPixelRect *win, const BsPixelRect *work,
                                      uint32_t bar_edge, int32_t bar_inset_px, uint32_t preset,
                                      int32_t padding_px, int32_t snap_dist_px,
                                      uint8_t snap_monitor_edges, uint8_t snap_virtual_splits,
                                      BsWindowSnapOut *out_snap);
extern int32_t  bs_display_cycle_zone(const BsPixelRect *win, const BsPixelRect *work,
                                      uint32_t bar_edge, int32_t bar_inset_px, uint32_t preset,
                                      int32_t padding_px, int32_t direction, BsPixelRect *out_rect);
extern int32_t  bs_wallpaper_compute_rect(int32_t src_w, int32_t src_h, int32_t dst_w, int32_t dst_h,
                                          uint32_t fit_mode, int32_t scale_pct,
                                          int32_t bezel_x, int32_t bezel_y, BsPixelRect *out_rect);
extern uint8_t  bs_trigger_matches(const uint8_t *pf_ptr, size_t pf_len,
                                   const uint8_t *tf_ptr, size_t tf_len,
                                   const uint8_t *ap_ptr, size_t ap_len,
                                   const uint8_t *at_ptr, size_t at_len);

/* --- Clipboard Privacy, Instant Answers & DevTools Exports (v4) --- */
extern uint8_t  bs_clip_should_exclude(const uint8_t *proc_ptr, size_t proc_len,
                                       const uint8_t *text_ptr, size_t text_len);
extern uint32_t bs_clip_classify(const uint8_t *text_ptr, size_t text_len);
extern uint32_t bs_clip_transform(const uint8_t *text_ptr, size_t text_len, uint32_t mode,
                                  uint8_t *out_ptr, size_t out_cap);
extern uint32_t bs_eval_answer(const uint8_t *query_ptr, size_t query_len,
                               int32_t utc_year, int32_t utc_month, int32_t utc_day,
                               int32_t utc_hour, int32_t utc_min,
                               uint8_t *out_ptr, size_t out_cap);
extern uint32_t bs_eval_devtool(const uint8_t *query_ptr, size_t query_len,
                                int64_t now_unix, uint64_t ent_hi, uint64_t ent_lo,
                                uint8_t *out_ptr, size_t out_cap);

/* --- Blood Embedding Runtime Exports (emitted automatically by blood build --emit cdylib) --- */
extern int32_t     blood_thread_enter(void);
extern void        blood_thread_leave(void);
extern int32_t     blood_last_trap_code(void);
extern const char *blood_last_trap_msg(void);
extern int32_t     blood_cdylib_last_trap(void);

#ifdef __cplusplus
}
#endif

#endif /* BLOODSHARD_ABI_H */
