use crate::collectors::fetch_remote_job_log;
use crate::model::*;
use crate::util::{
    format_gb, format_mem_pair, kill_tree, now_formatted, open_external, read_text_utf8_bom,
};
use eframe::egui::{
    self,
    epaint::{Mesh, PathShape, Vertex, WHITE_UV},
    Align, Color32, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Frame, Id, Layout,
    Margin, Pos2, Rect, RichText, Rounding, ScrollArea, Sense, Shape, Stroke, TextStyle, Ui, Vec2,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, RwLock,
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ============================================================================
// 2046 ORBITAL / HYPER-TELEMETRY CHROMATIC ARCHITECTURE
// ============================================================================

const VOID_BG: Color32 = Color32::from_rgb(4, 7, 13);
const TOPBAR_TOP: Color32 = Color32::from_rgb(9, 15, 28);
const TOPBAR_BOT: Color32 = Color32::from_rgb(5, 9, 17);

const GLASS_TOP: Color32 = Color32::from_rgb(11, 18, 31);
const GLASS_BOT: Color32 = Color32::from_rgb(6, 10, 19);
const MODULE_TOP: Color32 = Color32::from_rgb(13, 21, 36);
const MODULE_BOT: Color32 = Color32::from_rgb(8, 13, 24);
const SURFACE_HOVER: Color32 = Color32::from_rgb(20, 32, 52);

const BORDER_SUBTLE: Color32 = Color32::from_rgb(27, 42, 66);
const BORDER_BRIGHT: Color32 = Color32::from_rgb(48, 73, 108);

const TEXT: Color32 = Color32::from_rgb(240, 247, 255);
const TEXT_DIM: Color32 = Color32::from_rgb(146, 169, 199);
const TEXT_MUTED: Color32 = Color32::from_rgb(89, 111, 141);

// NODE 01 (LOCAL MACHINE) — Electric Cryo-Cyan
const LOCAL_ACCENT: Color32 = Color32::from_rgb(0, 234, 255);
const LOCAL_ACCENT_TEXT: Color32 = Color32::from_rgb(140, 246, 255);
const LOCAL_DEEP: Color32 = Color32::from_rgb(8, 33, 54);

// REMOTE CLUSTER PALETTE (Distinct Identity per Node)
const REMOTE_VIOLET: Color32 = Color32::from_rgb(217, 70, 239);
const REMOTE_VIOLET_ALT: Color32 = Color32::from_rgb(168, 85, 247);
const REMOTE_VIOLET_TEXT: Color32 = Color32::from_rgb(240, 171, 252);
const REMOTE_VIOLET_DEEP: Color32 = Color32::from_rgb(38, 14, 56);

const EMERALD_ACCENT: Color32 = Color32::from_rgb(16, 235, 168);
const EMERALD_ALT: Color32 = Color32::from_rgb(16, 185, 129);
const EMERALD_TEXT: Color32 = Color32::from_rgb(134, 247, 206);
const EMERALD_DEEP: Color32 = Color32::from_rgb(8, 40, 34);

const AMBER_ACCENT: Color32 = Color32::from_rgb(255, 176, 32);
const AMBER_ALT: Color32 = Color32::from_rgb(245, 158, 11);
const AMBER_TEXT: Color32 = Color32::from_rgb(253, 216, 114);
const AMBER_DEEP: Color32 = Color32::from_rgb(44, 28, 9);

const SKY_ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
const SKY_ALT: Color32 = Color32::from_rgb(14, 165, 233);
const SKY_TEXT: Color32 = Color32::from_rgb(165, 226, 255);
const SKY_DEEP: Color32 = Color32::from_rgb(10, 32, 52);

const ROSE_ACCENT: Color32 = Color32::from_rgb(255, 77, 148);
const ROSE_ALT: Color32 = Color32::from_rgb(244, 63, 94);
const ROSE_TEXT: Color32 = Color32::from_rgb(255, 168, 204);
const ROSE_DEEP: Color32 = Color32::from_rgb(46, 12, 28);

const CODE_ACCENT: Color32 = SKY_ACCENT;
const FLEET_ACCENT: Color32 = EMERALD_ACCENT;

const NEON_GREEN: Color32 = Color32::from_rgb(16, 235, 152);
const NEON_GREEN_TEXT: Color32 = Color32::from_rgb(134, 247, 196);
const SOLAR_AMBER: Color32 = AMBER_ACCENT;
const SOLAR_AMBER_TEXT: Color32 = AMBER_TEXT;
const PLASMA_RED: Color32 = Color32::from_rgb(255, 51, 102);
const PLASMA_RED_TEXT: Color32 = Color32::from_rgb(255, 158, 181);

#[derive(Clone, Copy)]
struct NodePalette {
    accent: Color32,
    alt: Color32,
    text: Color32,
    deep: Color32,
    tone: PillTone,
}

fn remote_node_palette(accent_key: &str, idx: usize) -> NodePalette {
    let key = match accent_key.trim().to_ascii_lowercase().as_str() {
        "violet" | "emerald" | "amber" | "sky" | "rose" | "cyan" => {
            accent_key.trim().to_ascii_lowercase()
        }
        _ => match idx % 5 {
            0 => "violet".into(),
            1 => "emerald".into(),
            2 => "amber".into(),
            3 => "sky".into(),
            _ => "rose".into(),
        },
    };
    match key.as_str() {
        "emerald" => NodePalette {
            accent: EMERALD_ACCENT,
            alt: EMERALD_ALT,
            text: EMERALD_TEXT,
            deep: EMERALD_DEEP,
            tone: PillTone::Ok,
        },
        "amber" => NodePalette {
            accent: AMBER_ACCENT,
            alt: AMBER_ALT,
            text: AMBER_TEXT,
            deep: AMBER_DEEP,
            tone: PillTone::Warn,
        },
        "sky" => NodePalette {
            accent: SKY_ACCENT,
            alt: SKY_ALT,
            text: SKY_TEXT,
            deep: SKY_DEEP,
            tone: PillTone::LocalCyan,
        },
        "rose" => NodePalette {
            accent: ROSE_ACCENT,
            alt: ROSE_ALT,
            text: ROSE_TEXT,
            deep: ROSE_DEEP,
            tone: PillTone::Crit,
        },
        "cyan" => NodePalette {
            accent: LOCAL_ACCENT,
            alt: SKY_ACCENT,
            text: LOCAL_ACCENT_TEXT,
            deep: LOCAL_DEEP,
            tone: PillTone::LocalCyan,
        },
        _ => NodePalette {
            accent: REMOTE_VIOLET,
            alt: REMOTE_VIOLET_ALT,
            text: REMOTE_VIOLET_TEXT,
            deep: REMOTE_VIOLET_DEEP,
            tone: PillTone::RemoteViolet,
        },
    }
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b.r() as f32 * t).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round() as u8,
        (a.a() as f32 * inv + b.a() as f32 * t).round() as u8,
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UiPrefs {
    #[serde(default = "default_zoom")]
    zoom: f32,
}
fn default_zoom() -> f32 {
    1.0
}
impl Default for UiPrefs {
    fn default() -> Self {
        Self { zoom: 1.0 }
    }
}

#[derive(Clone, Copy)]
enum PillTone {
    Ok,
    LocalCyan,
    RemoteViolet,
    Warn,
    Crit,
    Muted,
}

impl PillTone {
    fn colors(self) -> (Color32, Color32, Color32) {
        match self {
            PillTone::Ok => (
                NEON_GREEN_TEXT,
                with_alpha(NEON_GREEN, 28),
                with_alpha(NEON_GREEN, 105),
            ),
            PillTone::LocalCyan => (
                LOCAL_ACCENT_TEXT,
                with_alpha(LOCAL_ACCENT, 28),
                with_alpha(LOCAL_ACCENT, 115),
            ),
            PillTone::RemoteViolet => (
                REMOTE_VIOLET_TEXT,
                with_alpha(REMOTE_VIOLET, 30),
                with_alpha(REMOTE_VIOLET, 120),
            ),
            PillTone::Warn => (
                SOLAR_AMBER_TEXT,
                with_alpha(SOLAR_AMBER, 32),
                with_alpha(SOLAR_AMBER, 115),
            ),
            PillTone::Crit => (
                PLASMA_RED_TEXT,
                with_alpha(PLASMA_RED, 38),
                with_alpha(PLASMA_RED, 135),
            ),
            PillTone::Muted => (
                TEXT_DIM,
                Color32::from_rgba_unmultiplied(18, 28, 45, 200),
                BORDER_SUBTLE,
            ),
        }
    }
}

fn tone_for_status(status: &str) -> PillTone {
    match status.to_ascii_uppercase().as_str() {
        "WORKING" | "RUNNING" | "IN_PROGRESS" | "STARTED" | "PASS" | "ONLINE" | "FREE"
        | "CLEAN MAIN" => PillTone::Ok,
        "PR OPEN" | "PUSHED" | "READY" | "ACTIVE" | "SHARED APU" | "UNIFIED" => {
            PillTone::LocalCyan
        }
        "WAITING" | "PAUSED" | "PENDING" | "DRAFT" | "BUSY" | "CLAIMED" | "UNSAVED EDITS"
        | "BEHIND MAIN" | "QUIET" => PillTone::Warn,
        "FAIL" | "FAILED" | "ERROR" | "STALE" | "CONFLICT" | "NOT PUSHED" | "OFFLINE"
        | "CRITICAL" => PillTone::Crit,
        "MERGED" | "MERGED — CLEANUP READY" | "DONE" | "FINISHED" => PillTone::RemoteViolet,
        _ => PillTone::Muted,
    }
}

fn tone_for_temp(temp_c: f32) -> PillTone {
    if temp_c >= 82.0 {
        PillTone::Crit
    } else if temp_c >= 67.0 {
        PillTone::Warn
    } else if temp_c < 48.0 {
        PillTone::LocalCyan
    } else {
        PillTone::Ok
    }
}

fn temp_accent_color(temp_c: f32) -> Color32 {
    if temp_c >= 82.0 {
        PLASMA_RED
    } else if temp_c >= 67.0 {
        SOLAR_AMBER
    } else if temp_c < 48.0 {
        LOCAL_ACCENT
    } else {
        NEON_GREEN
    }
}

fn node_metric_color(pct: f32, node_accent: Color32) -> Color32 {
    if pct >= 86.0 {
        PLASMA_RED
    } else if pct >= 68.0 {
        SOLAR_AMBER
    } else {
        node_accent
    }
}

fn pr_stripe_color(p: &PullRequest) -> Color32 {
    if p.stale || p.ci_status == "fail" || p.mergeable == "CONFLICTING" {
        PLASMA_RED
    } else if p.is_draft || p.ci_status == "pending" {
        SOLAR_AMBER
    } else if p.ci_status == "pass" {
        NEON_GREEN
    } else {
        CODE_ACCENT
    }
}

pub fn install_fonts_and_theme(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let prop_candidates: &[&str] = &[
        r"C:\Windows\Fonts\segoeui.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];
    for cand in prop_candidates {
        if let Ok(bytes) = fs::read(cand) {
            fonts
                .font_data
                .insert("sys_sans".into(), FontData::from_owned(bytes));
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                fam.insert(0, "sys_sans".into());
            }
            break;
        }
    }
    let mono_candidates: &[&str] = &[
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        r"C:\Windows\Fonts\CascadiaCode.ttf",
        r"C:\Windows\Fonts\consola.ttf",
        "/System/Library/Fonts/Supplemental/Courier New.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    ];
    for cand in mono_candidates {
        if let Ok(bytes) = fs::read(cand) {
            fonts
                .font_data
                .insert("sys_mono".into(), FontData::from_owned(bytes));
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                fam.insert(0, "sys_mono".into());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(12.8, FontFamily::Proportional));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::new(11.8, FontFamily::Proportional));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::new(10.8, FontFamily::Proportional));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::new(11.8, FontFamily::Monospace));
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::new(15.0, FontFamily::Proportional));
    style.spacing.item_spacing = Vec2::new(6.5, 6.5);
    style.spacing.button_padding = Vec2::new(9.0, 4.2);
    style.interaction.selectable_labels = false;

    let mut vis = egui::Visuals::dark();
    vis.interact_cursor = Some(CursorIcon::PointingHand);
    vis.panel_fill = VOID_BG;
    vis.window_fill = GLASS_TOP;
    vis.extreme_bg_color = Color32::from_rgb(3, 5, 10);
    vis.faint_bg_color = MODULE_TOP;
    vis.override_text_color = Some(TEXT);
    vis.hyperlink_color = LOCAL_ACCENT;

    vis.widgets.noninteractive.bg_fill = MODULE_TOP;
    vis.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    vis.widgets.noninteractive.rounding = Rounding::same(4.0);

    vis.widgets.inactive.bg_fill = Color32::from_rgb(13, 22, 37);
    vis.widgets.inactive.weak_bg_fill = Color32::from_rgb(13, 22, 37);
    vis.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_BRIGHT);
    vis.widgets.inactive.rounding = Rounding::same(4.0);

    vis.widgets.hovered.bg_fill = SURFACE_HOVER;
    vis.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    vis.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, LOCAL_ACCENT);
    vis.widgets.hovered.rounding = Rounding::same(4.0);

    vis.widgets.active.bg_fill = Color32::from_rgb(16, 38, 62);
    vis.widgets.active.bg_stroke = Stroke::new(1.4_f32, LOCAL_ACCENT);
    vis.widgets.active.rounding = Rounding::same(4.0);

    style.visuals = vis;
    ctx.set_style(style);
}

pub struct RefreshTriggers {
    pub local_hw: AtomicBool,
    pub ai: AtomicBool,
    pub git: AtomicBool,
    pub remote: AtomicBool,
    pub github: AtomicBool,
}

