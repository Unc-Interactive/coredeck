use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_timezone")]
    pub timezone: String,
    #[serde(default = "default_stale_hours")]
    pub stale_pr_hours: f64,
    #[serde(default = "default_warn_gb")]
    pub disk_warn_gb: f64,
    #[serde(default = "default_crit_gb")]
    pub disk_crit_gb: f64,
    #[serde(default = "default_true")]
    pub show_code_deck: bool,
    #[serde(default)]
    pub intervals: IntervalsConfig,
    #[serde(default)]
    pub local_node: LocalNodeConfig,
    #[serde(default)]
    pub remote_nodes: Vec<RemoteNodeConfig>,
    #[serde(default)]
    pub projects_dirs: Vec<String>,
    #[serde(default)]
    pub worktree_dirs: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_discover_projects: bool,
    #[serde(default)]
    pub repos: Vec<RepoSpec>,
    #[serde(default)]
    pub ai_fleet: AiFleetConfig,
}

fn default_timezone() -> String {
    "local".to_string()
}
fn default_stale_hours() -> f64 {
    48.0
}
fn default_warn_gb() -> f64 {
    60.0
}
fn default_crit_gb() -> f64 {
    30.0
}
fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            timezone: default_timezone(),
            stale_pr_hours: default_stale_hours(),
            disk_warn_gb: default_warn_gb(),
            disk_crit_gb: default_crit_gb(),
            show_code_deck: true,
            intervals: IntervalsConfig::default(),
            local_node: LocalNodeConfig::default(),
            remote_nodes: Vec::new(),
            projects_dirs: Vec::new(),
            worktree_dirs: Vec::new(),
            auto_discover_projects: true,
            repos: Vec::new(),
            ai_fleet: AiFleetConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntervalsConfig {
    #[serde(default = "default_1")]
    pub local_hw_sec: u64,
    #[serde(default = "default_1")]
    pub local_files_sec: u64,
    #[serde(default = "default_2")]
    pub remote_sec: u64,
    #[serde(default = "default_30")]
    pub github_sec: u64,
}
fn default_1() -> u64 {
    1
}
fn default_2() -> u64 {
    2
}
fn default_30() -> u64 {
    30
}
impl Default for IntervalsConfig {
    fn default() -> Self {
        Self {
            local_hw_sec: 1,
            local_files_sec: 1,
            remote_sec: 2,
            github_sec: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalNodeConfig {
    #[serde(default)]
    pub name: String, // Blank = auto-detect OS hostname
    #[serde(default)]
    pub role_label: String, // Blank = auto-detect from hardware profile (e.g. APPLE SILICON / AI RIG / WORKSTATION)
    #[serde(default)]
    pub disks: Vec<String>, // Blank = auto-detect fixed drives / mounts
    #[serde(default = "default_heavy_procs")]
    pub heavy_processes: Vec<String>,
    #[serde(default)]
    pub gpu_claim_dir: String,
    #[serde(default)]
    pub service_port: u16, // Optional local TCP tunnel/API probe (0 = disabled)
    #[serde(default = "default_service_label")]
    pub service_label: String,
}
fn default_service_label() -> String {
    "API".to_string()
}
fn default_heavy_procs() -> Vec<String> {
    vec![
        "Unity".into(),
        "UnrealEditor".into(),
        "blender".into(),
        "ollama".into(),
        "llama-server".into(),
        "vllm".into(),
        "comfyui".into(),
        "python".into(),
        "python3".into(),
        "cargo".into(),
        "rustc".into(),
        "dotnet".into(),
        "node".into(),
        "ffmpeg".into(),
        "claude".into(),
        "Codex".into(),
        "cursor".into(),
    ]
}
impl Default for LocalNodeConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            role_label: String::new(),
            disks: Vec::new(),
            heavy_processes: default_heavy_procs(),
            gpu_claim_dir: String::new(),
            service_port: 0,
            service_label: default_service_label(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteNodeConfig {
    #[serde(default)]
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_remote_name")]
    pub name: String,
    #[serde(default)]
    pub role_label: String,
    #[serde(default)]
    pub ssh_host: String,
    /// `"auto"` | `"windows"` | `"linux"` | `"macos"`
    #[serde(default = "default_auto_os")]
    pub os_kind: String,
    /// `"violet"` | `"emerald"` | `"amber"` | `"sky"` | `"rose"` (blank = auto cycle)
    #[serde(default)]
    pub accent: String,
    #[serde(default)]
    pub service_port: u16,
    #[serde(default = "default_service_label")]
    pub service_label: String,
    #[serde(default)]
    pub logs_dir: String,
    #[serde(default = "default_remote_procs")]
    pub heavy_processes: Vec<String>,
}
fn default_remote_name() -> String {
    "REMOTE-NODE".to_string()
}
fn default_auto_os() -> String {
    "auto".to_string()
}
fn default_remote_procs() -> Vec<String> {
    vec![
        "python".into(),
        "python3".into(),
        "vllm".into(),
        "llama-server".into(),
        "ollama".into(),
        "blender".into(),
        "Unity".into(),
        "cargo".into(),
        "dotnet".into(),
        "ffmpeg".into(),
    ]
}
impl Default for RemoteNodeConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            name: default_remote_name(),
            role_label: String::new(),
            ssh_host: String::new(),
            os_kind: default_auto_os(),
            accent: String::new(),
            service_port: 0,
            service_label: default_service_label(),
            logs_dir: String::new(),
            heavy_processes: default_remote_procs(),
        }
    }
}

impl RemoteNodeConfig {
    pub fn effective_id(&self, idx: usize) -> String {
        if !self.id.trim().is_empty() {
            self.id.trim().to_string()
        } else if !self.ssh_host.trim().is_empty() {
            format!("node-{}-{}", idx + 2, self.ssh_host.trim())
        } else {
            format!("node-{}", idx + 2)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoSpec {
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub path: String,
    #[serde(default = "default_main")]
    pub default_branch: String,
}
fn default_main() -> String {
    "main".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiFleetConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub detect_codex_sessions: bool,
    #[serde(default)]
    pub sessions_file: String,
    #[serde(default)]
    pub activity_log_md: String,
}
impl Default for AiFleetConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            detect_codex_sessions: true,
            sessions_file: String::new(),
            activity_log_md: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RingSeries {
    points: VecDeque<f32>,
    max_points: usize,
    min_interval_sec: f64,
    last_push: Option<Instant>,
}

impl RingSeries {
    pub fn new(max_points: usize, min_interval_sec: f64) -> Self {
        Self {
            points: VecDeque::with_capacity(max_points),
            max_points,
            min_interval_sec,
            last_push: None,
        }
    }

    pub fn push(&mut self, val: f32) {
        let now = Instant::now();
        let append = match self.last_push {
            None => true,
            Some(prev) => now.duration_since(prev).as_secs_f64() >= self.min_interval_sec,
        };
        if append || self.points.is_empty() {
            if self.points.len() >= self.max_points {
                self.points.pop_front();
            }
            self.points.push_back(val);
            self.last_push = Some(now);
        } else if let Some(back) = self.points.back_mut() {
            *back = val;
        }
    }

    pub fn as_vec(&self) -> Vec<f32> {
        self.points.iter().copied().collect()
    }
}

#[derive(Debug, Clone)]
pub struct NodeHistory {
    pub cpu: RingSeries,
    pub ram: RingSeries,
    pub gpus: Vec<RingSeries>,
}

impl Default for NodeHistory {
    fn default() -> Self {
        Self {
            cpu: RingSeries::new(180, 15.0),
            ram: RingSeries::new(180, 15.0),
            gpus: Vec::new(),
        }
    }
}

impl NodeHistory {
    pub fn record(&mut self, cpu_pct: f32, ram_pct: f32, gpus: &[GpuCard]) {
        self.cpu.push(cpu_pct);
        self.ram.push(ram_pct);
        while self.gpus.len() < gpus.len() {
            self.gpus.push(RingSeries::new(180, 15.0));
        }
        for (i, g) in gpus.iter().enumerate() {
            self.gpus[i].push(g.util_pct);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SelfUsage {
    pub ram_mb: f32,
    pub cpu_pct: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RamInfo {
    pub used_gb: f32,
    pub total_gb: f32,
    pub free_gb: f32,
    pub pct: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiskInfo {
    pub drive: String,
    pub free_gb: f32,
    pub total_gb: f32,
    pub used_pct: f32,
    pub level: String, // "ok" | "warn" | "crit"
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GpuCard {
    pub index: usize,
    pub name: String,
    pub short_name: String,
    pub util_pct: f32,
    pub vram_used_gb: f32,
    pub vram_total_gb: f32,
    pub vram_pct: f32,
    pub temp_c: Option<i32>,
    pub power_w: Option<f32>,
    pub state: String, // "FREE" | "CLAIMED" | "BUSY" | "UNIFIED" | "SHARED APU"
    pub claimed_by_pid: u32,
    pub compute_apps: Vec<String>,
    #[serde(default)]
    pub unified_memory: bool,
    #[serde(default)]
    pub backend: String, // "NVML" | "APPLE METAL" | "ROCM" | "NVIDIA-SMI" | "DRM" | "APU"
    #[serde(default)]
    pub memory_label: String, // "VRAM" | "UNIFIED"
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProcGroup {
    pub name: String,
    pub count: usize,
    pub mem_mb: f32,
}

#[derive(Debug, Clone, Default)]
pub struct LocalNodeSnapshot {
    pub name: String,
    pub role_label: String,
    pub os_label: String,
    pub cpu_model: String,
    pub logical_cores: u32,
    pub cpu_pct: f32,
    pub cpu_temp_c: Option<f32>,
    pub ram: RamInfo,
    pub is_unified_memory: bool,
    pub memory_label: String,
    pub disks: Vec<DiskInfo>,
    pub gpus: Vec<GpuCard>,
    pub processes: Vec<ProcGroup>,
    pub service_online: bool,
    pub service_port: u16,
    pub service_label: String,
    pub self_usage: SelfUsage,
    pub updated_ts: String,
}

#[derive(Debug, Clone, Default)]
pub struct RemoteJob {
    pub name: String,
    pub state: String, // "running" | "done" | "failed"
    pub exit_code: Option<i32>,
    pub age: String,
    pub tail_last: String,
}

#[derive(Debug, Clone, Default)]
pub struct RemoteNodeSnapshot {
    pub id: String,
    pub order_index: usize,
    pub enabled: bool,
    pub loaded: bool,
    pub online: bool,
    pub name: String,
    pub role_label: String,
    pub os_label: String,
    pub detected_os: String, // "windows" | "linux" | "macos"
    pub accent: String,
    pub cpu_model: String,
    pub logical_cores: u32,
    pub ssh_host: String,
    pub logs_dir: String,
    pub error: String,
    pub last_seen_ts: String,
    pub cpu_pct: f32,
    pub cpu_temp_c: Option<f32>,
    pub ram: RamInfo,
    pub is_unified_memory: bool,
    pub memory_label: String,
    pub disk_label: String,
    pub disk_free_gb: Option<f32>,
    pub disk_total_gb: Option<f32>,
    pub gpus: Vec<GpuCard>,
    pub igpu: Option<GpuCard>,
    pub processes: Vec<ProcGroup>,
    pub service_online: bool,
    pub service_port: u16,
    pub service_label: String,
    pub jobs: Vec<RemoteJob>,
    pub updated_ts: String,
}

#[derive(Debug, Clone, Default)]
pub struct LinkedPrMini {
    pub number: u64,
    pub state: String,
    pub url: String,
}

#[derive(Debug, Clone, Default)]
pub struct WorktreeInfo {
    pub repo_name: String,
    pub repo_slug: String,
    pub folder_name: String,
    pub path: String,
    pub is_worktree: bool,
    pub branch: String,
    pub default_branch: String,
    pub short_sha: String,
    pub dirty_count: usize,
    pub has_upstream: bool,
    pub unpushed_count: usize,
    pub ahead_main: usize,
    pub behind_main: usize,
    pub last_commit_epoch: i64,
    pub last_commit_age: String,
    pub last_commit_subject: String,
    pub sync_status: String,
    pub pr: Option<LinkedPrMini>,
}

#[derive(Debug, Clone, Default)]
pub struct GitLocalSnapshot {
    pub repos: Vec<WorktreeInfo>,
    pub worktrees: Vec<WorktreeInfo>,
    pub discovered_slugs: Vec<RepoSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LinkedWtMini {
    pub name: String,
    pub path: String,
    pub dirty_count: usize,
    pub sync_status: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullRequest {
    pub repo: String,
    pub repo_name: String,
    pub number: u64,
    pub title: String,
    pub branch: String,
    pub state: String,
    pub is_draft: bool,
    pub mergeable: String,
    pub author: String,
    pub url: String,
    pub updated_epoch: i64,
    pub updated_ts: String,
    pub age: String,
    pub stale: bool,
    pub ci_status: String,
    pub ci_summary: String,
    pub ci_failing_names: Vec<String>,
    #[serde(default)]
    pub worktree: Option<LinkedWtMini>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkflowRun {
    pub repo: String,
    pub repo_name: String,
    pub title: String,
    pub workflow: String,
    pub branch: String,
    pub result: String,
    pub url: String,
    pub updated_epoch: i64,
    pub age: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommitInfo {
    pub repo: String,
    pub repo_name: String,
    pub sha: String,
    pub message: String,
    pub author: String,
    pub url: String,
    pub date_epoch: i64,
    pub date_ts: String,
    pub age: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RepoSummary {
    pub name: String,
    pub slug: String,
    pub open_count: usize,
    pub stale_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubSnapshot {
    pub ok: bool,
    pub cached: bool,
    pub gh_available: bool,
    pub errors: Vec<String>,
    pub repos: Vec<RepoSummary>,
    pub open_prs: Vec<PullRequest>,
    pub recent_prs: Vec<PullRequest>,
    pub workflow_runs: Vec<WorkflowRun>,
    pub recent_commits: Vec<CommitInfo>,
    pub updated_ts: String,
}

#[derive(Debug, Clone, Default)]
pub struct AgentSession {
    pub tool: String,
    pub tag: String,
    pub title: String,
    pub status: String,
    pub note: String,
    pub pr: Option<u64>,
    pub pr_url: String,
    pub updated_epoch: i64,
    pub updated_ts: String,
    pub age: String,
}

#[derive(Debug, Clone, Default)]
pub struct ActivityEntry {
    pub ts: String,
    pub tool: String,
    pub repo: String,
    pub summary: String,
}

#[derive(Debug, Clone, Default)]
pub struct AiFleetSnapshot {
    pub sessions: Vec<AgentSession>,
    pub hidden_done_count: usize,
    pub activity: Vec<ActivityEntry>,
}

#[derive(Debug, Clone)]
pub struct AlertItem {
    pub critical: bool,
    pub kind: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct HistoryStore {
    pub local: NodeHistory,
    pub remotes: HashMap<String, NodeHistory>,
}

#[derive(Debug, Clone, Default)]
pub struct TowerState {
    pub local: LocalNodeSnapshot,
    pub remotes: Vec<RemoteNodeSnapshot>,
    pub git_local: GitLocalSnapshot,
    pub github: GithubSnapshot,
    pub ai_fleet: AiFleetSnapshot,
    pub alerts: Vec<AlertItem>,
    pub history: HistoryStore,
}

impl TowerState {
    pub fn upsert_remote(&mut self, snap: RemoteNodeSnapshot) {
        if snap.online {
            self.history
                .remotes
                .entry(snap.id.clone())
                .or_default()
                .record(snap.cpu_pct, snap.ram.pct, &snap.gpus);
        }
        if let Some(slot) = self.remotes.iter_mut().find(|r| r.id == snap.id) {
            *slot = snap;
        } else {
            self.remotes.push(snap);
        }
        self.remotes.sort_by_key(|r| r.order_index);
    }

    pub fn prune_remotes(&mut self, valid_ids: &[String]) {
        self.remotes.retain(|r| valid_ids.contains(&r.id));
    }

    pub fn recompute_links_and_alerts(&mut self, cfg: &Config) {
        let mut pr_by_repo_branch: HashMap<(String, String), PullRequest> = HashMap::new();
        let mut pr_by_num: HashMap<u64, PullRequest> = HashMap::new();

        for pr in self.github.recent_prs.iter().chain(self.github.open_prs.iter()) {
            pr_by_num.insert(pr.number, pr.clone());
            let key = (pr.repo.to_lowercase(), pr.branch.clone());
            let replace = match pr_by_repo_branch.get(&key) {
                None => true,
                Some(prev) => {
                    (pr.state == "OPEN" && prev.state != "OPEN")
                        || (pr.state == prev.state && pr.updated_epoch >= prev.updated_epoch)
                }
            };
            if replace {
                pr_by_repo_branch.insert(key, pr.clone());
            }
        }

        let mut wt_by_repo_branch: HashMap<(String, String), WorktreeInfo> = HashMap::new();
        for wt in &mut self.git_local.worktrees {
            let key = (wt.repo_slug.to_lowercase(), wt.branch.clone());
            let matched_pr = pr_by_repo_branch.get(&key);
            if let Some(p) = matched_pr {
                wt.pr = Some(LinkedPrMini {
                    number: p.number,
                    state: p.state.clone(),
                    url: p.url.clone(),
                });
            } else {
                wt.pr = None;
            }
            wt.sync_status = classify_worktree_status(wt, matched_pr);
            if !wt.repo_slug.is_empty() && !wt.branch.is_empty() {
                wt_by_repo_branch.insert(key, wt.clone());
            }
        }

        for pr in &mut self.github.open_prs {
            let key = (pr.repo.to_lowercase(), pr.branch.clone());
            pr.worktree = wt_by_repo_branch.get(&key).map(|w| LinkedWtMini {
                name: w.folder_name.clone(),
                path: w.path.clone(),
                dirty_count: w.dirty_count,
                sync_status: w.sync_status.clone(),
            });
        }

        for sess in &mut self.ai_fleet.sessions {
            if let Some(num) = sess.pr {
                if let Some(p) = pr_by_num.get(&num) {
                    sess.pr_url = p.url.clone();
                    if (p.state == "MERGED" || p.state == "CLOSED")
                        && sess.status != "DONE"
                        && sess.status != "MERGED"
                        && sess.status != "CLOSED"
                    {
                        sess.status = p.state.clone();
                    }
                }
            }
        }

        self.alerts = build_alerts(cfg, &self.local, &self.remotes, &self.github, &self.ai_fleet);
    }
}

pub fn classify_worktree_status(wt: &WorktreeInfo, pr: Option<&PullRequest>) -> String {
    if wt.dirty_count > 0 {
        return "UNSAVED EDITS".to_string();
    }
    let def_br = if wt.default_branch.is_empty() {
        "main"
    } else {
        &wt.default_branch
    };
    if wt.branch == def_br && !wt.is_worktree {
        if wt.unpushed_count > 0 {
            return "NOT PUSHED".to_string();
        }
        if wt.behind_main > 0 {
            return "BEHIND MAIN".to_string();
        }
        return "CLEAN MAIN".to_string();
    }
    if let Some(p) = pr {
        if p.state == "MERGED"
            && (wt.last_commit_epoch == 0
                || p.updated_epoch == 0
                || wt.last_commit_epoch <= p.updated_epoch + 120)
        {
            return if wt.is_worktree {
                "MERGED — CLEANUP READY".into()
            } else {
                "MERGED".into()
            };
        }
    }
    if !wt.has_upstream {
        if wt.ahead_main == 0 {
            return if wt.is_worktree {
                "MERGED — CLEANUP READY".into()
            } else {
                "SAME AS MAIN".into()
            };
        }
        return "NOT PUSHED".to_string();
    }
    if wt.unpushed_count > 0 {
        return "NOT PUSHED".to_string();
    }
    if let Some(p) = pr {
        match p.state.as_str() {
            "OPEN" => return "PR OPEN".to_string(),
            "MERGED" => {
                return if wt.is_worktree {
                    "MERGED — CLEANUP READY".into()
                } else {
                    "MERGED".into()
                }
            }
            "CLOSED" => return "PR CLOSED".to_string(),
            _ => {}
        }
    }
    if wt.ahead_main == 0 {
        "SAME AS MAIN".to_string()
    } else {
        "PUSHED".to_string()
    }
}

pub fn build_alerts(
    cfg: &Config,
    local: &LocalNodeSnapshot,
    remotes: &[RemoteNodeSnapshot],
    github: &GithubSnapshot,
    ai: &AiFleetSnapshot,
) -> Vec<AlertItem> {
    let mut alerts = Vec::new();
    if cfg.ai_fleet.enabled {
        for s in &ai.sessions {
            if s.status == "WAITING" {
                alerts.push(AlertItem {
                    critical: false,
                    kind: "waiting".into(),
                    title: format!("{} waiting: {}", s.tag, s.title),
                    detail: if s.note.is_empty() {
                        format!("Updated {} ago", s.age)
                    } else {
                        s.note.clone()
                    },
                });
            }
        }
    }

    let crit_gb = cfg.disk_crit_gb as f32;
    let local_nm = if local.name.is_empty() {
        "Local Node"
    } else {
        &local.name
    };
    for d in &local.disks {
        if d.free_gb < crit_gb {
            alerts.push(AlertItem {
                critical: true,
                kind: "disk".into(),
                title: format!("{local_nm} {}: low storage ({:.1} GB free)", d.drive, d.free_gb),
                detail: "Free storage space before running large builds, weights, or captures."
                    .into(),
            });
        }
    }
    for rem in remotes {
        if rem.enabled && rem.online {
            if let Some(free) = rem.disk_free_gb {
                if free < crit_gb {
                    let dl = if rem.disk_label.is_empty() {
                        "storage"
                    } else {
                        &rem.disk_label
                    };
                    alerts.push(AlertItem {
                        critical: true,
                        kind: "disk".into(),
                        title: format!("{} {dl}: low storage ({free:.1} GB free)", rem.name),
                        detail: "Free remote storage space before queuing heavy workloads.".into(),
                    });
                }
            }
        }
    }

    if cfg.show_code_deck {
        let stale: Vec<&PullRequest> = github.open_prs.iter().filter(|p| p.stale).collect();
        if !stale.is_empty() {
            let nums: Vec<String> = stale.iter().take(6).map(|p| format!("#{}", p.number)).collect();
            alerts.push(AlertItem {
                critical: true,
                kind: "stale_pr".into(),
                title: format!(
                    "{} stale open PR(s) untouched > {}h",
                    stale.len(),
                    cfg.stale_pr_hours as u64
                ),
                detail: format!(
                    "Needs decision (merge, update, or close): {}",
                    nums.join(", ")
                ),
            });
        }

        let failing: Vec<&PullRequest> = github
            .open_prs
            .iter()
            .filter(|p| p.ci_status == "fail")
            .collect();
        if !failing.is_empty() {
            let nums: Vec<String> = failing
                .iter()
                .take(6)
                .map(|p| format!("#{}", p.number))
                .collect();
            alerts.push(AlertItem {
                critical: false,
                kind: "ci_fail".into(),
                title: format!("{} open PR(s) with failing CI checks", failing.len()),
                detail: nums.join(", "),
            });
        }
    }
    alerts
}

pub fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