impl RefreshTriggers {
    pub fn new() -> Self {
        Self {
            local_hw: AtomicBool::new(false),
            ai: AtomicBool::new(false),
            git: AtomicBool::new(false),
            remote: AtomicBool::new(false),
            github: AtomicBool::new(false),
        }
    }
    pub fn trigger_all(&self) {
        self.local_hw.store(true, Ordering::Relaxed);
        self.ai.store(true, Ordering::Relaxed);
        self.git.store(true, Ordering::Relaxed);
        self.remote.store(true, Ordering::Relaxed);
        self.github.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct LogDrawerData {
    loading: bool,
    state: String,
    content: String,
    error: String,
}

#[derive(Default, Clone)]
struct RemoteNodeDraft {
    id: String,
    enabled: bool,
    name: String,
    role_label: String,
    ssh_host: String,
    os_kind: String,
    accent: String,
    service_port: String,
    service_label: String,
    logs_dir: String,
    procs: String,
}

#[derive(Default, Clone)]
struct SettingsDraft {
    timezone: String,
    stale_pr_hours: String,
    show_code_deck: bool,
    local_name: String,
    local_role: String,
    local_disks: String,
    local_procs: String,
    local_svc_port: String,
    local_svc_label: String,
    remotes: Vec<RemoteNodeDraft>,
    projects_dirs: String,
    worktree_dirs: String,
    manual_repos: String,
    ai_enabled: bool,
    ai_detect_codex: bool,
    ai_sessions_file: String,
    ai_activity_md: String,
    int_local_hw: String,
    int_remote: String,
    int_github: String,
}

impl SettingsDraft {
    fn from_config(c: &Config) -> Self {
        let manual_repos = c
            .repos
            .iter()
            .map(|r| {
                if !r.path.trim().is_empty() {
                    format!("{} | {}", r.slug, r.path)
                } else {
                    r.slug.clone()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let remotes = c
            .remote_nodes
            .iter()
            .map(|rn| RemoteNodeDraft {
                id: rn.id.clone(),
                enabled: rn.enabled,
                name: rn.name.clone(),
                role_label: rn.role_label.clone(),
                ssh_host: rn.ssh_host.clone(),
                os_kind: if rn.os_kind.trim().is_empty() {
                    "auto".into()
                } else {
                    rn.os_kind.clone()
                },
                accent: rn.accent.clone(),
                service_port: rn.service_port.to_string(),
                service_label: rn.service_label.clone(),
                logs_dir: rn.logs_dir.clone(),
                procs: rn.heavy_processes.join(", "),
            })
            .collect();
        Self {
            timezone: c.timezone.clone(),
            stale_pr_hours: format!("{}", c.stale_pr_hours as u64),
            show_code_deck: c.show_code_deck,
            local_name: c.local_node.name.clone(),
            local_role: c.local_node.role_label.clone(),
            local_disks: c.local_node.disks.join(", "),
            local_procs: c.local_node.heavy_processes.join(", "),
            local_svc_port: c.local_node.service_port.to_string(),
            local_svc_label: c.local_node.service_label.clone(),
            remotes,
            projects_dirs: c.projects_dirs.join("\n"),
            worktree_dirs: c.worktree_dirs.join("\n"),
            manual_repos,
            ai_enabled: c.ai_fleet.enabled,
            ai_detect_codex: c.ai_fleet.detect_codex_sessions,
            ai_sessions_file: c.ai_fleet.sessions_file.clone(),
            ai_activity_md: c.ai_fleet.activity_log_md.clone(),
            int_local_hw: c.intervals.local_hw_sec.to_string(),
            int_remote: c.intervals.remote_sec.to_string(),
            int_github: c.intervals.github_sec.to_string(),
        }
    }

    fn apply_to_config(&self, base: &Config) -> Config {
        let split_csv = |s: &str| -> Vec<String> {
            s.split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        };
        let split_lines = |s: &str| -> Vec<String> {
            s.lines()
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        };

        let mut repos = Vec::new();
        for ln in self.manual_repos.lines() {
            let s = ln.trim();
            if s.is_empty() {
                continue;
            }
            let (slug_raw, path_raw) = s
                .split_once('|')
                .map(|(a, b)| (a.trim(), b.trim()))
                .unwrap_or((s, ""));
            let name = slug_raw
                .split('/')
                .nth(1)
                .unwrap_or(slug_raw)
                .to_string();
            repos.push(RepoSpec {
                name,
                slug: slug_raw.to_string(),
                path: path_raw.to_string(),
                default_branch: "main".into(),
            });
        }

        let remote_nodes = self
            .remotes
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.ssh_host.trim().is_empty() || !r.name.trim().is_empty())
            .map(|(i, r)| RemoteNodeConfig {
                id: if r.id.trim().is_empty() {
                    format!("node-{}", i + 2)
                } else {
                    r.id.trim().to_string()
                },
                enabled: r.enabled,
                name: r.name.trim().to_string(),
                role_label: r.role_label.trim().to_string(),
                ssh_host: r.ssh_host.trim().to_string(),
                os_kind: if r.os_kind.trim().is_empty() {
                    "auto".into()
                } else {
                    r.os_kind.trim().to_ascii_lowercase()
                },
                accent: r.accent.trim().to_ascii_lowercase(),
                service_port: r.service_port.trim().parse::<u16>().unwrap_or(0),
                service_label: r.service_label.trim().to_string(),
                logs_dir: r.logs_dir.trim().to_string(),
                heavy_processes: split_csv(&r.procs),
            })
            .collect();

        let mut out = base.clone();
        out.timezone = if self.timezone.trim().is_empty() {
            "local".into()
        } else {
            self.timezone.trim().to_string()
        };
        out.stale_pr_hours = self
            .stale_pr_hours
            .trim()
            .parse::<f64>()
            .unwrap_or(48.0)
            .max(1.0);
        out.show_code_deck = self.show_code_deck;
        out.intervals.local_hw_sec = self
            .int_local_hw
            .trim()
            .parse::<u64>()
            .unwrap_or(1)
            .clamp(1, 30);
        out.intervals.remote_sec = self
            .int_remote
            .trim()
            .parse::<u64>()
            .unwrap_or(2)
            .clamp(2, 60);
        out.intervals.github_sec = self
            .int_github
            .trim()
            .parse::<u64>()
            .unwrap_or(30)
            .clamp(15, 300);

        out.local_node.name = self.local_name.trim().to_string();
        out.local_node.role_label = self.local_role.trim().to_string();
        out.local_node.disks = split_csv(&self.local_disks);
        out.local_node.heavy_processes = split_csv(&self.local_procs);
        out.local_node.service_port = self.local_svc_port.trim().parse::<u16>().unwrap_or(0);
        out.local_node.service_label = self.local_svc_label.trim().to_string();

        out.remote_nodes = remote_nodes;
        out.projects_dirs = split_lines(&self.projects_dirs);
        out.worktree_dirs = split_lines(&self.worktree_dirs);
        out.repos = repos;

        out.ai_fleet.enabled = self.ai_enabled;
        out.ai_fleet.detect_codex_sessions = self.ai_detect_codex;
        out.ai_fleet.sessions_file = self.ai_sessions_file.trim().to_string();
        out.ai_fleet.activity_log_md = self.ai_activity_md.trim().to_string();

        out
    }
}

pub struct CoreDeckApp {
    cfg_lock: Arc<RwLock<Config>>,
    cfg_gen: Arc<AtomicU64>,
    config_save_path: PathBuf,
    shared: Arc<Mutex<TowerState>>,
    triggers: Arc<RefreshTriggers>,
    ssh_pids: Arc<Mutex<HashMap<String, u32>>>,
    prefs_path: PathBuf,
    ui_zoom: f32,

    deck_mode: String, // "all" | "rigs" | "code" | "ai"
    repo_filter: String,
    pr_filter: String,
    pr_search: String,
    wt_view: String,
    ai_tool: String,

    settings_open: bool,
    settings_draft: SettingsDraft,

    toast: Option<(String, Instant)>,

    drawer_open: bool,
    drawer_name: String,
    drawer_node_label: String,
    drawer_ssh_host: String,
    drawer_logs_dir: String,
    drawer_detected_os: String,
    drawer_auto: bool,
    drawer_last_poll: Instant,
    drawer_data: Arc<Mutex<LogDrawerData>>,
}

impl CoreDeckApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        cfg_lock: Arc<RwLock<Config>>,
        cfg_gen: Arc<AtomicU64>,
        config_save_path: PathBuf,
        shared: Arc<Mutex<TowerState>>,
        triggers: Arc<RefreshTriggers>,
        prefs_path: PathBuf,
        ssh_pids: Arc<Mutex<HashMap<String, u32>>>,
    ) -> Self {
        install_fonts_and_theme(&cc.egui_ctx);
        let zoom = read_text_utf8_bom(&prefs_path)
            .and_then(|t| serde_json::from_str::<UiPrefs>(&t).ok())
            .map(|p| p.zoom.clamp(0.75, 1.45))
            .unwrap_or(1.0);
        cc.egui_ctx.set_zoom_factor(zoom);

        let cur_cfg = cfg_lock.read().map(|g| g.clone()).unwrap_or_default();
        Self {
            cfg_lock,
            cfg_gen,
            config_save_path,
            shared,
            triggers,
            ssh_pids,
            prefs_path,
            ui_zoom: zoom,
            deck_mode: "all".into(),
            repo_filter: "ALL".into(),
            pr_filter: "all".into(),
            pr_search: String::new(),
            wt_view: "active".into(),
            ai_tool: "all".into(),
            settings_open: false,
            settings_draft: SettingsDraft::from_config(&cur_cfg),
            toast: None,
            drawer_open: false,
            drawer_name: String::new(),
            drawer_node_label: String::new(),
            drawer_ssh_host: String::new(),
            drawer_logs_dir: String::new(),
            drawer_detected_os: "linux".into(),
            drawer_auto: true,
            drawer_last_poll: Instant::now(),
            drawer_data: Arc::new(Mutex::new(LogDrawerData::default())),
        }
    }

    fn current_cfg(&self) -> Config {
        self.cfg_lock.read().map(|g| g.clone()).unwrap_or_default()
    }

    fn open_settings(&mut self) {
        let cur = self.current_cfg();
        self.settings_draft = SettingsDraft::from_config(&cur);
        self.settings_open = true;
    }

    fn save_settings(&mut self) {
        let cur = self.current_cfg();
        let next = self.settings_draft.apply_to_config(&cur);
        if let Ok(pretty) = serde_json::to_string_pretty(&next) {
            if let Err(e) = fs::write(&self.config_save_path, pretty) {
                self.show_toast(format!("Failed to write config.json: {e}"));
                return;
            }
        }
        if let Ok(mut g) = self.cfg_lock.write() {
            *g = next;
        }
        self.cfg_gen.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut map) = self.ssh_pids.lock() {
            for (_, pid) in map.drain() {
                kill_tree(pid);
            }
        }
        self.triggers.trigger_all();
        self.settings_open = false;
        self.show_toast("Saved config.json — reloading live telemetry!");
    }

    fn set_zoom(&mut self, ctx: &egui::Context, new_zoom: f32) {
        let clamped = ((new_zoom * 20.0).round() / 20.0).clamp(0.75, 1.45);
        if (clamped - self.ui_zoom).abs() > 0.001 {
            self.ui_zoom = clamped;
            ctx.set_zoom_factor(clamped);
            if let Some(parent) = self.prefs_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(bytes) = serde_json::to_vec(&UiPrefs { zoom: clamped }) {
                let _ = fs::write(&self.prefs_path, bytes);
            }
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn open_log_drawer(&mut self, ctx: &egui::Context, node: &RemoteNodeSnapshot, job_name: &str) {
        self.drawer_open = true;
        self.drawer_name = job_name.to_string();
        self.drawer_node_label = node.name.clone();
        self.drawer_ssh_host = node.ssh_host.clone();
        self.drawer_logs_dir = node.logs_dir.clone();
        self.drawer_detected_os = node.detected_os.clone();
        self.request_log_fetch(ctx);
    }

    fn request_log_fetch(&mut self, ctx: &egui::Context) {
        self.drawer_last_poll = Instant::now();
        let data_arc = Arc::clone(&self.drawer_data);
        if let Ok(mut d) = data_arc.lock() {
            if d.loading {
                return;
            }
            d.loading = true;
        }
        let host = self.drawer_ssh_host.clone();
        let logs_dir = self.drawer_logs_dir.clone();
        let det_os = self.drawer_detected_os.clone();
        let nm = self.drawer_name.clone();
        let ctx_clone = ctx.clone();
        thread::spawn(move || {
            let res = fetch_remote_job_log(&host, &logs_dir, &det_os, &nm, 160);
            if let Ok(mut d) = data_arc.lock() {
                d.loading = false;
                match res {
                    Ok((st, body)) => {
                        d.state = st;
                        d.content = if body.trim().is_empty() {
                            "(empty log)".into()
                        } else {
                            body
                        };
                        d.error.clear();
                    }
                    Err(e) => {
                        d.state = "ERROR".into();
                        d.error = e;
                    }
                }
            }
            ctx_clone.request_repaint();
        });
    }

    fn matches_repo(&self, slug_or_name: &str) -> bool {
        self.repo_filter == "ALL" || slug_or_name.eq_ignore_ascii_case(&self.repo_filter)
    }
}

impl eframe::App for CoreDeckApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Ok(mut map) = self.ssh_pids.lock() {
            for (_, pid) in map.drain() {
                kill_tree(pid);
            }
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_secs(1));

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.settings_open {
                self.settings_open = false;
            } else if self.drawer_open {
                self.drawer_open = false;
            }
        }

        let (zoom_delta, refresh_hotkey) = ctx.input(|i| {
            let z = if i.modifiers.ctrl || i.modifiers.mac_cmd {
                if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                    Some(self.ui_zoom + 0.05)
                } else if i.key_pressed(egui::Key::Minus) {
                    Some(self.ui_zoom - 0.05)
                } else if i.key_pressed(egui::Key::Num0) {
                    Some(1.0)
                } else {
                    None
                }
            } else {
                None
            };
            (z, i.key_pressed(egui::Key::F5))
        });
        if let Some(z) = zoom_delta {
            self.set_zoom(ctx, z);
        }
        if refresh_hotkey {
            self.triggers.trigger_all();
            self.show_toast("Synchronizing all telemetry decks...");
        }

        if self.drawer_open
            && self.drawer_auto
            && self.drawer_last_poll.elapsed() >= Duration::from_secs(3)
        {
            self.request_log_fetch(ctx);
        }

        let cfg = self.current_cfg();
        let snap = self.shared.lock().map(|g| g.clone()).unwrap_or_default();
        let screen = ctx.screen_rect();
        let is_portrait = screen.height() > screen.width() * 0.95 || screen.width() < 1180.0;
        let pad_x = if screen.width() < 760.0 { 10.0 } else { 14.0 };
        let active_remotes: Vec<&RemoteNodeSnapshot> =
            snap.remotes.iter().filter(|r| r.enabled).collect();
        let has_remotes = !active_remotes.is_empty();

        // Ensure deck_mode falls back cleanly if a deck was disabled in Settings
        if (self.deck_mode == "code" && !cfg.show_code_deck)
            || (self.deck_mode == "ai" && !cfg.ai_fleet.enabled)
        {
            self.deck_mode = "all".into();
        }

        // Top Holo-Command Deck
        egui::TopBottomPanel::top("topbar")
            .frame(
                Frame::none()
                    .fill(VOID_BG)
                    .inner_margin(Margin::symmetric(pad_x, 8.5)),
            )
            .show(ctx, |ui| {
                let max_w = ui.available_width();
                ui.set_max_width(max_w);
                let bar_rect = ui.max_rect().expand2(Vec2::new(pad_x, 8.5));
                paint_rect_vgradient(ui.painter(), bar_rect, TOPBAR_TOP, TOPBAR_BOT);
                let right_horizon = if has_remotes {
                    remote_node_palette(&active_remotes[0].accent, 0).accent
                } else {
                    EMERALD_ACCENT
                };
                paint_dual_horizon_line(
                    ui.painter(),
                    Pos2::new(bar_rect.left(), bar_rect.bottom() - 1.5),
                    Pos2::new(bar_rect.right(), bar_rect.bottom() - 1.5),
                    LOCAL_ACCENT,
                    right_horizon,
                );
                self.render_topbar(ui, ctx, &cfg, &snap, &active_remotes);
            });

        // Adaptive Remote Job Log Stream Drawer
        if self.drawer_open {
            if is_portrait {
                egui::TopBottomPanel::bottom("log_drawer_bottom")
                    .resizable(true)
                    .default_height((screen.height() * 0.42).clamp(220.0, 560.0))
                    .height_range(160.0..=(screen.height() * 0.78).max(250.0))
                    .frame(
                        Frame::none()
                            .fill(Color32::from_rgb(6, 10, 18))
                            .inner_margin(Margin::same(11.0))
                            .stroke(Stroke::new(1.3_f32, with_alpha(REMOTE_VIOLET, 150))),
                    )
                    .show(ctx, |ui| {
                        let w = ui.available_width();
                        ui.set_max_width(w);
                        self.render_drawer(ui, ctx);
                    });
            } else {
                egui::SidePanel::right("log_drawer")
                    .resizable(true)
                    .default_width((screen.width() * 0.42).clamp(380.0, 640.0))
                    .width_range(340.0..=(screen.width() * 0.72).max(420.0))
                    .frame(
                        Frame::none()
                            .fill(Color32::from_rgb(6, 10, 18))
                            .inner_margin(Margin::same(13.0))
                            .stroke(Stroke::new(1.3_f32, with_alpha(REMOTE_VIOLET, 150))),
                    )
                    .show(ctx, |ui| {
                        let w = ui.available_width();
                        ui.set_max_width(w);
                        self.render_drawer(ui, ctx);
                    });
            }
        }

        // Main Scrollable Orbital Canvas
        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(VOID_BG)
                    .inner_margin(Margin::symmetric(pad_x, 10.0)),
            )
            .show(ctx, |ui| {
                paint_space_grid(ui.painter(), ui.max_rect());

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let canvas_w = (ui.available_width() - 3.0).max(220.0);
                        ui.set_min_width(canvas_w);
                        ui.set_max_width(canvas_w);

                        self.render_alerts(ui, &snap);

                        let avail_w = canvas_w;
                        let wide_two_col = !is_portrait && avail_w >= 1180.0;

                        let show_rigs = self.deck_mode == "all" || self.deck_mode == "rigs";
                        let show_code =
                            (self.deck_mode == "all" || self.deck_mode == "code") && cfg.show_code_deck;
                        let show_ai = (self.deck_mode == "all" || self.deck_mode == "ai")
                            && cfg.ai_fleet.enabled;

                        // DECK 01 // ADAPTIVE COMPUTE & CLUSTER TELEMETRY
                        if show_rigs {
                            let total_nodes = 1 + active_remotes.len();
                            let banner_title = if has_remotes {
                                format!(
                                    "COMPUTE CLUSTER // {} NODES ({} LOCAL + {} SSH)",
                                    total_nodes,
                                    1,
                                    active_remotes.len()
                                )
                            } else if snap.local.is_unified_memory {
                                "UNIFIED COMPUTE NODE // REAL-TIME HARDWARE TELEMETRY".into()
                            } else {
                                "LOCAL COMPUTE NODE // REAL-TIME HARDWARE TELEMETRY".into()
                            };
                            let banner_meta = if has_remotes {
                                let cluster_ram: f32 = snap.local.ram.total_gb
                                    + active_remotes
                                        .iter()
                                        .filter(|r| r.online)
                                        .map(|r| r.ram.total_gb)
                                        .sum::<f32>();
                                let cluster_gpus: usize = snap.local.gpus.len()
                                    + active_remotes
                                        .iter()
                                        .filter(|r| r.online)
                                        .map(|r| r.gpus.len())
                                        .sum::<usize>();
                                format!(
                                    "CLUSTER POOL: {}  ·  {} GPU(S)",
                                    format_gb(cluster_ram),
                                    cluster_gpus
                                )
                            } else {
                                snap.local.os_label.clone()
                            };
                            deck_banner(ui, "01", &banner_title, &banner_meta, LOCAL_ACCENT);
                            ui.add_space(4.0);

                            if has_remotes {
                                paint_cluster_topology_strip(ui, &snap, &active_remotes);
                                ui.add_space(8.0);

                                if wide_two_col && active_remotes.len() == 1 {
                                    // Crisp side-by-side layout for 2-node setups
                                    let gap = 14.0;
                                    let left_w = ((avail_w - gap) * 0.52).floor();
                                    let right_w = (avail_w - gap - left_w).max(260.0);
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(left_w, 10.0),
                                            Layout::top_down(Align::Min),
                                            |ui| {
                                                ui.set_max_width(left_w);
                                                self.render_local_node_card(ui, &snap, false);
                                            },
                                        );
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(right_w, 10.0),
                                            Layout::top_down(Align::Min),
                                            |ui| {
                                                ui.set_max_width(right_w);
                                                self.render_remote_node_card(
                                                    ui,
                                                    ctx,
                                                    active_remotes[0],
                                                    0,
                                                    &snap,
                                                );
                                            },
                                        );
                                    });
                                } else if wide_two_col && active_remotes.len() >= 2 {
                                    // 3+ node cluster: Full-width Local Hero + 2-col Remote Grid!
                                    self.render_local_node_card(ui, &snap, false);
                                    ui.add_space(8.0);
                                    for (row_idx, pair) in active_remotes.chunks(2).enumerate() {
                                        if row_idx > 0 {
                                            ui.add_space(8.0);
                                        }
                                        if pair.len() == 2 {
                                            let gap = 14.0;
                                            let col_w = ((avail_w - gap) * 0.5).floor();
                                            ui.horizontal_top(|ui| {
                                                ui.spacing_mut().item_spacing.x = gap;
                                                for (j, rem) in pair.iter().enumerate() {
                                                    let ridx = row_idx * 2 + j;
                                                    ui.allocate_ui_with_layout(
                                                        Vec2::new(col_w, 10.0),
                                                        Layout::top_down(Align::Min),
                                                        |ui| {
                                                            ui.set_max_width(col_w);
                                                            self.render_remote_node_card(
                                                                ui, ctx, rem, ridx, &snap,
                                                            );
                                                        },
                                                    );
                                                }
                                            });
                                        } else {
                                            let ridx = row_idx * 2;
                                            self.render_remote_node_card(
                                                ui, ctx, pair[0], ridx, &snap,
                                            );
                                        }
                                    }
                                } else {
                                    // Portrait / stacked layout with unmistakable visual bridges
                                    self.render_local_node_card(ui, &snap, false);
                                    for (ridx, rem) in active_remotes.iter().enumerate() {
                                        ui.add_space(6.0);
                                        let pal = remote_node_palette(&rem.accent, ridx);
                                        paint_portrait_node_separator(ui, rem, ridx, pal);
                                        ui.add_space(6.0);
                                        self.render_remote_node_card(ui, ctx, rem, ridx, &snap);
                                    }
                                }
                            } else {
                                self.render_local_node_card(ui, &snap, true);
                            }
                            ui.add_space(13.0);
                        }

                        // DECK 02 // OPTIONAL CODEBASE & CI MATRIX
                        if show_code {
                            deck_banner(
                                ui,
                                "02",
                                "CODEBASE & CI MATRIX // GITHUB PRs & LOCAL WORKTREES",
                                &format!(
                                    "{} OPEN PRs  ·  {} REPOS TRACKED",
                                    snap.github.open_prs.len(),
                                    snap.git_local.repos.len().max(snap.github.repos.len())
                                ),
                                CODE_ACCENT,
                            );
                            ui.add_space(5.0);
                            self.render_github_and_worktrees_card(
                                ui,
                                ctx,
                                &cfg,
                                &snap,
                                wide_two_col,
                            );
                            ui.add_space(13.0);
                        }

                        // DECK 03 // OPTIONAL AI AGENT FLEET & ACTIVITY LOG
                        if show_ai {
                            deck_banner(
                                ui,
                                "03",
                                "AI AGENT FLEET // SESSIONS & ACTIVITY LOG",
                                "CODEX · CLAUDE · OPEN JSON FEED",
                                FLEET_ACCENT,
                            );
                            ui.add_space(5.0);
                            self.render_ai_deck(ui, &snap, wide_two_col);
                            ui.add_space(16.0);
                        }
                    });
            });

        // Built-In Configuration Modal (`⚙ SETTINGS`)
        if self.settings_open {
            self.render_settings_modal(ctx);
        }

        // Floating toast notification
        if let Some((msg, when)) = &self.toast {
            if when.elapsed() < Duration::from_millis(2600) {
                egui::Area::new(Id::new("toast_area"))
                    .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-18.0, -18.0))
                    .show(ctx, |ui| {
                        let bg_idx = ui.painter().add(Shape::Noop);
                        let resp = Frame::none()
                            .inner_margin(Margin::symmetric(14.0, 9.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (r, _) =
                                        ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
                                    paint_diamond(ui.painter(), r.center(), 4.0, LOCAL_ACCENT);
                                    ui.label(RichText::new(msg).color(TEXT).strong().size(12.0));
                                });
                            })
                            .response;
                        ui.painter().set(
                            bg_idx,
                            build_chamfered_panel_shape(
                                resp.rect,
                                7.0,
                                Color32::from_rgb(13, 25, 44),
                                Color32::from_rgb(8, 15, 28),
                                with_alpha(LOCAL_ACCENT, 180),
                                LOCAL_ACCENT,
                                true,
                            ),
                        );
                    });
                ctx.request_repaint_after(Duration::from_millis(250));
            } else {
                self.toast = None;
            }
        }
    }
}

impl CoreDeckApp {
    // ========================================================================
    // TOP HOLO-COMMAND HEADER (STATIC ZERO-JITTER ROWS AT ANY ZOOM!)
    // ========================================================================
    fn render_topbar(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        cfg: &Config,
        snap: &TowerState,
        active_remotes: &[&RemoteNodeSnapshot],
    ) {
        let pulse_on = now_unix_secs().is_multiple_of(2);

        // Row 1: CoreDeck Emblem + Fixed-Width Live Hardware Readout
        ui.horizontal_wrapped(|ui| {
            paint_futuristic_emblem(ui, pulse_on);
            paint_brand_title_block(ui, &now_formatted(&cfg.timezone, true));

            let loc_lbl = if snap.local.name.is_empty() {
                "LOCAL"
            } else {
                &snap.local.name
            };
            let loc_temp = snap
                .local
                .cpu_temp_c
                .map(|t| format!(" · {:>2.0}°C", t))
                .unwrap_or_default();
            draw_hud_chip(
                ui,
                &format!("{loc_lbl} {:>2.0}%{loc_temp}", snap.local.cpu_pct),
                PillTone::LocalCyan,
                true,
            );

            for (idx, rem) in active_remotes.iter().enumerate() {
                let pal = remote_node_palette(&rem.accent, idx);
                let rem_lbl = if rem.name.is_empty() {
                    "REMOTE"
                } else {
                    &rem.name
                };
                if rem.online {
                    let running = rem.jobs.iter().filter(|j| j.state == "running").count();
                    let rm_temp = rem
                        .cpu_temp_c
                        .map(|t| format!(" · {:>2.0}°C", t))
                        .unwrap_or_default();
                    let run_tag = if running > 0 {
                        format!(" · {running} JOB")
                    } else {
                        String::new()
                    };
                    draw_hud_chip(
                        ui,
                        &format!("{rem_lbl} {:>2.0}%{rm_temp}{run_tag}", rem.cpu_pct),
                        pal.tone,
                        true,
                    );
                } else if rem.loaded {
                    draw_hud_chip(ui, &format!("{rem_lbl} OFFLINE"), PillTone::Warn, true);
                } else {
                    draw_hud_chip(ui, &format!("{rem_lbl} LINKING..."), PillTone::Muted, true);
                }
            }

            if snap.local.service_port > 0 {
                if snap.local.service_online {
                    draw_hud_chip(
                        ui,
                        &format!("{} :{}", snap.local.service_label, snap.local.service_port),
                        PillTone::Ok,
                        true,
                    );
                } else {
                    draw_hud_chip(
                        ui,
                        &format!("{} STANDBY", snap.local.service_label),
                        PillTone::Muted,
                        false,
                    );
                }
            }

            if snap.local.self_usage.ram_mb > 0.0 {
                draw_hud_chip(
                    ui,
                    &format!(
                        "CORE {:>3.0}MB · {:>4.1}%",
                        snap.local.self_usage.ram_mb, snap.local.self_usage.cpu_pct
                    ),
                    PillTone::Muted,
                    false,
                );
            }
        });

        // Row 2: Static Clickable Attention Counters (only shown when Code or AI deck is enabled!)
        if cfg.show_code_deck || cfg.ai_fleet.enabled {
            ui.add_space(4.5);
            let needs_you = snap
                .alerts
                .iter()
                .filter(|a| a.kind == "waiting")
                .count();
            let stale_prs = snap.github.open_prs.iter().filter(|p| p.stale).count();
            let unpushed = snap
                .git_local
                .worktrees
                .iter()
                .filter(|w| w.sync_status == "UNSAVED EDITS" || w.sync_status == "NOT PUSHED")
                .count();

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);

                if cfg.ai_fleet.enabled
                    && draw_clickable_hud_chip(
                        ui,
                        &format!("NEEDS YOU: {:>2}", needs_you),
                        if needs_you > 0 {
                            PillTone::Crit
                        } else {
                            PillTone::Muted
                        },
                        needs_you > 0,
                    )
                    .on_hover_text("Jump to AI Fleet waiting sessions")
                    .clicked()
                {
                    self.deck_mode = "ai".into();
                }

                if cfg.show_code_deck {
                    if draw_clickable_hud_chip(
                        ui,
                        &format!("STALE PRs: {:>2}", stale_prs),
                        if stale_prs > 0 {
                            PillTone::Crit
                        } else {
                            PillTone::Muted
                        },
                        stale_prs > 0,
                    )
                    .on_hover_text("Jump to stale Pull Requests")
                    .clicked()
                    {
                        self.deck_mode = "code".into();
                        if stale_prs > 0 {
                            self.pr_filter = "stale".into();
                        }
                    }

                    if draw_clickable_hud_chip(
                        ui,
                        &format!("LOCAL PENDING: {:>2}", unpushed),
                        if unpushed > 0 {
                            PillTone::Warn
                        } else {
                            PillTone::Muted
                        },
                        unpushed > 0,
                    )
                    .on_hover_text("Jump to local worktrees with unsaved/unpushed changes")
                    .clicked()
                    {
                        self.deck_mode = "code".into();
                        self.wt_view = "active".into();
                    }
                }
            });
        }

        ui.add_space(4.5);

        // Row 3: Dynamic Deck Switcher + Repo Filter + Sync + Settings + Zoom Controls
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.5);

            let mut decks = vec![("all".into(), "ALL DECKS".into()), ("rigs".into(), "01 COMPUTE".into())];
            if cfg.show_code_deck {
                decks.push(("code".into(), "02 CODE & PRs".into()));
            }
            if cfg.ai_fleet.enabled {
                decks.push(("ai".into(), "03 AI FLEET".into()));
            }
            if decks.len() > 2 {
                holo_segmented_bar(ui, &decks, &mut self.deck_mode, LOCAL_ACCENT);
                ui.add_space(4.0);
            }

            if cfg.show_code_deck {
                let mut repos: Vec<(String, String)> = vec![("ALL".into(), "All Repos".into())];
                for r in &snap.github.repos {
                    if !r.slug.is_empty()
                        && !repos
                            .iter()
                            .any(|(k, _)| k.eq_ignore_ascii_case(&r.slug))
                    {
                        repos.push((r.slug.clone(), r.name.clone()));
                    }
                }
                for r in &snap.git_local.repos {
                    let key = if !r.repo_slug.is_empty() {
                        r.repo_slug.clone()
                    } else {
                        r.repo_name.clone()
                    };
                    if !key.is_empty() && !repos.iter().any(|(k, _)| k.eq_ignore_ascii_case(&key)) {
                        repos.push((key, r.repo_name.clone()));
                    }
                }
                if repos.len() > 1 {
                    holo_segmented_bar(ui, &repos, &mut self.repo_filter, CODE_ACCENT);
                    ui.add_space(4.0);
                }
            }

            if holo_action_button(ui, "⟳ SYNC ALL", LOCAL_ACCENT)
                .on_hover_text("Refresh all telemetry decks immediately (F5)")
                .clicked()
            {
                self.triggers.trigger_all();
                self.show_toast("Synchronizing all telemetry decks...");
            }

            if holo_action_button(ui, "⚙ SETTINGS", REMOTE_VIOLET_ALT)
                .on_hover_text("Configure hardware, remote SSH cluster nodes, Git/GitHub & AI feeds")
                .clicked()
            {
                self.open_settings();
            }

            if holo_mini_button(ui, " − ", BORDER_BRIGHT)
                .on_hover_text("Scale down UI (Ctrl -)")
                .clicked()
            {
                let z = self.ui_zoom - 0.05;
                self.set_zoom(ctx, z);
            }
            if holo_mini_button(
                ui,
                &format!("{:.0}%", self.ui_zoom * 100.0),
                LOCAL_ACCENT,
            )
            .on_hover_text("Reset UI scale to 100% (Ctrl 0)")
            .clicked()
            {
                self.set_zoom(ctx, 1.0);
            }
            if holo_mini_button(ui, " + ", BORDER_BRIGHT)
                .on_hover_text("Scale up UI (Ctrl +)")
                .clicked()
            {
                let z = self.ui_zoom + 0.05;
                self.set_zoom(ctx, z);
            }
        });
    }

    // ========================================================================
    // BUILT-IN 2046 SETTINGS MODAL (DYNAMIC 0..N CLUSTER + MODULAR DECKS!)
    // ========================================================================
    fn render_settings_modal(&mut self, ctx: &egui::Context) {
        let mut open = self.settings_open;
        let mut save_clicked = false;
        let mut cancel_clicked = false;

        egui::Window::new("COREDECK // CONFIGURATION")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(660.0)
            .default_height(610.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                Frame::none()
                    .fill(Color32::from_rgb(7, 12, 22))
                    .stroke(Stroke::new(1.5_f32, with_alpha(LOCAL_ACCENT, 190)))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(Margin::same(14.0)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Saves live to {}",
                        self.config_save_path.display()
                    ))
                    .monospace()
                    .size(10.8)
                    .color(TEXT_DIM),
                );
                ui.add_space(6.0);

                ScrollArea::vertical()
                    .max_height(490.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let d = &mut self.settings_draft;

                        holo_sub_heading(ui, "01 // LOCAL MACHINE & ACTIVE DECKS", LOCAL_ACCENT);
                        ui.add_space(3.0);
                        setting_row(ui, "Node Callsign (blank = auto)", &mut d.local_name, "e.g. M5-STUDIO / AI-RIG");
                        setting_row(ui, "Role Badge (blank = auto)", &mut d.local_role, "auto-detected from CPU/GPU/Unified RAM");
                        setting_row(ui, "Drives / Mounts CSV (blank = auto)", &mut d.local_disks, "Windows: C, D  |  macOS/Linux: /, /data");
                        setting_row(ui, "Watched Processes CSV", &mut d.local_procs, "ollama, vllm, python3, blender, cargo");
                        setting_row(ui, "Timezone ('local' or IANA)", &mut d.timezone, "local or America/Chicago");
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Local Service Port (0=off)").size(11.5).color(TEXT_DIM));
                            ui.add(egui::TextEdit::singleline(&mut d.local_svc_port).desired_width(70.0));
                            ui.label(RichText::new("Label").size(11.5).color(TEXT_DIM));
                            ui.add(egui::TextEdit::singleline(&mut d.local_svc_label).desired_width(80.0));
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut d.show_code_deck, "Show Deck 02 (Git Worktrees & GitHub PRs)")
                                .on_hover_cursor(CursorIcon::PointingHand);
                            ui.checkbox(&mut d.ai_enabled, "Show Deck 03 (AI Agent Fleet)")
                                .on_hover_cursor(CursorIcon::PointingHand);
                        });

                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            holo_sub_heading(
                                ui,
                                "02 // REMOTE SSH CLUSTER NODES (WINDOWS / LINUX / MACOS)",
                                REMOTE_VIOLET,
                            );
                            if holo_mini_button(ui, "+ ADD REMOTE NODE", EMERALD_ACCENT).clicked() {
                                let next_num = d.remotes.len() + 2;
                                d.remotes.push(RemoteNodeDraft {
                                    id: format!("node-{next_num}"),
                                    enabled: true,
                                    name: format!("NODE-{next_num:02}"),
                                    role_label: String::new(),
                                    ssh_host: String::new(),
                                    os_kind: "auto".into(),
                                    accent: String::new(),
                                    service_port: "0".into(),
                                    service_label: "API".into(),
                                    logs_dir: String::new(),
                                    procs: "python, python3, vllm, llama-server, ollama, blender, cargo".into(),
                                });
                            }
                        });
                        ui.add_space(3.0);

                        if d.remotes.is_empty() {
                            ui.label(
                                RichText::new("Single-machine mode active (0 remote nodes). Click '+ ADD REMOTE NODE' to link any Windows, macOS Apple Silicon, or Linux NVIDIA/AMD server over SSH.")
                                    .size(11.2)
                                    .color(TEXT_MUTED),
                            );
                        } else {
                            let mut remove_idx: Option<usize> = None;
                            for (idx, rn) in d.remotes.iter_mut().enumerate() {
                                let pal = remote_node_palette(&rn.accent, idx);
                                Frame::none()
                                    .fill(Color32::from_rgb(10, 16, 28))
                                    .stroke(Stroke::new(1.0_f32, with_alpha(pal.accent, 110)))
                                    .rounding(Rounding::same(5.0))
                                    .inner_margin(Margin::same(9.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut rn.enabled, format!("NODE {:02} ENABLED", idx + 2))
                                                .on_hover_cursor(CursorIcon::PointingHand);
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if holo_mini_button(ui, "✕ REMOVE", PLASMA_RED).clicked() {
                                                    remove_idx = Some(idx);
                                                }
                                            });
                                        });
                                        setting_row(ui, "Callsign", &mut rn.name, "e.g. M5-STUDIO / DGX-128 / BUILD-PC");
                                        setting_row(ui, "SSH Host / Alias", &mut rn.ssh_host, "e.g. user@10.0.0.25 or ~/.ssh/config alias");
                                        setting_row(ui, "Role Badge (blank = auto)", &mut rn.role_label, "auto-detected from remote hardware");
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Target OS:").size(11.3).color(TEXT_DIM));
                                            let os_opts = [
                                                ("auto".into(), "Auto".into()),
                                                ("linux".into(), "Linux".into()),
                                                ("macos".into(), "macOS".into()),
                                                ("windows".into(), "Windows".into()),
                                            ];
                                            holo_segmented_bar(ui, &os_opts, &mut rn.os_kind, pal.accent);
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Color Rail:").size(11.3).color(TEXT_DIM));
                                            let col_opts = [
                                                ("".into(), "Auto".into()),
                                                ("violet".into(), "Violet".into()),
                                                ("emerald".into(), "Emerald".into()),
                                                ("amber".into(), "Amber".into()),
                                                ("sky".into(), "Sky".into()),
                                                ("rose".into(), "Rose".into()),
                                            ];
                                            holo_segmented_bar(ui, &col_opts, &mut rn.accent, pal.accent);
                                        });
                                        setting_row(ui, "Watched Procs CSV", &mut rn.procs, "vllm, ollama, python3, blender");
                                        setting_row(ui, "Job Logs Dir (optional)", &mut rn.logs_dir, "e.g. /var/log/jobs or C:\\jobs\\logs");
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("Service Port (0=off)").size(11.3).color(TEXT_DIM));
                                            ui.add(egui::TextEdit::singleline(&mut rn.service_port).desired_width(68.0));
                                            ui.label(RichText::new("Label").size(11.3).color(TEXT_DIM));
                                            ui.add(egui::TextEdit::singleline(&mut rn.service_label).desired_width(78.0));
                                        });
                                    });
                                ui.add_space(5.0);
                            }
                            if let Some(ri) = remove_idx {
                                d.remotes.remove(ri);
                            }
                        }

                        if d.show_code_deck {
                            ui.add_space(10.0);
                            holo_sub_heading(
                                ui,
                                "03 // GIT WORKTREES & GITHUB PRs (VIA `gh` CLI)",
                                CODE_ACCENT,
                            );
                            ui.add_space(3.0);
                            setting_multiline(
                                ui,
                                "Project Folders (1 path per line — auto-discovers repos)",
                                &mut d.projects_dirs,
                                2,
                            );
                            setting_multiline(
                                ui,
                                "Extra Worktree Folders (1 path per line, optional)",
                                &mut d.worktree_dirs,
                                2,
                            );
                            setting_multiline(
                                ui,
                                "Extra GitHub Repos (owner/repo or owner/repo | path)",
                                &mut d.manual_repos,
                                2,
                            );
                            setting_row(ui, "Stale PR Alert Hours", &mut d.stale_pr_hours, "48");
                        }

                        if d.ai_enabled {
                            ui.add_space(10.0);
                            holo_sub_heading(ui, "04 // AI AGENT FLEET & ACTIVITY LOG", FLEET_ACCENT);
                            ui.add_space(3.0);
                            ui.checkbox(
                                &mut d.ai_detect_codex,
                                "Auto-detect Codex CLI/Desktop (~/.codex/session_index.jsonl)",
                            )
                            .on_hover_cursor(CursorIcon::PointingHand);
                            setting_row(
                                ui,
                                "Custom Sessions JSON File",
                                &mut d.ai_sessions_file,
                                "optional path to sessions.json",
                            );
                            setting_row(
                                ui,
                                "Markdown Activity Log",
                                &mut d.ai_activity_md,
                                "optional path to ACTIVITY.md",
                            );
                        }

                        ui.add_space(10.0);
                        holo_sub_heading(ui, "05 // REFRESH INTERVALS (SECONDS)", LOCAL_ACCENT);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Local HW:").size(11.5).color(TEXT_DIM));
                            ui.add(egui::TextEdit::singleline(&mut d.int_local_hw).desired_width(45.0));
                            ui.label(RichText::new("Remote Stream:").size(11.5).color(TEXT_DIM));
                            ui.add(egui::TextEdit::singleline(&mut d.int_remote).desired_width(45.0));
                            ui.label(RichText::new("GitHub:").size(11.5).color(TEXT_DIM));
                            ui.add(egui::TextEdit::singleline(&mut d.int_github).desired_width(45.0));
                        });
                    });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if holo_action_button(ui, "✓ SAVE & APPLY", NEON_GREEN).clicked() {
                        save_clicked = true;
                    }
                    if holo_action_button(ui, "✕ CANCEL", PLASMA_RED).clicked() {
                        cancel_clicked = true;
                    }
                });
            });

        self.settings_open = open;
        if save_clicked {
            self.save_settings();
        } else if cancel_clicked {
            self.settings_open = false;
        }
    }

    // ========================================================================
    // PRIORITY ALERTS RIBBON
    // ========================================================================
    fn render_alerts(&self, ui: &mut Ui, snap: &TowerState) {
        if snap.alerts.is_empty() {
            return;
        }
        let cols = (ui.available_width() / 430.0).floor().clamp(1.0, 3.0) as usize;
        for row in snap.alerts.chunks(cols) {
            ui.columns(row.len(), |columns| {
                for (i, a) in row.iter().enumerate() {
                    let (top_c, bot_c, accent, pill_t, tag) = if a.critical {
                        (
                            Color32::from_rgb(38, 11, 22),
                            Color32::from_rgb(20, 7, 14),
                            PLASMA_RED,
                            PillTone::Crit,
                            "PRIORITY",
                        )
                    } else {
                        (
                            Color32::from_rgb(36, 24, 9),
                            Color32::from_rgb(19, 13, 6),
                            SOLAR_AMBER,
                            PillTone::Warn,
                            "ADVISORY",
                        )
                    };
                    let col_ui = &mut columns[i];
                    let outer_w = col_ui.available_width();
                    let bg_idx = col_ui.painter().add(Shape::Noop);
                    let resp = Frame::none()
                        .inner_margin(Margin::symmetric(12.0, 8.5))
                        .show(col_ui, |ui| {
                            let iw = (outer_w - 24.0).max(30.0);
                            ui.set_min_width(iw);
                            ui.set_max_width(iw);
                            ui.horizontal_wrapped(|ui| {
                                draw_hud_chip(ui, tag, pill_t, true);
                                ui.label(RichText::new(&a.title).strong().color(TEXT).size(12.4));
                            });
                            if !a.detail.is_empty() {
                                ui.label(RichText::new(&a.detail).color(TEXT_DIM).size(11.4));
                            }
                        })
                        .response;
                    col_ui.painter().set(
                        bg_idx,
                        build_chamfered_panel_shape(
                            resp.rect,
                            7.0,
                            top_c,
                            bot_c,
                            with_alpha(accent, 145),
                            accent,
                            true,
                        ),
                    );
                }
            });
            ui.add_space(6.0);
        }
        ui.add_space(5.0);
    }

    // ========================================================================
    // NODE 01 // LOCAL COMPUTE NODE (ADAPTS TO ANY PC, MAC M1-M5, OR AI RIG!)
    // ========================================================================
    fn render_local_node_card(&mut self, ui: &mut Ui, snap: &TowerState, show_add_node_btn: bool) {
        let d = &snap.local;
        let sub = if d.updated_ts.is_empty() {
            "INITIALIZING SENSORS...".into()
        } else {
            format!("LIVE · {}", d.updated_ts)
        };

        let total_watts: f32 = d.gpus.iter().filter_map(|g| g.power_w).sum();
        let has_power = d.gpus.iter().any(|g| g.power_w.is_some());
        let free_gpus = d.gpus.iter().filter(|g| g.state == "FREE").count();
        let total_free_gb: f32 = d.disks.iter().map(|dk| dk.free_gb).sum();
        let gpu_names: String = if d.gpus.is_empty() {
            "CPU / INTEGRATED GRAPHICS".into()
        } else {
            d.gpus
                .iter()
                .map(|g| g.short_name.as_str())
                .collect::<Vec<_>>()
                .join(" + ")
        };
        let hw_summary = format!(
            "{} ({}T)  ·  {}",
            if d.cpu_model.is_empty() {
                "LOCAL CPU"
            } else {
                &d.cpu_model
            },
            d.logical_cores,
            gpu_names
        );

        let kpis = [
            (
                if has_power {
                    "GPU POWER"
                } else if d.is_unified_memory {
                    "MEMORY ARCH"
                } else {
                    "OS PLATFORM"
                },
                if has_power {
                    format!("⚡ {total_watts:.0} W")
                } else if d.is_unified_memory {
                    format!("{} UNIFIED", format_gb(d.ram.total_gb))
                } else {
                    d.os_label.clone()
                },
                LOCAL_ACCENT_TEXT,
            ),
            (
                "ACCELERATORS",
                if d.gpus.is_empty() {
                    "CPU ONLY".into()
                } else {
                    format!("{free_gpus}/{} FREE", d.gpus.len())
                },
                if d.gpus.is_empty() {
                    TEXT_DIM
                } else if free_gpus > 0 {
                    NEON_GREEN
                } else {
                    SOLAR_AMBER
                },
            ),
            (
                "STORAGE FREE",
                format_gb(total_free_gb),
                LOCAL_ACCENT,
            ),
            (
                if d.service_port > 0 {
                    "SERVICE LINK"
                } else if d.is_unified_memory {
                    "UNIFIED FREE"
                } else {
                    "RAM FREE"
                },
                if d.service_port > 0 {
                    if d.service_online {
                        format!(":{} LIVE", d.service_port)
                    } else {
                        "STANDBY".into()
                    }
                } else {
                    format_gb(d.ram.free_gb)
                },
                if d.service_port > 0 && d.service_online {
                    NEON_GREEN
                } else {
                    LOCAL_ACCENT_TEXT
                },
            ),
        ];

        let mut add_node_clicked = false;
        node_holo_bay(
            ui,
            NodeVisualSpec {
                node_code: "NODE 01 // LOCAL COMPUTE NODE",
                callsign: if d.name.is_empty() { "LOCAL-NODE" } else { &d.name },
                form_badge: if d.role_label.is_empty() {
                    "WORKSTATION · LOCAL"
                } else {
                    &d.role_label
                },
                hw_summary: &hw_summary,
                status_sub: &sub,
                accent: LOCAL_ACCENT,
                deep_tint: LOCAL_DEEP,
                badge_tone: PillTone::LocalCyan,
                is_remote: false,
                online: true,
                kpis: &kpis,
            },
            |ui| {
                if d.is_unified_memory {
                    draw_hud_chip(ui, "UNIFIED MEMORY", PillTone::Ok, true);
                }
                if let Some(ct) = d.cpu_temp_c {
                    draw_thermal_chip(ui, "CPU", ct);
                }
                for g in &d.gpus {
                    if let Some(gt) = g.temp_c {
                        let short = g.short_name.replace("RTX ", "");
                        draw_thermal_chip(ui, &short, gt as f32);
                    }
                }
                if show_add_node_btn
                    && holo_mini_button(ui, "+ ADD REMOTE NODE", EMERALD_ACCENT)
                        .on_hover_text("Link additional Windows, macOS, or Linux SSH nodes")
                        .clicked()
                {
                    add_node_clicked = true;
                }
            },
            |ui| {
                let inner_w = ui.available_width();
                let hist_cpu = snap.history.local.cpu.as_vec();
                let hist_ram = snap.history.local.ram.as_vec();
                let cpu_sub = if d.cpu_temp_c.is_some() {
                    format!("{} THREADS · LIVE THERMAL", d.logical_cores)
                } else {
                    format!("{} LOGICAL CORES · {}", d.logical_cores, d.os_label)
                };
                let mem_title = if d.memory_label.is_empty() {
                    "SYSTEM MEMORY"
                } else {
                    &d.memory_label
                };
                let mem_sub = format!(
                    "{}  ({} FREE)",
                    format_mem_pair(d.ram.used_gb, d.ram.total_gb),
                    format_gb(d.ram.free_gb)
                );

                if inner_w >= 500.0 {
                    ui.columns(2, |cols| {
                        holo_metric_module(
                            &mut cols[0],
                            "CPU CORE LOAD",
                            d.cpu_pct,
                            d.cpu_temp_c,
                            &cpu_sub,
                            LOCAL_ACCENT,
                            &hist_cpu,
                        );
                        holo_metric_module(
                            &mut cols[1],
                            mem_title,
                            d.ram.pct,
                            None,
                            &mem_sub,
                            if d.is_unified_memory {
                                EMERALD_ACCENT
                            } else {
                                LOCAL_ACCENT
                            },
                            &hist_ram,
                        );
                    });
                } else {
                    holo_metric_module(
                        ui,
                        "CPU CORE LOAD",
                        d.cpu_pct,
                        d.cpu_temp_c,
                        &cpu_sub,
                        LOCAL_ACCENT,
                        &hist_cpu,
                    );
                    ui.add_space(4.0);
                    holo_metric_module(
                        ui,
                        mem_title,
                        d.ram.pct,
                        None,
                        &mem_sub,
                        if d.is_unified_memory {
                            EMERALD_ACCENT
                        } else {
                            LOCAL_ACCENT
                        },
                        &hist_ram,
                    );
                }

                // Dynamic 0..N GPU Grid (1 = full-width, 2/4 = 2-col, 3/6/8 on ultrawide = up to 3-col!)
                render_gpu_grid(
                    ui,
                    &d.gpus,
                    &snap.history.local.gpus,
                    LOCAL_ACCENT,
                    inner_w,
                );

                // Auto-Detected Storage Drives / Mounts
                if !d.disks.is_empty() {
                    ui.add_space(4.0);
                    let cols_per_row = d.disks.len().clamp(1, 4);
                    if inner_w >= 500.0 && cols_per_row >= 2 {
                        for row in d.disks.chunks(cols_per_row) {
                            ui.columns(row.len(), |cols| {
                                for (idx, dk) in row.iter().enumerate() {
                                    render_holo_disk(&mut cols[idx], dk, LOCAL_ACCENT);
                                }
                            });
                        }
                    } else {
                        for (idx, dk) in d.disks.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(3.0);
                            }
                            render_holo_disk(ui, dk, LOCAL_ACCENT);
                        }
                    }
                }

                // Active Local Workloads
                ui.add_space(5.0);
                holo_sub_heading(ui, "ACTIVE WATCHED PROCESSES", LOCAL_ACCENT);
                if d.processes.is_empty() {
                    empty_holo_box(ui, "Compute lanes clear — no watched heavy processes running.");
                } else {
                    let total_ram_mb = (d.ram.total_gb * 1024.0).max(1024.0);
                    if inner_w >= 540.0 && d.processes.len() >= 2 {
                        for pair in d.processes.chunks(2) {
                            if pair.len() == 2 {
                                ui.columns(2, |cols| {
                                    render_local_proc_tile(&mut cols[0], &pair[0], total_ram_mb);
                                    render_local_proc_tile(&mut cols[1], &pair[1], total_ram_mb);
                                });
                            } else {
                                render_local_proc_tile(ui, &pair[0], total_ram_mb);
                            }
                        }
                    } else {
                        for p in &d.processes {
                            render_local_proc_tile(ui, p, total_ram_mb);
                        }
                    }
                }
            },
        );

        if add_node_clicked {
            self.open_settings();
        }
    }

    // ========================================================================
    // NODE 02..N // ADAPTIVE MULTI-OS REMOTE SSH NODES (WIN / LINUX / MACOS)
    // ========================================================================
    fn render_remote_node_card(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        l: &RemoteNodeSnapshot,
        ridx: usize,
        snap: &TowerState,
    ) {
        let pal = remote_node_palette(&l.accent, ridx);
        let sub = if l.online {
            format!("SSH STREAM · {}", l.updated_ts)
        } else if !l.last_seen_ts.is_empty() {
            format!("OFFLINE · LAST SEEN {}", l.last_seen_ts)
        } else if l.loaded {
            "SSH UNREACHABLE".into()
        } else {
            "HANDSHAKING SSH...".into()
        };

        let total_watts: f32 = l.gpus.iter().filter_map(|g| g.power_w).sum();
        let has_power = l.gpus.iter().any(|g| g.power_w.is_some());
        let running_jobs = l.jobs.iter().filter(|j| j.state == "running").count();
        let hw_summary = {
            let mut parts = Vec::new();
            if !l.cpu_model.is_empty() {
                if l.logical_cores > 0 {
                    parts.push(format!("{} ({}T)", l.cpu_model, l.logical_cores));
                } else {
                    parts.push(l.cpu_model.clone());
                }
            }
            if !l.gpus.is_empty() {
                parts.push(
                    l.gpus
                        .iter()
                        .map(|g| g.short_name.as_str())
                        .collect::<Vec<_>>()
                        .join(" + "),
                );
            }
            if parts.is_empty() {
                format!("SSH TARGET: {}", l.ssh_host)
            } else {
                parts.join("  ·  ")
            }
        };

        let disk_hdr = if l.disk_label.is_empty() {
            "STORAGE FREE".into()
        } else {
            format!("{} FREE", l.disk_label)
        };
        let kpis = [
            (
                if has_power {
                    "GPU POWER"
                } else if l.is_unified_memory {
                    "MEMORY POOL"
                } else {
                    "REMOTE OS"
                },
                if has_power {
                    format!("⚡ {total_watts:.0} W")
                } else if l.is_unified_memory {
                    format!("{} UNIFIED", format_gb(l.ram.total_gb))
                } else {
                    l.os_label.clone()
                },
                pal.text,
            ),
            (
                if l.service_port > 0 {
                    "SERVICE PORT"
                } else {
                    "SSH STREAM"
                },
                if l.service_port > 0 {
                    if !l.online {
                        "OFFLINE".into()
                    } else if l.service_online {
                        format!(":{} READY", l.service_port)
                    } else {
                        "STANDBY".into()
                    }
                } else if l.online {
                    "ACTIVE".into()
                } else {
                    "OFFLINE".into()
                },
                if l.online && (l.service_port == 0 || l.service_online) {
                    NEON_GREEN
                } else {
                    TEXT_MUTED
                },
            ),
            (
                disk_hdr.as_str(),
                l.disk_free_gb.map(format_gb).unwrap_or_else(|| "--".into()),
                pal.accent,
            ),
            (
                if !l.jobs.is_empty() || !l.logs_dir.is_empty() {
                    "REMOTE JOBS"
                } else {
                    "GPUs"
                },
                if !l.jobs.is_empty() || !l.logs_dir.is_empty() {
                    if running_jobs > 0 {
                        format!("{running_jobs} ACTIVE")
                    } else {
                        format!("{} LOGGED", l.jobs.len())
                    }
                } else if l.gpus.is_empty() {
                    "CPU ONLY".into()
                } else {
                    let free_cnt = l.gpus.iter().filter(|g| g.state == "FREE").count();
                    format!("{free_cnt}/{} FREE", l.gpus.len())
                },
                if running_jobs > 0 || (!l.gpus.is_empty() && l.gpus.iter().any(|g| g.state == "FREE")) {
                    NEON_GREEN
                } else {
                    TEXT_DIM
                },
            ),
        ];

        let node_code = format!("NODE {:02} // {}", ridx + 2, l.os_label);
        let mut poll_clicked = false;
        let mut open_job: Option<String> = None;

        node_holo_bay(
            ui,
            NodeVisualSpec {
                node_code: &node_code,
                callsign: if l.name.is_empty() { "REMOTE-NODE" } else { &l.name },
                form_badge: if l.role_label.is_empty() {
                    "REMOTE NODE · SSH STREAM"
                } else {
                    &l.role_label
                },
                hw_summary: &hw_summary,
                status_sub: &sub,
                accent: pal.accent,
                deep_tint: pal.deep,
                badge_tone: pal.tone,
                is_remote: true,
                online: l.online,
                kpis: &kpis,
            },
            |ui| {
                if l.online {
                    if l.is_unified_memory {
                        draw_hud_chip(ui, "UNIFIED MEMORY", PillTone::Ok, true);
                    }
                    if let Some(ct) = l.cpu_temp_c {
                        draw_thermal_chip(ui, "CPU", ct);
                    }
                    for g in &l.gpus {
                        if let Some(gt) = g.temp_c {
                            let short = g.short_name.replace("RTX ", "").replace(" Laptop GPU", "");
                            draw_thermal_chip(ui, &short, gt as f32);
                        }
                    }
                    if l.service_port > 0 {
                        if l.service_online {
                            draw_hud_chip(
                                ui,
                                &format!("{} :{} READY", l.service_label, l.service_port),
                                pal.tone,
                                true,
                            );
                        } else {
                            draw_hud_chip(
                                ui,
                                &format!("{} :{} OFF", l.service_label, l.service_port),
                                PillTone::Warn,
                                false,
                            );
                        }
                    }
                }
                if holo_mini_button(ui, "⟳ RECONNECT SSH", pal.accent)
                    .on_hover_text("Reconnect remote SSH telemetry stream")
                    .clicked()
                {
                    poll_clicked = true;
                }
            },
            |ui| {
                if !l.online {
                    let msg = if !l.loaded {
                        format!("Establishing encrypted SSH telemetry stream to {}...", l.ssh_host)
                    } else {
                        format!(
                            "Remote node offline or unreachable over SSH ({}) — {}",
                            l.ssh_host, l.error
                        )
                    };
                    empty_holo_box(ui, &msg);
                    return;
                }

                let inner_w = ui.available_width();
                let node_hist = snap.history.remotes.get(&l.id);
                let hist_cpu = node_hist.map(|h| h.cpu.as_vec()).unwrap_or_default();
                let hist_ram = node_hist.map(|h| h.ram.as_vec()).unwrap_or_default();
                let empty_gpu_hist: Vec<RingSeries> = Vec::new();
                let gpu_hists = node_hist.map(|h| &h.gpus).unwrap_or(&empty_gpu_hist);

                let disk_txt = l
                    .disk_free_gb
                    .map(|g| format!("  ·  {} {} FREE", l.disk_label, format_gb(g)))
                    .unwrap_or_default();
                let mem_title = if l.memory_label.is_empty() {
                    "REMOTE MEMORY"
                } else {
                    &l.memory_label
                };
                let mem_sub = format!("{}{disk_txt}", format_mem_pair(l.ram.used_gb, l.ram.total_gb));
                let cpu_sub = if l.logical_cores > 0 {
                    format!("{} CORES · {}", l.logical_cores, l.os_label)
                } else {
                    format!("STREAMING · {}", l.os_label)
                };

                if inner_w >= 500.0 {
                    ui.columns(2, |cols| {
                        holo_metric_module(
                            &mut cols[0],
                            "REMOTE CPU LOAD",
                            l.cpu_pct,
                            l.cpu_temp_c,
                            &cpu_sub,
                            pal.accent,
                            &hist_cpu,
                        );
                        holo_metric_module(
                            &mut cols[1],
                            mem_title,
                            l.ram.pct,
                            None,
                            &mem_sub,
                            pal.alt,
                            &hist_ram,
                        );
                    });
                } else {
                    holo_metric_module(
                        ui,
                        "REMOTE CPU LOAD",
                        l.cpu_pct,
                        l.cpu_temp_c,
                        &cpu_sub,
                        pal.accent,
                        &hist_cpu,
                    );
                    ui.add_space(4.0);
                    holo_metric_module(
                        ui,
                        mem_title,
                        l.ram.pct,
                        None,
                        &mem_sub,
                        pal.alt,
                        &hist_ram,
                    );
                }

                // Multi-GPU Grid for Remote Node (0..N GPUs!) + SoC/Storage/Procs Module
                if l.gpus.len() == 1 && inner_w >= 540.0 {
                    ui.add_space(4.0);
                    ui.columns(2, |cols| {
                        let h0 = gpu_hists.first().map(RingSeries::as_vec).unwrap_or_default();
                        holo_gpu_module(&mut cols[0], &l.gpus[0], false, pal.accent, &h0);
                        holo_remote_soc_module(&mut cols[1], l, pal);
                    });
                } else {
                    render_gpu_grid(ui, &l.gpus, gpu_hists, pal.accent, inner_w);
                    ui.add_space(4.0);
                    holo_remote_soc_module(ui, l, pal);
                }

                if !l.jobs.is_empty() {
                    ui.add_space(5.0);
                    holo_sub_heading(
                        ui,
                        "REMOTE JOB LOGS (CLICK STREAM FOR LIVE TAIL)",
                        pal.accent,
                    );
                    let jobs_slice: Vec<&RemoteJob> = l.jobs.iter().take(6).collect();
                    if inner_w >= 540.0 && jobs_slice.len() >= 2 {
                        for pair in jobs_slice.chunks(2) {
                            if pair.len() == 2 {
                                ui.columns(2, |cols| {
                                    if render_remote_job_tile(&mut cols[0], pair[0], pal) {
                                        open_job = Some(pair[0].name.clone());
                                    }
                                    if render_remote_job_tile(&mut cols[1], pair[1], pal) {
                                        open_job = Some(pair[1].name.clone());
                                    }
                                });
                            } else if render_remote_job_tile(ui, pair[0], pal) {
                                open_job = Some(pair[0].name.clone());
                            }
                        }
                    } else {
                        for j in jobs_slice {
                            if render_remote_job_tile(ui, j, pal) {
                                open_job = Some(j.name.clone());
                            }
                        }
                    }
                }
            },
        );

        if let Some(job_nm) = open_job {
            self.open_log_drawer(ctx, l, &job_nm);
        }
        if poll_clicked {
            self.triggers.remote.store(true, Ordering::Relaxed);
            self.show_toast(format!("Reconnecting SSH stream to {}...", l.name));
        }
    }

    // ========================================================================
    // DECK 02 // GITHUB & LOCAL WORKTREES
    // ========================================================================
    fn render_github_and_worktrees_card(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        cfg: &Config,
        snap: &TowerState,
        wide_two_col: bool,
    ) {
        let gh = &snap.github;
        let gl = &snap.git_local;
        let cache_tag = if gh.cached { " · CACHED" } else { "" };
        let sub = format!(
            "{} OPEN PRs · SYNCED {}{}",
            gh.open_prs.len(),
            if gh.updated_ts.is_empty() {
                "--"
            } else {
                &gh.updated_ts
            },
            cache_tag
        );

        let mut refresh_gh = false;
        let mut open_cfg = false;
        let mut search_buf = self.pr_search.clone();
        holo_card_frame(
            ui,
            "ORBITAL CODEBASE // GITHUB & WORKTREES",
            &sub,
            CODE_ACCENT,
            |ui| {
                let search_w = (ui.available_width() * 0.45).clamp(130.0, 230.0);
                ui.add(
                    egui::TextEdit::singleline(&mut search_buf)
                        .hint_text("⌕ Filter PRs, branches, worktrees...")
                        .desired_width(search_w),
                );
                if holo_mini_button(ui, "⟳ SYNC GITHUB", CODE_ACCENT).clicked() {
                    refresh_gh = true;
                }
            },
            |ui| {
                if cfg.projects_dirs.is_empty()
                    && cfg.repos.is_empty()
                    && gl.worktrees.is_empty()
                    && gh.open_prs.is_empty()
                {
                    holo_row(ui, Some(CODE_ACCENT), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(
                                    "No project folders or GitHub repos configured yet (or disable Deck 02 in ⚙ SETTINGS for hardware-only mode).",
                                )
                                .color(TEXT_DIM),
                            );
                            if holo_mini_button(ui, "⚙ CONFIGURE DECK", LOCAL_ACCENT).clicked() {
                                open_cfg = true;
                            }
                        });
                    });
                    return;
                }

                if !gh.gh_available && !gh.repos.is_empty() {
                    holo_row(ui, Some(SOLAR_AMBER), |ui| {
                        ui.label(
                            RichText::new("GitHub CLI (`gh`) not detected — install GitHub CLI and run `gh auth login` to enable PR & CI tracking.")
                                .size(11.3)
                                .color(SOLAR_AMBER_TEXT),
                        );
                    });
                }

                let q = self.pr_search.trim().to_ascii_lowercase();
                let avail_w = ui.available_width();
                if wide_two_col && avail_w >= 1100.0 {
                    let gap = 14.0;
                    let left_w = ((avail_w - gap) * 0.59).floor();
                    let right_w = (avail_w - gap - left_w).max(260.0);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        ui.allocate_ui_with_layout(
                            Vec2::new(left_w, 10.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_max_width(left_w);
                                self.render_open_prs_panel(ui, ctx, gh, &q);
                            },
                        );
                        ui.allocate_ui_with_layout(
                            Vec2::new(right_w, 10.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_max_width(right_w);
                                self.render_worktrees_panel(ui, ctx, gl, &q);
                            },
                        );
                    });
                } else {
                    self.render_open_prs_panel(ui, ctx, gh, &q);
                    ui.add_space(10.0);
                    self.render_worktrees_panel(ui, ctx, gl, &q);
                }

                ui.add_space(9.0);
                let sep_r = ui.available_rect_before_wrap();
                paint_dual_horizon_line(
                    ui.painter(),
                    Pos2::new(sep_r.left(), sep_r.top()),
                    Pos2::new(sep_r.right(), sep_r.top()),
                    with_alpha(CODE_ACCENT, 110),
                    with_alpha(BORDER_SUBTLE, 90),
                );
                ui.add_space(7.0);

                if avail_w >= 680.0 {
                    ui.columns(2, |cols| {
                        self.render_actions_block(&mut cols[0], gh);
                        self.render_commits_block(&mut cols[1], gh);
                    });
                } else {
                    self.render_actions_block(ui, gh);
                    ui.add_space(8.0);
                    self.render_commits_block(ui, gh);
                }
            },
        );

        self.pr_search = search_buf;
        if refresh_gh {
            self.triggers.github.store(true, Ordering::Relaxed);
            self.show_toast("Refreshing GitHub Pull Requests & Actions...");
        }
        if open_cfg {
            self.open_settings();
        }
    }

    fn render_actions_block(&self, ui: &mut Ui, gh: &GithubSnapshot) {
        holo_sub_heading(ui, "GITHUB ACTIONS PIPELINES", CODE_ACCENT);
        let runs: Vec<&WorkflowRun> = gh
            .workflow_runs
            .iter()
            .filter(|r| self.matches_repo(&r.repo))
            .take(5)
            .collect();
        if runs.is_empty() {
            empty_holo_box(ui, "No recent GitHub Actions workflow runs.");
        } else {
            for r in runs {
                let stripe = match r.result.to_ascii_uppercase().as_str() {
                    "PASS" => NEON_GREEN,
                    "FAIL" => PLASMA_RED,
                    _ => SOLAR_AMBER,
                };
                holo_row(ui, Some(stripe), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let label = if !r.workflow.is_empty() {
                            &r.workflow
                        } else {
                            &r.title
                        };
                        if ui
                            .link(RichText::new(label).strong().color(LOCAL_ACCENT_TEXT))
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            open_external(&r.url);
                        }
                        draw_hud_chip(
                            ui,
                            &r.result,
                            tone_for_status(&r.result),
                            r.result.eq_ignore_ascii_case("RUNNING"),
                        );
                        ui.label(
                            RichText::new(format!("{} ago", r.age))
                                .monospace()
                                .size(11.0)
                                .color(TEXT_DIM),
                        );
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{} · {} · {}", r.repo_name, r.branch, r.title))
                                .size(11.0)
                                .color(TEXT_MUTED),
                        )
                        .truncate(),
                    );
                });
            }
        }
    }

    fn render_commits_block(&self, ui: &mut Ui, gh: &GithubSnapshot) {
        holo_sub_heading(ui, "RECENT MAINLINE COMMITS", CODE_ACCENT);
        let commits: Vec<&CommitInfo> = gh
            .recent_commits
            .iter()
            .filter(|c| self.matches_repo(&c.repo))
            .take(5)
            .collect();
        if commits.is_empty() {
            empty_holo_box(ui, "No recent main commits loaded yet.");
        } else {
            for c in commits {
                holo_row(ui, Some(CODE_ACCENT), |ui| {
                    if ui
                        .link(
                            RichText::new(format!("{}  {}", c.sha, c.message))
                                .strong()
                                .color(TEXT),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_external(&c.url);
                    }
                    ui.horizontal_wrapped(|ui| {
                        draw_hud_chip(ui, &c.repo_name, PillTone::Muted, false);
                        ui.label(RichText::new(&c.author).size(11.0).color(TEXT_DIM));
                        ui.label(
                            RichText::new(format!("{} ({} ago)", c.date_ts, c.age))
                                .monospace()
                                .size(10.8)
                                .color(TEXT_MUTED),
                        );
                    });
                });
            }
        }
    }

    fn render_open_prs_panel(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        gh: &GithubSnapshot,
        q: &str,
    ) {
        let prs: Vec<&PullRequest> = gh
            .open_prs
            .iter()
            .filter(|p| self.matches_repo(&p.repo))
            .filter(|p| match self.pr_filter.as_str() {
                "stale" => p.stale,
                "failing" => p.ci_status == "fail",
                "ready" => !p.is_draft,
                "draft" => p.is_draft,
                _ => true,
            })
            .filter(|p| {
                if q.is_empty() {
                    true
                } else {
                    let wt_nm = p
                        .worktree
                        .as_ref()
                        .map(|w| w.name.as_str())
                        .unwrap_or("");
                    format!(
                        "{} {} {} {} {} {}",
                        p.number, p.title, p.branch, p.repo, p.author, wt_nm
                    )
                    .to_ascii_lowercase()
                    .contains(q)
                }
            })
            .collect();

        let filters = [
            ("all".into(), "All".into()),
            ("stale".into(), "Stale".into()),
            ("failing".into(), "CI Fail".into()),
            ("ready".into(), "Ready".into()),
            ("draft".into(), "Draft".into()),
        ];
        holo_sub_heading(
            ui,
            &format!("OPEN PULL REQUESTS ({})", prs.len()),
            CODE_ACCENT,
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.5, 3.5);
            holo_segmented_bar(ui, &filters, &mut self.pr_filter, CODE_ACCENT);
        });

        if prs.is_empty() {
            empty_holo_box(ui, "No open pull requests match the active filter.");
            return;
        }

        let mut toast_msg: Option<String> = None;
        for p in prs {
            let stripe = pr_stripe_color(p);
            holo_row(ui, Some(stripe), |ui| {
                ui.horizontal_wrapped(|ui| {
                    draw_hud_chip(ui, &p.repo_name, PillTone::Muted, false);
                    if ui
                        .link(
                            RichText::new(format!("#{}", p.number))
                                .monospace()
                                .strong()
                                .color(LOCAL_ACCENT),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_external(&p.url);
                    }
                    if ui
                        .link(RichText::new(&p.title).strong().color(TEXT))
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_external(&p.url);
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    if p.stale {
                        draw_hud_chip(ui, "STALE", PillTone::Crit, true);
                    }
                    if p.is_draft {
                        draw_hud_chip(ui, "DRAFT", PillTone::Warn, false);
                    } else {
                        draw_hud_chip(ui, "READY", PillTone::LocalCyan, false);
                    }
                    if p.mergeable == "CONFLICTING" {
                        draw_hud_chip(ui, "CONFLICT", PillTone::Crit, true);
                    }
                    let ci_tone = match p.ci_status.as_str() {
                        "fail" => PillTone::Crit,
                        "pending" => PillTone::Warn,
                        "pass" => PillTone::Ok,
                        _ => PillTone::Muted,
                    };
                    draw_hud_chip(ui, &p.ci_summary, ci_tone, p.ci_status == "pass");
                    for fail_name in p.ci_failing_names.iter().take(3) {
                        draw_hud_chip(ui, fail_name, PillTone::Crit, false);
                    }
                    ui.label(
                        RichText::new(&p.branch)
                            .monospace()
                            .size(11.0)
                            .color(TEXT_DIM),
                    );
                    if holo_mini_button(ui, "COPY", CODE_ACCENT).clicked() {
                        ctx.copy_text(p.branch.clone());
                        toast_msg = Some(format!("Copied branch {}", p.branch));
                    }
                    ui.label(
                        RichText::new(format!("· {} ago", p.age))
                            .monospace()
                            .size(11.0)
                            .color(TEXT_DIM),
                    )
                    .on_hover_text(&p.updated_ts);

                    if let Some(ref wt) = p.worktree {
                        ui.label(
                            RichText::new(format!("· {}", wt.name))
                                .monospace()
                                .size(11.0)
                                .color(TEXT),
                        );
                        draw_hud_chip(ui, &wt.sync_status, tone_for_status(&wt.sync_status), false);
                        if holo_mini_button(ui, "FOLDER", LOCAL_ACCENT).clicked() {
                            open_external(&wt.path);
                        }
                    }
                });
            });
        }
        if let Some(m) = toast_msg {
            self.show_toast(m);
        }
    }

    fn render_worktrees_panel(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        gl: &GitLocalSnapshot,
        q: &str,
    ) {
        let wts: Vec<&WorktreeInfo> = gl
            .worktrees
            .iter()
            .filter(|w| {
                let key = if !w.repo_slug.is_empty() {
                    &w.repo_slug
                } else {
                    &w.repo_name
                };
                self.matches_repo(key)
            })
            .filter(|w| {
                if self.wt_view == "active" {
                    w.is_worktree
                        || w.dirty_count > 0
                        || w.unpushed_count > 0
                        || w.sync_status == "BEHIND MAIN"
                } else {
                    true
                }
            })
            .filter(|w| {
                if q.is_empty() {
                    true
                } else {
                    format!(
                        "{} {} {} {} {}",
                        w.folder_name, w.branch, w.repo_name, w.last_commit_subject, w.sync_status
                    )
                    .to_ascii_lowercase()
                    .contains(q)
                }
            })
            .collect();

        let views = [
            ("active".into(), "Active Worktrees".into()),
            ("all".into(), "All Repos".into()),
        ];
        holo_sub_heading(
            ui,
            &format!("LOCAL WORKTREES & REPOS ({})", wts.len()),
            CODE_ACCENT,
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.5, 3.5);
            holo_segmented_bar(ui, &views, &mut self.wt_view, CODE_ACCENT);
        });

        if wts.is_empty() {
            empty_holo_box(ui, "All local repositories clean and synchronized on main.");
            return;
        }

        let mut toast_msg: Option<String> = None;
        ScrollArea::vertical()
            .id_salt("wt_scroll")
            .max_height(390.0)
            .show(ui, |ui| {
                let sw = (ui.available_width() - 2.0).max(80.0);
                ui.set_max_width(sw);
                for w in wts {
                    let stripe = match w.sync_status.as_str() {
                        "CLEAN MAIN" => NEON_GREEN,
                        "PR OPEN" | "PUSHED" => LOCAL_ACCENT,
                        "UNSAVED EDITS" | "BEHIND MAIN" => SOLAR_AMBER,
                        "NOT PUSHED" => PLASMA_RED,
                        _ => REMOTE_VIOLET_ALT,
                    };
                    holo_row(ui, Some(stripe), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            draw_hud_chip(ui, &w.repo_name, PillTone::Muted, false);
                            ui.label(
                                RichText::new(&w.folder_name)
                                    .strong()
                                    .monospace()
                                    .color(TEXT),
                            );
                            draw_hud_chip(
                                ui,
                                &w.sync_status,
                                tone_for_status(&w.sync_status),
                                false,
                            );
                            if let Some(ref pr) = w.pr {
                                if ui
                                    .link(
                                        RichText::new(format!("#{} {}", pr.number, pr.state))
                                            .monospace()
                                            .size(11.0)
                                            .color(LOCAL_ACCENT),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    open_external(&pr.url);
                                }
                            }
                        });

                        let mut counts = Vec::new();
                        if w.dirty_count > 0 {
                            counts.push(format!("{} unsaved", w.dirty_count));
                        }
                        if w.unpushed_count > 0 {
                            counts.push(format!("{} unpushed", w.unpushed_count));
                        }
                        if w.behind_main > 0 {
                            counts.push(format!("{} behind main", w.behind_main));
                        }
                        if w.ahead_main > 0 {
                            counts.push(format!("+{} vs main", w.ahead_main));
                        }
                        let meta_s = if counts.is_empty() {
                            w.branch.clone()
                        } else {
                            format!("{} · {}", w.branch, counts.join(" · "))
                        };

                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(meta_s).monospace().size(11.0).color(TEXT_DIM));
                            if holo_mini_button(ui, "COPY PATH", CODE_ACCENT).clicked() {
                                ctx.copy_text(w.path.clone());
                                toast_msg = Some("Copied worktree path".into());
                            }
                            if holo_mini_button(ui, "OPEN", LOCAL_ACCENT).clicked() {
                                open_external(&w.path);
                            }
                        });

                        if !w.last_commit_subject.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{} ago · {} · {}",
                                        w.last_commit_age, w.short_sha, w.last_commit_subject
                                    ))
                                    .monospace()
                                    .size(10.8)
                                    .color(TEXT_MUTED),
                                )
                                .truncate(),
                            );
                        }
                    });
                }
            });

        if let Some(m) = toast_msg {
            self.show_toast(m);
        }
    }

    // ========================================================================
    // DECK 03 // AI AGENT FLEET & ACTIVITY FEED
    // ========================================================================
    fn render_ai_deck(&mut self, ui: &mut Ui, snap: &TowerState, wide_two_col: bool) {
        let ai = &snap.ai_fleet;
        let has_activity = !ai.activity.is_empty();
        if has_activity && wide_two_col {
            let avail_w = ui.available_width();
            let gap = 14.0;
            let left_w = ((avail_w - gap) * 0.62).floor();
            let right_w = (avail_w - gap - left_w).max(260.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 10.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_max_width(left_w);
                        self.render_ai_sessions_card(ui, ai);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 10.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_max_width(right_w);
                        self.render_activity_card(ui, ai);
                    },
                );
            });
        } else {
            self.render_ai_sessions_card(ui, ai);
            if has_activity {
                ui.add_space(10.0);
                self.render_activity_card(ui, ai);
            }
        }
    }

    fn render_ai_sessions_card(&mut self, ui: &mut Ui, ai: &AiFleetSnapshot) {
        let active_cnt = ai
            .sessions
            .iter()
            .filter(|s| s.status == "WORKING" || s.status == "RUNNING")
            .count();
        let hidden_s = if ai.hidden_done_count > 0 {
            format!(" (+{} archived)", ai.hidden_done_count)
        } else {
            String::new()
        };
        let sub = format!(
            "{} ACTIVE · {} TRACKED{}",
            active_cnt,
            ai.sessions.len(),
            hidden_s
        );

        let cur_tool = self.ai_tool.clone();
        let mut next_tool = cur_tool.clone();
        let mut tabs: Vec<(String, String)> = vec![("all".into(), "All".into())];
        for s in &ai.sessions {
            if !tabs.iter().any(|(k, _)| k.eq_ignore_ascii_case(&s.tool)) {
                tabs.push((s.tool.clone(), s.tag.clone()));
            }
        }

        holo_card_frame(
            ui,
            "AI AGENT SESSIONS",
            &sub,
            FLEET_ACCENT,
            |ui| {
                if tabs.len() > 1 {
                    holo_segmented_bar(ui, &tabs, &mut next_tool, FLEET_ACCENT);
                }
            },
            |ui| {
                let filtered: Vec<&AgentSession> = ai
                    .sessions
                    .iter()
                    .filter(|s| cur_tool == "all" || s.tool.eq_ignore_ascii_case(&cur_tool))
                    .collect();
                if filtered.is_empty() {
                    empty_holo_box(
                        ui,
                        "No active AI sessions found. Point `sessions_file` in ⚙ SETTINGS to a JSON feed (or hide Deck 03 for hardware-only mode).",
                    );
                    return;
                }
                for s in filtered {
                    let (tag_tone, stripe) = match s.tool.as_str() {
                        "claude" => (PillTone::RemoteViolet, REMOTE_VIOLET),
                        "codex" => (PillTone::Ok, NEON_GREEN),
                        _ => (PillTone::LocalCyan, LOCAL_ACCENT),
                    };
                    let is_live = s.status == "WORKING" || s.status == "RUNNING";
                    holo_row(ui, Some(stripe), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            draw_hud_chip(ui, &s.tag, tag_tone, is_live);
                            ui.label(RichText::new(&s.title).strong().color(TEXT));
                            if let Some(pr_num) = s.pr {
                                if !s.pr_url.is_empty() {
                                    if ui
                                        .link(
                                            RichText::new(format!("#{pr_num}"))
                                                .monospace()
                                                .strong()
                                                .color(LOCAL_ACCENT),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        open_external(&s.pr_url);
                                    }
                                } else {
                                    draw_hud_chip(
                                        ui,
                                        &format!("#{pr_num}"),
                                        PillTone::LocalCyan,
                                        false,
                                    );
                                }
                            }
                            draw_hud_chip(ui, &s.status, tone_for_status(&s.status), is_live);
                            ui.label(
                                RichText::new(&s.age)
                                    .monospace()
                                    .size(11.0)
                                    .color(TEXT_DIM),
                            )
                            .on_hover_text(&s.updated_ts);
                        });
                        if !s.note.is_empty() {
                            ui.label(RichText::new(&s.note).size(11.4).color(TEXT_DIM));
                        }
                    });
                }
            },
        );
        self.ai_tool = next_tool;
    }

    fn render_activity_card(&self, ui: &mut Ui, ai: &AiFleetSnapshot) {
        holo_card_frame(ui, "ACTIVITY LOG", "", FLEET_ACCENT, |_| {}, |ui| {
            for h in ai.activity.iter().take(6) {
                let low = h.tool.to_ascii_lowercase();
                let (tone, stripe) = if low.contains("claude") {
                    (PillTone::RemoteViolet, REMOTE_VIOLET)
                } else if low.contains("codex") {
                    (PillTone::Ok, NEON_GREEN)
                } else {
                    (PillTone::LocalCyan, LOCAL_ACCENT)
                };
                holo_row(ui, Some(stripe), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        draw_hud_chip(
                            ui,
                            if h.tool.is_empty() { "LOG" } else { &h.tool },
                            tone,
                            false,
                        );
                        ui.label(
                            RichText::new(&h.ts)
                                .monospace()
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                    });
                    if !h.repo.is_empty() {
                        ui.label(
                            RichText::new(&h.repo)
                                .monospace()
                                .size(11.0)
                                .color(LOCAL_ACCENT_TEXT),
                        );
                    }
                    ui.label(RichText::new(&h.summary).size(11.4).color(TEXT_DIM));
                });
            }
        });
    }

    // ========================================================================
    // FLIGHT-RECORDER REMOTE LOG STREAM DRAWER
    // ========================================================================
    fn render_drawer(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let (loading, st, content, error) = if let Ok(d) = self.drawer_data.lock() {
            (
                d.loading,
                d.state.clone(),
                d.content.clone(),
                d.error.clone(),
            )
        } else {
            (false, String::new(), String::new(), String::new())
        };

        ui.horizontal_wrapped(|ui| {
            draw_hud_chip(ui, "REMOTE LOG STREAM", PillTone::RemoteViolet, true);
            ui.label(
                RichText::new(&self.drawer_name)
                    .monospace()
                    .strong()
                    .size(13.5)
                    .color(TEXT),
            );
            if !st.is_empty() {
                draw_hud_chip(
                    ui,
                    &st,
                    if st.starts_with("RUN") {
                        PillTone::Ok
                    } else if st == "ERROR" {
                        PillTone::Crit
                    } else {
                        PillTone::RemoteViolet
                    },
                    st.starts_with("RUN"),
                );
            }
            if loading {
                ui.label(
                    RichText::new("SYNCING...")
                        .monospace()
                        .size(10.8)
                        .color(REMOTE_VIOLET),
                );
            }
            ui.checkbox(&mut self.drawer_auto, "Auto 3s")
                .on_hover_cursor(CursorIcon::PointingHand);
            if holo_mini_button(ui, "⟳ REFRESH", REMOTE_VIOLET).clicked() {
                self.request_log_fetch(ctx);
            }
            if holo_mini_button(ui, "COPY", REMOTE_VIOLET).clicked() {
                ctx.copy_text(content.clone());
                self.show_toast("Copied log output");
            }
            if holo_mini_button(ui, "✕ CLOSE", PLASMA_RED).clicked() {
                self.drawer_open = false;
            }
        });

        ui.label(
            RichText::new(format!(
                "{} // {} · {}",
                self.drawer_node_label, self.drawer_ssh_host, self.drawer_logs_dir
            ))
            .monospace()
            .size(10.8)
            .color(TEXT_DIM),
        );
        ui.add_space(3.0);
        let r = ui.available_rect_before_wrap();
        paint_dual_horizon_line(
            ui.painter(),
            Pos2::new(r.left(), r.top()),
            Pos2::new(r.right(), r.top()),
            REMOTE_VIOLET,
            BORDER_SUBTLE,
        );
        ui.add_space(5.0);

        let outer_w = ui.available_width();
        Frame::none()
            .fill(Color32::from_rgb(3, 6, 12))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(5.0))
            .inner_margin(Margin::same(10.0))
            .show(ui, |ui| {
                let iw = (outer_w - 20.0).max(40.0);
                ui.set_min_width(iw);
                ui.set_max_width(iw);
                ScrollArea::vertical()
                    .id_salt("drawer_log_scroll")
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !error.is_empty() {
                            ui.label(
                                RichText::new(&error)
                                    .monospace()
                                    .size(11.5)
                                    .color(PLASMA_RED_TEXT),
                            );
                        } else if content.is_empty() {
                            ui.label(
                                RichText::new("Acquiring telemetry stream...")
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_DIM),
                            );
                        } else {
                            for (idx, line) in content.lines().enumerate() {
                                let up = line.to_ascii_uppercase();
                                let col = if up.contains("ERROR")
                                    || up.contains("FAIL")
                                    || up.contains("EXCEPTION")
                                {
                                    PLASMA_RED_TEXT
                                } else if up.contains("WARN") {
                                    SOLAR_AMBER_TEXT
                                } else if up.contains("PASS") || up.contains("SUCCESS") {
                                    NEON_GREEN_TEXT
                                } else {
                                    TEXT
                                };
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.label(
                                        RichText::new(format!("{:>3}", idx + 1))
                                            .monospace()
                                            .size(10.5)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(RichText::new(line).monospace().size(11.4).color(col));
                                });
                            }
                        }
                    });
            });
    }
}

fn render_gpu_grid(
    ui: &mut Ui,
    gpus: &[GpuCard],
    gpu_hists: &[RingSeries],
    accent: Color32,
    inner_w: f32,
) {
    if gpus.is_empty() {
        return;
    }
    ui.add_space(4.0);
    let cols_per_row = if inner_w >= 960.0 && gpus.len() >= 3 {
        3
    } else if inner_w >= 540.0 && gpus.len() >= 2 {
        2
    } else {
        1
    };

    if cols_per_row >= 2 {
        for (row_i, chunk) in gpus.chunks(cols_per_row).enumerate() {
            if row_i > 0 {
                ui.add_space(4.0);
            }
            if chunk.len() > 1 {
                ui.columns(chunk.len(), |cols| {
                    for (ci, g) in chunk.iter().enumerate() {
                        let h = gpu_hists.get(g.index).map(RingSeries::as_vec).unwrap_or_default();
                        holo_gpu_module(&mut cols[ci], g, gpus.len() > 1, accent, &h);
                    }
                });
            } else {
                let g = &chunk[0];
                let h = gpu_hists.get(g.index).map(RingSeries::as_vec).unwrap_or_default();
                holo_gpu_module(ui, g, gpus.len() > 1, accent, &h);
            }
        }
    } else {
        for (idx, g) in gpus.iter().enumerate() {
            if idx > 0 {
                ui.add_space(4.0);
            }
            let h = gpu_hists.get(g.index).map(RingSeries::as_vec).unwrap_or_default();
            holo_gpu_module(ui, g, gpus.len() > 1, accent, &h);
        }
    }
}

fn setting_row(ui: &mut Ui, label: &str, val: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(205.0, 20.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(RichText::new(label).size(11.5).color(TEXT_DIM));
            },
        );
        ui.add(
            egui::TextEdit::singleline(val)
                .hint_text(hint)
                .desired_width(ui.available_width().max(160.0)),
        );
    });
}

fn setting_multiline(ui: &mut Ui, label: &str, val: &mut String, rows: usize) {
    ui.label(RichText::new(label).size(11.2).color(TEXT_DIM));
    ui.add(
        egui::TextEdit::multiline(val)
            .desired_rows(rows)
            .desired_width(ui.available_width().max(240.0))
            .font(TextStyle::Monospace),
    );
}

// ============================================================================
// 2046 GPU VECTOR & ATOMIC TELEMETRY ENGINE
// ============================================================================

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn paint_space_grid(painter: &egui::Painter, rect: Rect) {
    let step = 34.0_f32;
    let dot_col = Color32::from_rgba_unmultiplied(56, 189, 248, 12);
    let cross_col = Color32::from_rgba_unmultiplied(56, 189, 248, 22);
    let start_x = (rect.left() / step).ceil() * step;
    let start_y = (rect.top() / step).ceil() * step;

    let mut iy = 0usize;
    let mut y = start_y;
    while y < rect.bottom() {
        let mut ix = 0usize;
        let mut x = start_x;
        while x < rect.right() {
            let p = Pos2::new(x, y);
            if ix.is_multiple_of(4) && iy.is_multiple_of(4) {
                painter.line_segment(
                    [Pos2::new(x - 2.5, y), Pos2::new(x + 2.5, y)],
                    Stroke::new(0.8_f32, cross_col),
                );
                painter.line_segment(
                    [Pos2::new(x, y - 2.5), Pos2::new(x, y + 2.5)],
                    Stroke::new(0.8_f32, cross_col),
                );
            } else {
                painter.circle_filled(p, 0.85, dot_col);
            }
            x += step;
            ix += 1;
        }
        y += step;
        iy += 1;
    }
}

fn paint_rect_vgradient(painter: &egui::Painter, rect: Rect, top: Color32, bot: Color32) {
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: rect.left_top(),
        uv: WHITE_UV,
        color: top,
    });
    mesh.vertices.push(Vertex {
        pos: rect.right_top(),
        uv: WHITE_UV,
        color: top,
    });
    mesh.vertices.push(Vertex {
        pos: rect.right_bottom(),
        uv: WHITE_UV,
        color: bot,
    });
    mesh.vertices.push(Vertex {
        pos: rect.left_bottom(),
        uv: WHITE_UV,
        color: bot,
    });
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

fn paint_dual_horizon_line(
    painter: &egui::Painter,
    left: Pos2,
    right: Pos2,
    c_left: Color32,
    c_right: Color32,
) {
    if right.x <= left.x + 1.0 {
        return;
    }
    let h = 1.6_f32;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: Pos2::new(left.x, left.y),
        uv: WHITE_UV,
        color: c_left,
    });
    mesh.vertices.push(Vertex {
        pos: Pos2::new(right.x, right.y),
        uv: WHITE_UV,
        color: c_right,
    });
    mesh.vertices.push(Vertex {
        pos: Pos2::new(right.x, right.y + h),
        uv: WHITE_UV,
        color: c_right,
    });
    mesh.vertices.push(Vertex {
        pos: Pos2::new(left.x, left.y + h),
        uv: WHITE_UV,
        color: c_left,
    });
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

fn chamfer_points(rect: Rect, cut: f32) -> Vec<Pos2> {
    let c = cut
        .min(rect.width() * 0.25)
        .min(rect.height() * 0.25)
        .max(1.0);
    let c_sm = (c * 0.45).max(1.2);
    vec![
        Pos2::new(rect.left() + c_sm, rect.top()),
        Pos2::new(rect.right() - c, rect.top()),
        Pos2::new(rect.right(), rect.top() + c),
        Pos2::new(rect.right(), rect.bottom() - c_sm),
        Pos2::new(rect.right() - c_sm, rect.bottom()),
        Pos2::new(rect.left() + c, rect.bottom()),
        Pos2::new(rect.left(), rect.bottom() - c),
        Pos2::new(rect.left(), rect.top() + c_sm),
    ]
}

fn build_chamfered_panel_shape(
    rect: Rect,
    cut: f32,
    top_col: Color32,
    bot_col: Color32,
    border_col: Color32,
    accent: Color32,
    left_rail: bool,
) -> Shape {
    if rect.width() < 4.0 || rect.height() < 4.0 {
        return Shape::Noop;
    }
    let pts = chamfer_points(rect, cut);
    let h = rect.height().max(1.0);
    let center = rect.center();
    let center_col = lerp_color(top_col, bot_col, 0.5);

    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: center_col,
    });
    for &p in &pts {
        let t = ((p.y - rect.top()) / h).clamp(0.0, 1.0);
        mesh.vertices.push(Vertex {
            pos: p,
            uv: WHITE_UV,
            color: lerp_color(top_col, bot_col, t),
        });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        let v1 = 1 + i;
        let v2 = 1 + ((i + 1) % n);
        mesh.indices.extend_from_slice(&[0, v1, v2]);
    }

    let mut shapes = Vec::with_capacity(12);
    shapes.push(Shape::Path(PathShape::closed_line(
        pts.clone(),
        Stroke::new(2.8_f32, with_alpha(accent, 18)),
    )));
    shapes.push(Shape::mesh(mesh));
    shapes.push(Shape::Path(PathShape::closed_line(
        pts,
        Stroke::new(1.05_f32, border_col),
    )));

    if left_rail && rect.height() > cut * 2.4 {
        let y0 = rect.top() + cut * 0.55;
        let y1 = rect.bottom() - cut * 1.05;
        let x = rect.left() + 1.4;
        shapes.push(Shape::line_segment(
            [Pos2::new(x, y0), Pos2::new(x, y1)],
            Stroke::new(6.0_f32, with_alpha(accent, 34)),
        ));
        shapes.push(Shape::line_segment(
            [Pos2::new(x, y0), Pos2::new(x, y1)],
            Stroke::new(2.8_f32, accent),
        ));
    }

    let tick = (cut * 1.35).clamp(6.0, 14.0);
    let ret_stroke = Stroke::new(1.5_f32, with_alpha(accent, 195));
    shapes.push(Shape::line(
        vec![
            Pos2::new(rect.left(), rect.top() + tick),
            Pos2::new(rect.left(), rect.top() + 2.0),
            Pos2::new(rect.left() + tick, rect.top()),
        ],
        ret_stroke,
    ));
    shapes.push(Shape::line(
        vec![
            Pos2::new(rect.right() - tick, rect.bottom()),
            Pos2::new(rect.right(), rect.bottom() - 2.0),
            Pos2::new(rect.right(), rect.bottom() - tick),
        ],
        ret_stroke,
    ));

    Shape::Vec(shapes)
}

fn paint_diamond(painter: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    let pts = vec![
        Pos2::new(c.x, c.y - r),
        Pos2::new(c.x + r, c.y),
        Pos2::new(c.x, c.y + r),
        Pos2::new(c.x - r, c.y),
    ];
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn paint_brand_title_block(ui: &mut Ui, ts_str: &str) {
    let f_title = FontId::new(15.4, FontFamily::Proportional);
    let f_tag = FontId::new(10.2, FontFamily::Monospace);
    let f_clock = FontId::new(11.3, FontFamily::Monospace);

    let (g_title, g_tag, g_clock) = ui.fonts(|f| {
        (
            f.layout_no_wrap("COREDECK".into(), f_title, TEXT),
            f.layout_no_wrap("// TELEMETRY HUD".into(), f_tag, LOCAL_ACCENT),
            f.layout_no_wrap(ts_str.to_string(), f_clock, TEXT_DIM),
        )
    });

    let top_w = g_title.size().x + 6.0 + g_tag.size().x;
    let w = top_w.max(g_clock.size().x) + 4.0;
    let h = g_title.size().y + 2.0 + g_clock.size().y;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h.max(34.0)), Sense::hover());
    let p = ui.painter();

    let y0 = rect.top() + 1.0;
    p.galley(Pos2::new(rect.left(), y0), g_title.clone(), TEXT);
    p.galley(
        Pos2::new(
            rect.left() + g_title.size().x + 6.0,
            y0 + (g_title.size().y - g_tag.size().y) * 0.6,
        ),
        g_tag,
        LOCAL_ACCENT,
    );
    p.galley(
        Pos2::new(rect.left(), y0 + g_title.size().y + 1.5),
        g_clock,
        TEXT_DIM,
    );
}

/// CoreDeck Glowing Hexagonal Compute-Core Emblem
fn paint_futuristic_emblem(ui: &mut Ui, pulse_on: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(35.0, 35.0), Sense::hover());
    ui.painter().add(build_chamfered_panel_shape(
        rect,
        7.0,
        Color32::from_rgb(12, 24, 42),
        Color32::from_rgb(6, 11, 20),
        with_alpha(LOCAL_ACCENT, 165),
        LOCAL_ACCENT,
        false,
    ));
    let p = ui.painter();
    let c = rect.center();
    let r = 9.2_f32;
    let hex_pts: Vec<Pos2> = (0..6)
        .map(|i| {
            let a = (i as f32 * 60.0 - 30.0).to_radians();
            Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();

    // Radial bus pins
    for pt in &hex_pts {
        let dir = (*pt - c).normalized();
        p.line_segment(
            [*pt, *pt + dir * 3.8],
            Stroke::new(1.1_f32, with_alpha(CODE_ACCENT, 140)),
        );
    }
    p.add(Shape::Path(PathShape::closed_line(
        hex_pts.clone(),
        Stroke::new(3.2_f32, with_alpha(LOCAL_ACCENT, 45)),
    )));
    p.add(Shape::Path(PathShape::closed_line(
        hex_pts,
        Stroke::new(1.5_f32, LOCAL_ACCENT),
    )));

    let halo = if pulse_on { 6.2 } else { 4.4 };
    p.circle_filled(
        c,
        halo,
        with_alpha(NEON_GREEN, if pulse_on { 65 } else { 32 }),
    );
    paint_diamond(p, c, 3.3, NEON_GREEN);
}

fn paint_desktop_rig_icon(ui: &mut Ui, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(40.0, 40.0), Sense::hover());
    let p = ui.painter();
    p.add(build_chamfered_panel_shape(
        rect,
        7.0,
        Color32::from_rgb(8, 28, 46),
        Color32::from_rgb(5, 14, 25),
        with_alpha(accent, 175),
        accent,
        false,
    ));
    let tower = Rect::from_center_size(rect.center(), Vec2::new(20.0, 26.0));
    p.rect(
        tower,
        Rounding::same(2.0),
        Color32::from_rgb(5, 12, 22),
        Stroke::new(1.5_f32, accent),
    );
    p.line_segment(
        [
            Pos2::new(tower.right() - 4.0, tower.top() + 3.0),
            Pos2::new(tower.right() - 4.0, tower.bottom() - 3.0),
        ],
        Stroke::new(1.2_f32, with_alpha(accent, 130)),
    );
    let cpu_c = Pos2::new(tower.left() + 7.5, tower.top() + 7.2);
    p.circle_stroke(cpu_c, 3.3, Stroke::new(1.3_f32, accent));
    p.circle_filled(cpu_c, 1.3, NEON_GREEN);
    for y_off in [15.5_f32, 20.5_f32] {
        let y = tower.top() + y_off;
        p.line_segment(
            [
                Pos2::new(tower.left() + 2.8, y),
                Pos2::new(tower.right() - 6.0, y),
            ],
            Stroke::new(2.4_f32, accent),
        );
    }
}

fn paint_remote_rig_icon(ui: &mut Ui, accent: Color32, deep: Color32, online: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(40.0, 40.0), Sense::hover());
    let p = ui.painter();
    p.add(build_chamfered_panel_shape(
        rect,
        7.0,
        deep,
        lerp_color(deep, VOID_BG, 0.55),
        with_alpha(accent, 175),
        accent,
        false,
    ));
    let c = rect.center();
    let screen = Rect::from_min_max(
        Pos2::new(c.x - 10.5, c.y - 9.5),
        Pos2::new(c.x + 8.5, c.y + 3.5),
    );
    p.rect(
        screen,
        Rounding::same(1.8),
        Color32::from_rgb(10, 12, 22),
        Stroke::new(1.5_f32, accent),
    );
    paint_diamond(
        p,
        screen.center(),
        3.3,
        if online { accent } else { SOLAR_AMBER },
    );
    let deck_pts = vec![
        Pos2::new(screen.left() - 2.0, screen.bottom() + 1.5),
        Pos2::new(screen.right() + 2.0, screen.bottom() + 1.5),
        Pos2::new(screen.right() + 4.5, screen.bottom() + 5.2),
        Pos2::new(screen.left() - 4.5, screen.bottom() + 5.2),
    ];
    p.add(Shape::convex_polygon(
        deck_pts,
        with_alpha(accent, 65),
        Stroke::new(1.3_f32, accent),
    ));
    let sig_col = if online { NEON_GREEN } else { SOLAR_AMBER };
    let origin = Pos2::new(rect.right() - 7.5, rect.top() + 8.5);
    p.circle_filled(origin, 1.5, sig_col);
    p.line_segment(
        [
            Pos2::new(origin.x - 3.5, origin.y - 3.2),
            Pos2::new(origin.x + 2.2, origin.y - 3.2),
        ],
        Stroke::new(1.2_f32, with_alpha(sig_col, 190)),
    );
    p.line_segment(
        [
            Pos2::new(origin.x + 2.2, origin.y - 3.2),
            Pos2::new(origin.x + 2.2, origin.y + 2.5),
        ],
        Stroke::new(1.2_f32, with_alpha(sig_col, 190)),
    );
}

fn paint_cluster_topology_strip(
    ui: &mut Ui,
    snap: &TowerState,
    remotes: &[&RemoteNodeSnapshot],
) {
    let outer_w = ui.available_width();
    let bg_idx = ui.painter().add(Shape::Noop);
    let loc_nm = if snap.local.name.is_empty() {
        "LOCAL"
    } else {
        &snap.local.name
    };
    let resp = Frame::none()
        .inner_margin(Margin::symmetric(13.0, 7.5))
        .show(ui, |ui| {
            let inner_w = (outer_w - 26.0).max(40.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                draw_hud_chip(
                    ui,
                    &format!("NODE 01 · {loc_nm} [LOCAL]"),
                    PillTone::LocalCyan,
                    true,
                );

                for (idx, rem) in remotes.iter().enumerate() {
                    let pal = remote_node_palette(&rem.accent, idx);
                    ui.label(
                        RichText::new("══⟨")
                            .monospace()
                            .strong()
                            .color(with_alpha(pal.accent, 180)),
                    );
                    let status_txt = if rem.online {
                        format!("NODE {:02} · {} [SSH]", idx + 2, rem.name)
                    } else if rem.loaded {
                        format!("NODE {:02} · {} [OFFLINE]", idx + 2, rem.name)
                    } else {
                        format!("NODE {:02} · {} [PROBING]", idx + 2, rem.name)
                    };
                    draw_hud_chip(
                        ui,
                        &status_txt,
                        if rem.online { pal.tone } else { PillTone::Warn },
                        rem.online,
                    );
                }

                let total_gpus = snap.local.gpus.len()
                    + remotes
                        .iter()
                        .filter(|r| r.online)
                        .map(|r| r.gpus.len())
                        .sum::<usize>();
                let free_gpus = snap.local.gpus.iter().filter(|g| g.state == "FREE").count()
                    + remotes
                        .iter()
                        .filter(|r| r.online)
                        .flat_map(|r| r.gpus.iter())
                        .filter(|g| g.state == "FREE")
                        .count();
                if total_gpus > 0 {
                    draw_hud_chip(
                        ui,
                        &format!("CLUSTER GPUs: {free_gpus}/{total_gpus} FREE"),
                        if free_gpus > 0 {
                            PillTone::Ok
                        } else {
                            PillTone::Warn
                        },
                        false,
                    );
                }
            });
        })
        .response;

    ui.painter().set(
        bg_idx,
        build_chamfered_panel_shape(
            resp.rect,
            7.0,
            Color32::from_rgb(9, 17, 30),
            Color32::from_rgb(6, 11, 21),
            BORDER_BRIGHT,
            LOCAL_ACCENT,
            false,
        ),
    );
}

fn paint_portrait_node_separator(
    ui: &mut Ui,
    rem: &RemoteNodeSnapshot,
    ridx: usize,
    pal: NodePalette,
) {
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::hover());
    let p = ui.painter();
    let cy = rect.center().y;
    let cx = rect.center().x;

    let half_badge = (132.0_f32).min(w * 0.44);
    paint_dual_horizon_line(
        p,
        Pos2::new(rect.left() + 8.0, cy - 0.8),
        Pos2::new(cx - half_badge - 4.0, cy - 0.8),
        LOCAL_ACCENT,
        with_alpha(LOCAL_ACCENT, 40),
    );
    paint_dual_horizon_line(
        p,
        Pos2::new(cx + half_badge + 4.0, cy - 0.8),
        Pos2::new(rect.right() - 8.0, cy - 0.8),
        with_alpha(pal.accent, 40),
        pal.accent,
    );

    let badge_rect = Rect::from_center_size(rect.center(), Vec2::new(half_badge * 2.0, 22.0));
    p.add(build_chamfered_panel_shape(
        badge_rect,
        5.0,
        pal.deep,
        Color32::from_rgb(10, 12, 24),
        with_alpha(pal.accent, 165),
        pal.accent,
        false,
    ));
    let link_txt = if rem.online {
        format!("SSH BRIDGE  ⇄  NODE {:02} · {}", ridx + 2, rem.name)
    } else {
        format!("SSH BRIDGE  ✕  NODE {:02} OFFLINE", ridx + 2)
    };
    p.text(
        badge_rect.center(),
        egui::Align2::CENTER_CENTER,
        link_txt,
        FontId::new(10.0, FontFamily::Monospace),
        pal.text,
    );
}

fn deck_banner(ui: &mut Ui, num: &str, title: &str, right_meta: &str, accent: Color32) {
    ui.horizontal_wrapped(|ui| {
        draw_hud_chip(
            ui,
            &format!("DECK {num}"),
            if accent == REMOTE_VIOLET {
                PillTone::RemoteViolet
            } else if accent == FLEET_ACCENT {
                PillTone::Ok
            } else {
                PillTone::LocalCyan
            },
            false,
        );
        ui.label(
            RichText::new(title)
                .font(FontId::new(11.3, FontFamily::Monospace))
                .strong()
                .color(TEXT_DIM),
        );
        if !right_meta.is_empty() && ui.available_width() > 240.0 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(right_meta)
                        .font(FontId::new(10.3, FontFamily::Monospace))
                        .color(with_alpha(accent, 210)),
                );
            });
        }
    });
}

struct NodeVisualSpec<'a> {
    node_code: &'a str,
    callsign: &'a str,
    form_badge: &'a str,
    hw_summary: &'a str,
    status_sub: &'a str,
    accent: Color32,
    deep_tint: Color32,
    badge_tone: PillTone,
    is_remote: bool,
    online: bool,
    kpis: &'a [(&'a str, String, Color32)],
}

fn node_holo_bay(
    ui: &mut Ui,
    spec: NodeVisualSpec<'_>,
    head_right: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) {
    let bay_outer_w = ui.available_width();
    let bg_idx = ui.painter().add(Shape::Noop);
    let resp = Frame::none()
        .inner_margin(Margin {
            left: 15.0,
            right: 13.0,
            top: 11.0,
            bottom: 12.0,
        })
        .show(ui, |ui| {
            let bay_inner_w = (bay_outer_w - 28.0).max(60.0);
            ui.set_min_width(bay_inner_w);
            ui.set_max_width(bay_inner_w);

            let hdr_idx = ui.painter().add(Shape::Noop);
            let hdr_resp = Frame::none()
                .inner_margin(Margin::symmetric(11.0, 9.0))
                .show(ui, |ui| {
                    let hdr_w = (bay_inner_w - 22.0).max(40.0);
                    ui.set_min_width(hdr_w);
                    ui.set_max_width(hdr_w);

                    if hdr_w >= 660.0 {
                        let gap = 12.0;
                        let left_w = (hdr_w * 0.54).floor();
                        let right_w = (hdr_w - gap - left_w).max(200.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            ui.allocate_ui_with_layout(
                                Vec2::new(left_w, 10.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(left_w);
                                    render_node_identity_left(ui, &spec, head_right);
                                },
                            );
                            ui.allocate_ui_with_layout(
                                Vec2::new(right_w, 10.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(right_w);
                                    render_node_kpi_grid(ui, spec.kpis, spec.accent, false);
                                },
                            );
                        });
                    } else {
                        render_node_identity_left(ui, &spec, head_right);
                        if spec.kpis.len() >= 4 {
                            ui.add_space(6.0);
                            render_node_kpi_grid(ui, spec.kpis, spec.accent, hdr_w >= 470.0);
                        }
                    }
                })
                .response;

            ui.painter().set(
                hdr_idx,
                build_chamfered_panel_shape(
                    hdr_resp.rect,
                    7.0,
                    lerp_color(spec.deep_tint, GLASS_TOP, 0.25),
                    lerp_color(spec.deep_tint, GLASS_BOT, 0.65),
                    with_alpha(spec.accent, 125),
                    spec.accent,
                    false,
                ),
            );

            ui.add_space(8.0);
            body(ui);
        })
        .response;

    ui.painter().set(
        bg_idx,
        build_chamfered_panel_shape(
            resp.rect,
            11.0,
            lerp_color(GLASS_TOP, spec.deep_tint, 0.22),
            GLASS_BOT,
            with_alpha(spec.accent, 115),
            spec.accent,
            true,
        ),
    );
}

fn render_node_identity_left(
    ui: &mut Ui,
    spec: &NodeVisualSpec<'_>,
    head_right: impl FnOnce(&mut Ui),
) {
    let avail = ui.available_width();
    ui.horizontal(|ui| {
        if spec.is_remote {
            paint_remote_rig_icon(ui, spec.accent, spec.deep_tint, spec.online);
        } else {
            paint_desktop_rig_icon(ui, spec.accent);
        }
        let text_w = (avail - 48.0).max(60.0);
        ui.allocate_ui_with_layout(
            Vec2::new(text_w, 36.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_max_width(text_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(spec.node_code)
                            .font(FontId::new(10.2, FontFamily::Monospace))
                            .strong()
                            .color(spec.accent),
                    );
                    draw_hud_chip(ui, spec.form_badge, spec.badge_tone, spec.online);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(spec.callsign).size(17.0).strong().color(TEXT));
                    draw_hud_chip(ui, spec.status_sub, PillTone::Muted, false);
                });
                ui.label(
                    RichText::new(spec.hw_summary)
                        .font(FontId::new(10.1, FontFamily::Monospace))
                        .color(TEXT_DIM),
                );
            },
        );
    });
    ui.add_space(5.0);
    ui.horizontal_wrapped(head_right);
}

fn render_node_kpi_grid(
    ui: &mut Ui,
    kpis: &[(&str, String, Color32)],
    accent: Color32,
    four_across: bool,
) {
    if kpis.len() < 4 {
        return;
    }
    if four_across {
        ui.columns(4, |cols| {
            for i in 0..4 {
                header_mini_kpi(&mut cols[i], kpis[i].0, &kpis[i].1, kpis[i].2, accent);
            }
        });
    } else {
        ui.columns(2, |cols| {
            header_mini_kpi(&mut cols[0], kpis[0].0, &kpis[0].1, kpis[0].2, accent);
            header_mini_kpi(&mut cols[1], kpis[1].0, &kpis[1].1, kpis[1].2, accent);
        });
        ui.add_space(3.0);
        ui.columns(2, |cols| {
            header_mini_kpi(&mut cols[0], kpis[2].0, &kpis[2].1, kpis[2].2, accent);
            header_mini_kpi(&mut cols[1], kpis[3].0, &kpis[3].1, kpis[3].2, accent);
        });
    }
}

fn header_mini_kpi(
    ui: &mut Ui,
    label: &str,
    value: &str,
    val_col: Color32,
    node_accent: Color32,
) {
    let outer_w = ui.available_width();
    let bg_idx = ui.painter().add(Shape::Noop);
    let resp = Frame::none()
        .inner_margin(Margin::symmetric(8.5, 4.8))
        .show(ui, |ui| {
            let iw = (outer_w - 17.0).max(16.0);
            ui.set_min_width(iw);
            ui.set_max_width(iw);
            ui.label(
                RichText::new(label)
                    .font(FontId::new(9.2, FontFamily::Monospace))
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.label(
                RichText::new(value)
                    .font(FontId::new(12.2, FontFamily::Monospace))
                    .strong()
                    .color(val_col),
            );
        })
        .response;
    ui.painter().set(
        bg_idx,
        build_chamfered_panel_shape(
            resp.rect,
            4.5,
            Color32::from_rgba_unmultiplied(6, 11, 20, 210),
            Color32::from_rgba_unmultiplied(4, 8, 15, 225),
            with_alpha(node_accent, 70),
            node_accent,
            false,
        ),
    );
}

fn holo_card_frame(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    accent: Color32,
    head_right: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) {
    let outer_w = ui.available_width();
    let bg_idx = ui.painter().add(Shape::Noop);
    let resp = Frame::none()
        .inner_margin(Margin {
            left: 15.0,
            right: 13.0,
            top: 10.0,
            bottom: 11.0,
        })
        .show(ui, |ui| {
            let iw = (outer_w - 28.0).max(40.0);
            ui.set_min_width(iw);
            ui.set_max_width(iw);

            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 14.0), Sense::hover());
                paint_diamond(ui.painter(), r.center(), 4.0, accent);
                ui.label(RichText::new(title).size(13.5).strong().color(TEXT));
                if !subtitle.is_empty() {
                    draw_hud_chip(ui, subtitle, PillTone::Muted, false);
                }
                head_right(ui);
            });

            ui.add_space(4.0);
            let line_r = ui.available_rect_before_wrap();
            paint_dual_horizon_line(
                ui.painter(),
                Pos2::new(line_r.left(), line_r.top()),
                Pos2::new(line_r.right(), line_r.top()),
                with_alpha(accent, 140),
                with_alpha(BORDER_SUBTLE, 70),
            );
            ui.add_space(7.0);

            body(ui);
        })
        .response;

    ui.painter().set(
        bg_idx,
        build_chamfered_panel_shape(
            resp.rect,
            10.0,
            GLASS_TOP,
            GLASS_BOT,
            with_alpha(accent, 90),
            accent,
            true,
        ),
    );
}

// ============================================================================
// ATOMIC SINGLE-ALLOCATION CHIPS, TABS & BUTTONS
// ============================================================================

fn draw_hud_chip(ui: &mut Ui, text: &str, tone: PillTone, with_pip: bool) {
    let _ = draw_hud_chip_inner(ui, text, tone, with_pip, false);
}

fn draw_clickable_hud_chip(
    ui: &mut Ui,
    text: &str,
    tone: PillTone,
    with_pip: bool,
) -> egui::Response {
    draw_hud_chip_inner(ui, text, tone, with_pip, true)
}

fn draw_hud_chip_inner(
    ui: &mut Ui,
    text: &str,
    tone: PillTone,
    with_pip: bool,
    clickable: bool,
) -> egui::Response {
    let (fg, bg, border) = tone.colors();
    let font_id = FontId::new(10.5, FontFamily::Monospace);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font_id, fg));

    let pad_x = 7.5_f32;
    let pad_y = 3.2_f32;
    let pip_space = if with_pip { 11.5_f32 } else { 0.0 };
    let desired = Vec2::new(
        galley.size().x + pad_x * 2.0 + pip_space,
        (galley.size().y + pad_y * 2.0).max(19.0),
    );

    let sense = if clickable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(desired, sense);
    if clickable {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let fill = if clickable && resp.hovered() {
        with_alpha(fg, 44)
    } else {
        bg
    };
    let stroke_col = if clickable && resp.hovered() {
        fg
    } else {
        border
    };
    let p = ui.painter();
    let pts = chamfer_points(rect, 4.0);
    p.add(Shape::convex_polygon(pts.clone(), fill, Stroke::NONE));
    p.add(Shape::Path(PathShape::closed_line(
        pts,
        Stroke::new(1.0_f32, stroke_col),
    )));

    let mut text_x = rect.left() + pad_x;
    if with_pip {
        let pip_c = Pos2::new(text_x + 3.2, rect.center().y);
        p.circle_filled(pip_c, 4.0, with_alpha(fg, 52));
        paint_diamond(p, pip_c, 2.7, fg);
        text_x += pip_space;
    }
    let text_y = rect.center().y - galley.size().y * 0.5;
    p.galley(Pos2::new(text_x, text_y), galley, fg);
    resp
}

fn draw_thermal_chip(ui: &mut Ui, label: &str, temp_c: f32) {
    let tone = tone_for_temp(temp_c);
    let accent = temp_accent_color(temp_c);
    let (fg, bg, border) = tone.colors();
    let txt = format!("{label} {temp_c:.0}°C");
    let font_id = FontId::new(10.5, FontFamily::Monospace);
    let galley = ui.fonts(|f| f.layout_no_wrap(txt, font_id, fg));

    let pad_x = 7.5_f32;
    let pad_y = 3.2_f32;
    let therm_space = 8.5_f32;
    let desired = Vec2::new(
        galley.size().x + pad_x * 2.0 + therm_space,
        (galley.size().y + pad_y * 2.0).max(19.0),
    );

    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let p = ui.painter();
    let pts = chamfer_points(rect, 4.0);
    p.add(Shape::convex_polygon(pts.clone(), bg, Stroke::NONE));
    p.add(Shape::Path(PathShape::closed_line(
        pts,
        Stroke::new(1.0_f32, border),
    )));

    let bar_r = Rect::from_center_size(
        Pos2::new(rect.left() + pad_x + 2.0, rect.center().y),
        Vec2::new(3.8, 11.0),
    );
    p.rect_filled(bar_r, Rounding::same(1.5), Color32::from_rgb(8, 14, 24));
    let fill_t = ((temp_c - 25.0) / 70.0).clamp(0.18, 1.0);
    let fh = bar_r.height() * fill_t;
    let fr = Rect::from_min_max(Pos2::new(bar_r.left(), bar_r.bottom() - fh), bar_r.max);
    p.rect_filled(fr, Rounding::same(1.5), accent);

    let text_pos = Pos2::new(
        rect.left() + pad_x + therm_space,
        rect.center().y - galley.size().y * 0.5,
    );
    p.galley(text_pos, galley, fg);
}

fn holo_segmented_bar(
    ui: &mut Ui,
    items: &[(String, String)],
    current: &mut String,
    accent: Color32,
) {
    let font_id = FontId::new(11.0, FontFamily::Proportional);
    for (key, label) in items {
        let active = current.eq_ignore_ascii_case(key);
        let col = if active { TEXT } else { TEXT_DIM };
        let galley = ui.fonts(|f| f.layout_no_wrap(label.clone(), font_id.clone(), col));
        let desired = Vec2::new(galley.size().x + 16.0, (galley.size().y + 7.5).max(22.0));
        let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

        let p = ui.painter();
        let pts = chamfer_points(rect, 4.0);
        let (fill, stroke) = if active {
            (
                with_alpha(accent, 52),
                Stroke::new(1.25_f32, with_alpha(accent, 215)),
            )
        } else if resp.hovered() {
            (
                SURFACE_HOVER,
                Stroke::new(1.05_f32, with_alpha(accent, 130)),
            )
        } else {
            (
                Color32::from_rgb(9, 15, 27),
                Stroke::new(1.0_f32, BORDER_SUBTLE),
            )
        };
        p.add(Shape::convex_polygon(pts.clone(), fill, Stroke::NONE));
        p.add(Shape::Path(PathShape::closed_line(pts, stroke)));
        p.galley(rect.center() - galley.size() * 0.5, galley, col);

        if resp.clicked() {
            *current = key.clone();
        }
    }
}

fn holo_action_button(ui: &mut Ui, label: &str, accent: Color32) -> egui::Response {
    let font_id = FontId::new(11.0, FontFamily::Monospace);
    let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font_id, TEXT));
    let desired = Vec2::new(galley.size().x + 18.0, (galley.size().y + 8.0).max(22.0));
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let fill_a = if resp.hovered() { 76 } else { 38 };
    let border_a = if resp.hovered() { 240 } else { 165 };
    let pts = chamfer_points(rect, 4.5);
    let p = ui.painter();
    p.add(Shape::convex_polygon(
        pts.clone(),
        with_alpha(accent, fill_a),
        Stroke::NONE,
    ));
    p.add(Shape::Path(PathShape::closed_line(
        pts,
        Stroke::new(1.15_f32, with_alpha(accent, border_a)),
    )));
    p.galley(rect.center() - galley.size() * 0.5, galley, TEXT);
    resp
}

fn holo_mini_button(ui: &mut Ui, label: &str, accent: Color32) -> egui::Response {
    let fg = if accent == PLASMA_RED {
        PLASMA_RED_TEXT
    } else {
        TEXT
    };
    let font_id = FontId::new(10.2, FontFamily::Monospace);
    let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font_id, fg));
    let desired = Vec2::new(galley.size().x + 13.0, (galley.size().y + 5.5).max(19.5));
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let fill_a = if resp.hovered() { 72 } else { 26 };
    let border_a = if resp.hovered() { 225 } else { 125 };
    let pts = chamfer_points(rect, 3.5);
    let p = ui.painter();
    p.add(Shape::convex_polygon(
        pts.clone(),
        with_alpha(accent, fill_a),
        Stroke::NONE,
    ));
    p.add(Shape::Path(PathShape::closed_line(
        pts,
        Stroke::new(1.0_f32, with_alpha(accent, border_a)),
    )));
    p.galley(rect.center() - galley.size() * 0.5, galley, fg);
    resp
}

// ============================================================================
// RADIAL ARC GAUGES, PLASMA BARS, SPARKLINES & TELEMETRY MODULES
// ============================================================================

fn paint_arc_gauge(ui: &mut Ui, pct: f32, color: Color32, center_txt: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(size, size), Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let r = size * 0.41;

    let start_ang = 150.0_f32.to_radians();
    let sweep = 240.0_f32.to_radians();
    let steps = 28usize;

    let tick_r0 = r + 3.2;
    let tick_r1 = r + 5.0;
    for i in 0..=12 {
        let tf = i as f32 / 12.0;
        let ang = start_ang + sweep * tf;
        let dir = Vec2::new(ang.cos(), ang.sin());
        let lit = tf <= (pct.clamp(0.0, 100.0) / 100.0);
        p.line_segment(
            [c + dir * tick_r0, c + dir * tick_r1],
            Stroke::new(
                1.0_f32,
                if lit {
                    with_alpha(color, 170)
                } else {
                    Color32::from_rgb(28, 43, 66)
                },
            ),
        );
    }

    let track_pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let ang = start_ang + sweep * (i as f32 / steps as f32);
            c + Vec2::new(ang.cos(), ang.sin()) * r
        })
        .collect();
    p.add(Shape::line(
        track_pts,
        Stroke::new(3.2_f32, Color32::from_rgb(16, 26, 42)),
    ));

    let norm = (pct.clamp(0.0, 100.0) / 100.0).max(0.015);
    let active_steps = ((steps as f32 * norm).ceil() as usize).max(1);
    let active_pts: Vec<Pos2> = (0..=active_steps)
        .map(|i| {
            let tf = (i as f32 / active_steps as f32) * norm;
            let ang = start_ang + sweep * tf;
            c + Vec2::new(ang.cos(), ang.sin()) * r
        })
        .collect();
    p.add(Shape::line(
        active_pts.clone(),
        Stroke::new(6.0_f32, with_alpha(color, 42)),
    ));
    p.add(Shape::line(active_pts.clone(), Stroke::new(2.6_f32, color)));

    if let Some(&tip) = active_pts.last() {
        p.circle_filled(tip, 3.5, with_alpha(color, 90));
        p.circle_filled(tip, 1.8, TEXT);
    }

    p.circle_filled(c, r - 4.5, Color32::from_rgb(6, 10, 18));
    p.text(
        Pos2::new(c.x, c.y - 0.5),
        egui::Align2::CENTER_CENTER,
        center_txt,
        FontId::new(11.0, FontFamily::Monospace),
        TEXT,
    );
}

fn paint_plasma_cells(ui: &mut Ui, pct: f32, color: Color32, cells: usize) {
    let w = ui.available_width().max(24.0);
    let h = 7.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let p = ui.painter();

    let n = cells.max(6);
    let gap = 2.0_f32;
    let cell_w = ((rect.width() - gap * (n - 1) as f32) / n as f32).max(1.2);
    let lit_exact = (pct.clamp(0.0, 100.0) / 100.0) * n as f32;

    for i in 0..n {
        let x0 = rect.left() + i as f32 * (cell_w + gap);
        if x0 >= rect.right() {
            break;
        }
        let cw = cell_w.min(rect.right() - x0);
        let cell_r = Rect::from_min_size(Pos2::new(x0, rect.top()), Vec2::new(cw, h));
        let idx_f = i as f32;
        if idx_f + 1.0 <= lit_exact {
            p.rect_filled(
                cell_r.expand(0.7),
                Rounding::same(1.2),
                with_alpha(color, 26),
            );
            p.rect_filled(cell_r, Rounding::same(1.2), color);
        } else if idx_f < lit_exact {
            let frac = (lit_exact - idx_f).clamp(0.2, 1.0);
            p.rect_filled(
                cell_r,
                Rounding::same(1.2),
                with_alpha(color, (220.0 * frac) as u8),
            );
        } else {
            p.rect_filled(cell_r, Rounding::same(1.2), Color32::from_rgb(13, 21, 35));
        }
    }
}

fn paint_holo_sparkline(ui: &mut Ui, values: &[f32], color: Color32, height: f32) {
    let w = ui.available_width().max(32.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    let p = ui.painter();

    p.rect(
        rect,
        Rounding::same(3.0),
        Color32::from_rgb(5, 9, 16),
        Stroke::new(0.9_f32, Color32::from_rgb(19, 31, 50)),
    );

    for frac in [0.25_f32, 0.50, 0.75] {
        let y = rect.top() + rect.height() * frac;
        p.line_segment(
            [
                Pos2::new(rect.left() + 2.0, y),
                Pos2::new(rect.right() - 2.0, y),
            ],
            Stroke::new(0.7_f32, Color32::from_rgba_unmultiplied(56, 189, 248, 16)),
        );
    }

    let pts_src: &[f32] = if values.is_empty() { &[0.0] } else { values };
    let n = pts_src.len();
    let pad_x = 2.5_f32;
    let pad_y = 3.0_f32;
    let inner_w = (rect.width() - pad_x * 2.0).max(4.0);
    let inner_h = (rect.height() - pad_y * 2.0).max(4.0);

    let mut line_pts = Vec::with_capacity(n.max(2));
    for (i, &v) in pts_src.iter().enumerate() {
        let x = if n <= 1 {
            rect.right() - pad_x
        } else {
            rect.left() + pad_x + (i as f32 / (n - 1) as f32) * inner_w
        };
        let clamped = v.clamp(0.0, 100.0);
        let y = rect.bottom() - pad_y - (clamped / 100.0) * inner_h;
        line_pts.push(Pos2::new(x, y));
    }
    if line_pts.len() == 1 {
        line_pts.insert(0, Pos2::new(rect.left() + pad_x, line_pts[0].y));
    }

    let mut mesh = Mesh::default();
    let crest_col = with_alpha(color, 72);
    let base_col = with_alpha(color, 3);
    let base_y = rect.bottom() - 1.0;
    for (i, &pt) in line_pts.iter().enumerate() {
        mesh.vertices.push(Vertex {
            pos: pt,
            uv: WHITE_UV,
            color: crest_col,
        });
        mesh.vertices.push(Vertex {
            pos: Pos2::new(pt.x, base_y),
            uv: WHITE_UV,
            color: base_col,
        });
        if i > 0 {
            let b = (i as u32 - 1) * 2;
            mesh.indices
                .extend_from_slice(&[b, b + 2, b + 3, b, b + 3, b + 1]);
        }
    }
    p.add(Shape::mesh(mesh));

    p.add(Shape::line(
        line_pts.clone(),
        Stroke::new(3.6_f32, with_alpha(color, 44)),
    ));
    p.add(Shape::line(line_pts.clone(), Stroke::new(1.45_f32, color)));

    if let Some(&last) = line_pts.last() {
        p.circle_filled(last, 4.0, with_alpha(color, 75));
        p.circle_filled(last, 1.8, TEXT);
    }
}

fn holo_metric_module(
    ui: &mut Ui,
    label: &str,
    pct: f32,
    temp_c: Option<f32>,
    sub_txt: &str,
    node_accent: Color32,
    history: &[f32],
) {
    let outer_w = ui.available_width();
    let active_col = node_metric_color(pct, node_accent);
    let bg_idx = ui.painter().add(Shape::Noop);
    let resp = Frame::none()
        .inner_margin(Margin::symmetric(10.0, 8.5))
        .show(ui, |ui| {
            let iw = (outer_w - 20.0).max(40.0);
            ui.set_min_width(iw);
            ui.set_max_width(iw);

            ui.horizontal(|ui| {
                paint_arc_gauge(ui, pct, active_col, &format!("{pct:.0}%"), 48.0);
                let right_w = (iw - 56.0).max(40.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 46.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(right_w);
                        ui.set_max_width(right_w);
                        ui.spacing_mut().item_spacing.y = 2.5;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(label)
                                    .font(FontId::new(10.6, FontFamily::Monospace))
                                    .strong()
                                    .color(TEXT_DIM),
                            );
                            if let Some(tc) = temp_c {
                                draw_thermal_chip(ui, "TEMP", tc);
                            }
                        });
                        ui.label(
                            RichText::new(format!("{pct:.1}%"))
                                .font(FontId::new(15.0, FontFamily::Monospace))
                                .strong()
                                .color(TEXT),
                        );
                        if !sub_txt.is_empty() {
                            ui.label(
                                RichText::new(sub_txt)
                                    .font(FontId::new(9.8, FontFamily::Monospace))
                                    .color(TEXT_MUTED),
                            );
                        }
                    },
                );
            });
            ui.add_space(3.0);
            paint_plasma_cells(ui, pct, active_col, 22);
            ui.add_space(2.0);
            paint_holo_sparkline(ui, history, active_col, 27.0);
        })
        .response;

    ui.painter().set(
        bg_idx,
        build_chamfered_panel_shape(
            resp.rect,
            6.5,
            MODULE_TOP,
            MODULE_BOT,
            with_alpha(node_accent, 70),
            active_col,
            false,
        ),
    );
}

fn holo_gpu_module(
    ui: &mut Ui,
    g: &GpuCard,
    show_idx: bool,
    node_accent: Color32,
    history: &[f32],
) {
    let outer_w = ui.available_width();
    let active_col = node_metric_color(g.util_pct, node_accent);
    let bg_idx = ui.painter().add(Shape::Noop);
    let resp = Frame::none()
        .inner_margin(Margin::symmetric(10.0, 8.5))
        .show(ui, |ui| {
            let iw = (outer_w - 20.0).max(40.0);
            ui.set_min_width(iw);
            ui.set_max_width(iw);

            ui.horizontal_wrapped(|ui| {
                let prefix = if show_idx {
                    format!("GPU {}", g.index)
                } else if g.unified_memory {
                    "GPU".to_string()
                } else {
                    "dGPU".to_string()
                };
                ui.label(
                    RichText::new(format!("{prefix} // {}", g.short_name))
                        .font(FontId::new(11.5, FontFamily::Monospace))
                        .strong()
                        .color(TEXT),
                );
                if let Some(t) = g.temp_c {
                    draw_thermal_chip(ui, "CORE", t as f32);
                }
                draw_hud_chip(ui, &g.state, tone_for_status(&g.state), g.state != "FREE");
                if !g.backend.is_empty() {
                    draw_hud_chip(ui, &g.backend, PillTone::Muted, false);
                }
            });

            ui.add_space(3.0);
            ui.horizontal(|ui| {
                paint_arc_gauge(
                    ui,
                    g.util_pct,
                    active_col,
                    &format!("{:.0}%", g.util_pct),
                    48.0,
                );
                let right_w = (iw - 56.0).max(40.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 46.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(right_w);
                        ui.set_max_width(right_w);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("COMPUTE")
                                    .font(FontId::new(9.8, FontFamily::Monospace))
                                    .strong()
                                    .color(TEXT_DIM),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{:.0}%", g.util_pct))
                                        .monospace()
                                        .strong()
                                        .size(11.2)
                                        .color(TEXT),
                                );
                            });
                        });
                        paint_plasma_cells(ui, g.util_pct, active_col, 16);

                        let mem_lbl = if g.memory_label.is_empty() {
                            if g.unified_memory { "UNIFIED" } else { "VRAM" }
                        } else {
                            &g.memory_label
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(mem_lbl)
                                    .font(FontId::new(9.8, FontFamily::Monospace))
                                    .strong()
                                    .color(TEXT_DIM),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format_mem_pair(g.vram_used_gb, g.vram_total_gb))
                                        .monospace()
                                        .size(11.0)
                                        .color(TEXT),
                                );
                            });
                        });
                        paint_plasma_cells(
                            ui,
                            g.vram_pct,
                            if g.unified_memory { EMERALD_ACCENT } else { node_accent },
                            16,
                        );
                    },
                );
            });

            ui.add_space(3.0);
            paint_holo_sparkline(ui, history, active_col, 25.0);

            ui.horizontal_wrapped(|ui| {
                if !g.compute_apps.is_empty() {
                    for app in &g.compute_apps {
                        draw_hud_chip(ui, app, PillTone::LocalCyan, true);
                    }
                } else if g.claimed_by_pid > 0 {
                    draw_hud_chip(
                        ui,
                        &format!("CLAIM PID {}", g.claimed_by_pid),
                        PillTone::Warn,
                        true,
                    );
                } else {
                    draw_hud_chip(ui, "IDLE LANE", PillTone::Muted, false);
                }
                if let Some(pw) = g.power_w {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("⚡ {pw:.0} W"))
                                .monospace()
                                .size(11.0)
                                .color(TEXT_DIM),
                        );
                    });
                }
            });
        })
        .response;

    ui.painter().set(
        bg_idx,
        build_chamfered_panel_shape(
            resp.rect,
            6.5,
            MODULE_TOP,
            MODULE_BOT,
            with_alpha(node_accent, 75),
            active_col,
            false,
        ),
    );
}

fn holo_remote_soc_module(ui: &mut Ui, l: &RemoteNodeSnapshot, pal: NodePalette) {
    let outer_w = ui.available_width();
    let bg_idx = ui.painter().add(Shape::Noop);
    let resp = Frame::none()
        .inner_margin(Margin::symmetric(10.0, 8.5))
        .show(ui, |ui| {
            let iw = (outer_w - 20.0).max(40.0);
            ui.set_min_width(iw);
            ui.set_max_width(iw);

            let ig_name = l
                .igpu
                .as_ref()
                .map(|ig| ig.short_name.as_str())
                .unwrap_or("STORAGE & WORKLOADS");
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("NODE // {ig_name}"))
                        .font(FontId::new(11.4, FontFamily::Monospace))
                        .strong()
                        .color(TEXT),
                );
                if let Some(t) = l.igpu.as_ref().and_then(|ig| ig.temp_c) {
                    draw_thermal_chip(ui, "iGPU", t as f32);
                } else if let Some(ct) = l.cpu_temp_c {
                    draw_thermal_chip(ui, "SoC", ct);
                }
            });

            ui.add_space(3.0);
            let disk_free = l.disk_free_gb.unwrap_or(0.0);
            let disk_tot = l.disk_total_gb.unwrap_or(512.0).max(1.0);
            let disk_used_pct =
                (((disk_tot - disk_free).max(0.0) / disk_tot) * 100.0).clamp(0.0, 100.0);

            ui.horizontal(|ui| {
                let (gauge_pct, gauge_col, gauge_lbl) = if l.service_port > 0 {
                    (
                        if l.service_online { 100.0 } else { 0.0 },
                        if l.service_online { NEON_GREEN } else { TEXT_MUTED },
                        if l.service_online {
                            l.service_label.as_str()
                        } else {
                            "OFF"
                        },
                    )
                } else {
                    (disk_used_pct, pal.alt, "DISK")
                };
                paint_arc_gauge(ui, gauge_pct, gauge_col, gauge_lbl, 48.0);

                let right_w = (iw - 56.0).max(40.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 46.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_min_width(right_w);
                        ui.set_max_width(right_w);
                        ui.spacing_mut().item_spacing.y = 3.0;

                        if l.service_port > 0 {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{} SERVICE", l.service_label))
                                        .font(FontId::new(9.8, FontFamily::Monospace))
                                        .strong()
                                        .color(TEXT_DIM),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(if l.service_online {
                                            format!(":{} READY", l.service_port)
                                        } else {
                                            "STANDBY".into()
                                        })
                                        .monospace()
                                        .strong()
                                        .size(10.8)
                                        .color(if l.service_online {
                                            NEON_GREEN_TEXT
                                        } else {
                                            TEXT_MUTED
                                        }),
                                    );
                                });
                            });
                            paint_plasma_cells(
                                ui,
                                if l.service_online { 100.0 } else { 8.0 },
                                if l.service_online { NEON_GREEN } else { TEXT_MUTED },
                                16,
                            );
                        }

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&l.disk_label)
                                    .font(FontId::new(9.8, FontFamily::Monospace))
                                    .strong()
                                    .color(TEXT_DIM),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{} FREE", format_gb(disk_free)))
                                        .monospace()
                                        .size(10.8)
                                        .color(TEXT),
                                );
                            });
                        });
                        paint_plasma_cells(ui, disk_used_pct, pal.alt, 16);
                    },
                );
            });

            ui.add_space(4.0);
            Frame::none()
                .fill(Color32::from_rgb(5, 9, 16))
                .stroke(Stroke::new(0.9_f32, Color32::from_rgb(24, 34, 54)))
                .rounding(Rounding::same(3.0))
                .inner_margin(Margin::symmetric(8.0, 5.5))
                .show(ui, |ui| {
                    let box_w = (iw - 16.0).max(20.0);
                    ui.set_min_width(box_w);
                    ui.set_max_width(box_w);
                    if l.processes.is_empty() {
                        ui.label(
                            RichText::new("REMOTE WORKLOADS: IDLE")
                                .font(FontId::new(10.0, FontFamily::Monospace))
                                .color(TEXT_MUTED),
                        );
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("PROCS:")
                                    .font(FontId::new(9.8, FontFamily::Monospace))
                                    .strong()
                                    .color(pal.text),
                            );
                            for p in &l.processes {
                                let tag = if p.count > 1 {
                                    format!("{}×{} {:.0}M", p.name, p.count, p.mem_mb)
                                } else {
                                    format!("{} {:.0}M", p.name, p.mem_mb)
                                };
                                draw_hud_chip(ui, &tag, pal.tone, false);
                            }
                        });
                    }
                });
        })
        .response;

    ui.painter().set(
        bg_idx,
        build_chamfered_panel_shape(
            resp.rect,
            6.5,
            MODULE_TOP,
            MODULE_BOT,
            with_alpha(pal.accent, 75),
            pal.alt,
            false,
        ),
    );
}

fn render_holo_disk(ui: &mut Ui, dk: &DiskInfo, node_accent: Color32) {
    let outer_w = ui.available_width();
    let bar_col = match dk.level.as_str() {
        "crit" => PLASMA_RED,
        "warn" => SOLAR_AMBER,
        _ => node_accent,
    };
    let bg_idx = ui.painter().add(Shape::Noop);
    let resp = Frame::none()
        .inner_margin(Margin::symmetric(9.0, 6.5))
        .show(ui, |ui| {
            let iw = (outer_w - 18.0).max(24.0);
            ui.set_min_width(iw);
            ui.set_max_width(iw);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(&dk.drive)
                        .font(FontId::new(10.6, FontFamily::Monospace))
                        .strong()
                        .color(TEXT),
                );
                let c = match dk.level.as_str() {
                    "crit" => PLASMA_RED_TEXT,
                    "warn" => SOLAR_AMBER_TEXT,
                    _ => TEXT_DIM,
                };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} FREE", format_gb(dk.free_gb)))
                            .monospace()
                            .size(10.6)
                            .color(c),
                    );
                });
            });
            paint_plasma_cells(ui, dk.used_pct, bar_col, 14);
        })
        .response;

    ui.painter().set(
        bg_idx,
        build_chamfered_panel_shape(
            resp.rect,
            5.0,
            MODULE_TOP,
            MODULE_BOT,
            BORDER_SUBTLE,
            bar_col,
            false,
        ),
    );
}

fn render_local_proc_tile(ui: &mut Ui, p: &ProcGroup, total_ram_mb: f32) {
    let ram_share = ((p.mem_mb / total_ram_mb) * 100.0).clamp(1.5, 100.0);
    holo_row(ui, Some(LOCAL_ACCENT), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&p.name).strong().color(TEXT));
            if p.count > 1 {
                draw_hud_chip(ui, &format!("×{}", p.count), PillTone::LocalCyan, false);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                draw_hud_chip(ui, "ACTIVE", PillTone::Ok, false);
                let mem_str = if p.mem_mb >= 1024.0 {
                    format!("{:.2} GB", p.mem_mb / 1024.0)
                } else {
                    format!("{:.1} MB", p.mem_mb)
                };
                ui.label(
                    RichText::new(format!(
                        "{mem_str} ({:.1}%)",
                        (p.mem_mb / total_ram_mb) * 100.0
                    ))
                    .monospace()
                    .strong()
                    .size(11.2)
                    .color(LOCAL_ACCENT_TEXT),
                );
            });
        });
        paint_plasma_cells(ui, ram_share, LOCAL_ACCENT, 24);
    });
}

fn render_remote_job_tile(ui: &mut Ui, j: &RemoteJob, pal: NodePalette) -> bool {
    let mut clicked = false;
    let stripe = match j.state.as_str() {
        "running" => NEON_GREEN,
        "failed" => PLASMA_RED,
        _ => pal.alt,
    };
    holo_row(ui, Some(stripe), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(&j.name)
                    .strong()
                    .monospace()
                    .size(11.6)
                    .color(TEXT),
            );
            draw_hud_chip(
                ui,
                &j.state.to_uppercase(),
                tone_for_status(&j.state),
                j.state == "running",
            );
            if let Some(ec) = j.exit_code {
                ui.label(
                    RichText::new(format!("exit {ec}"))
                        .monospace()
                        .size(10.6)
                        .color(if ec == 0 { TEXT_DIM } else { PLASMA_RED_TEXT }),
                );
            }
            ui.label(
                RichText::new(format!("{} ago", j.age))
                    .monospace()
                    .size(10.6)
                    .color(TEXT_DIM),
            );
            if holo_mini_button(ui, "STREAM", pal.accent).clicked() {
                clicked = true;
            }
        });
        let preview = if !j.tail_last.is_empty() {
            j.tail_last.as_str()
        } else if j.state == "running" {
            "Live execution active — click STREAM to tail output"
        } else {
            "Log archived — click STREAM to inspect output"
        };
        ui.add(
            egui::Label::new(
                RichText::new(preview)
                    .monospace()
                    .size(10.5)
                    .color(if j.tail_last.is_empty() {
                        Color32::from_rgb(68, 86, 112)
                    } else {
                        TEXT_MUTED
                    }),
            )
            .truncate(),
        );
    });
    clicked
}

fn holo_row(ui: &mut Ui, stripe: Option<Color32>, body: impl FnOnce(&mut Ui)) {
    let outer_w = ui.available_width();
    let left_pad = if stripe.is_some() { 12.0 } else { 10.0 };
    let right_pad = 10.0;
    let bg_idx = ui.painter().add(Shape::Noop);
    let resp = Frame::none()
        .inner_margin(Margin {
            left: left_pad,
            right: right_pad,
            top: 7.0,
            bottom: 7.0,
        })
        .show(ui, |ui| {
            let iw = (outer_w - left_pad - right_pad).max(16.0);
            ui.set_min_width(iw);
            ui.set_max_width(iw);
            body(ui);
        })
        .response;

    let pts = chamfer_points(resp.rect, 5.0);
    let mut shapes = vec![
        Shape::convex_polygon(pts.clone(), MODULE_TOP, Stroke::NONE),
        Shape::Path(PathShape::closed_line(
            pts,
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        )),
    ];
    if let Some(sc) = stripe {
        let y0 = resp.rect.top() + 4.0;
        let y1 = resp.rect.bottom() - 5.0;
        let x = resp.rect.left() + 1.5;
        shapes.push(Shape::line_segment(
            [Pos2::new(x, y0), Pos2::new(x, y1)],
            Stroke::new(2.4_f32, sc),
        ));
    }
    ui.painter().set(bg_idx, Shape::Vec(shapes));
}

fn holo_sub_heading(ui: &mut Ui, text: &str, accent: Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(Vec2::new(6.0, 10.0), Sense::hover());
        paint_diamond(ui.painter(), r.center(), 2.6, accent);
        ui.label(
            RichText::new(text)
                .font(FontId::new(10.5, FontFamily::Monospace))
                .strong()
                .color(TEXT_DIM),
        );
    });
}

fn empty_holo_box(ui: &mut Ui, text: &str) {
    let outer_w = ui.available_width();
    let bg_idx = ui.painter().add(Shape::Noop);
    let resp = Frame::none()
        .inner_margin(Margin::symmetric(10.0, 11.0))
        .show(ui, |ui| {
            let iw = (outer_w - 20.0).max(20.0);
            ui.set_min_width(iw);
            ui.set_max_width(iw);
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(text)
                        .font(FontId::new(11.3, FontFamily::Monospace))
                        .color(TEXT_MUTED),
                );
            });
        })
        .response;
    let pts = chamfer_points(resp.rect, 5.5);
    ui.painter().set(
        bg_idx,
        Shape::Vec(vec![
            Shape::convex_polygon(pts.clone(), MODULE_BOT, Stroke::NONE),
            Shape::Path(PathShape::closed_line(
                pts,
                Stroke::new(1.0_f32, BORDER_SUBTLE),
            )),
        ]),
    );
}
