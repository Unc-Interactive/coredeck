#![cfg_attr(not(test), windows_subsystem = "windows")]

mod collectors;
mod model;
mod platform;
mod ui;
mod util;

use crate::collectors::*;
use crate::model::{Config, TowerState};
use crate::platform::{CpuTracker, GpuBackend};
use crate::ui::{CoreDeckApp, RefreshTriggers};
use crate::util::{kill_tree, read_text_utf8_bom};
use eframe::egui;
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, RwLock,
};
use std::thread;
use std::time::{Duration, Instant};

fn resolve_base_dir() -> PathBuf {
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("config.json").is_file() || dir.join("config.example.json").is_file() {
                return dir.to_path_buf();
            }
            if let Some(grand) = dir.parent().and_then(Path::parent) {
                if grand.join("config.json").is_file()
                    || grand.join("config.example.json").is_file()
                {
                    return grand.to_path_buf();
                }
            }
            return dir.to_path_buf();
        }
    }
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn load_config(base_dir: &Path) -> Config {
    for candidate in [
        base_dir.join("config.json"),
        base_dir.join("config.local.json"),
        base_dir.join("config.example.json"),
    ] {
        if let Some(txt) = read_text_utf8_bom(&candidate) {
            if let Ok(cfg) = serde_json::from_str::<Config>(&txt) {
                return cfg;
            }
        }
    }
    Config::default()
}

/// Procedural CoreDeck Hex-Core 64x64 RGBA window icon (zero external image crate deps).
fn build_window_icon() -> egui::IconData {
    let size = 64usize;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 + 0.5) / size as f32 - 0.5;
            let ny = (y as f32 + 0.5) / size as f32 - 0.5;
            let ax = nx.abs();
            let ay = ny.abs();
            // Chamfered octagon outer silhouette
            let oct = ax.max(ay).max((ax + ay) * 0.72);
            if oct > 0.46 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let (mut r, mut g, mut b) = if oct > 0.42 {
                (0u8, 234u8, 255u8)
            } else {
                (8u8, 15u8, 28u8)
            };

            // Inner glowing hexagon ring
            let hex = (ax * 0.8660254 + ay * 0.5).max(ay);
            if (0.20..=0.26).contains(&hex) {
                (r, g, b) = (0, 234, 255);
            } else if hex < 0.14 {
                (r, g, b) = (16, 235, 168);
            }

            // Cardinal trace pins connecting hex core to frame
            if (ax < 0.025 && ay > 0.26 && ay < 0.40) || (ay < 0.025 && ax > 0.26 && ax < 0.40) {
                (r, g, b) = (56, 189, 248);
            }

            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    egui::IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    }
}

fn spawn_collectors(
    base_dir: PathBuf,
    cfg_lock: Arc<RwLock<Config>>,
    cfg_gen: Arc<AtomicU64>,
    shared: Arc<Mutex<TowerState>>,
    triggers: Arc<RefreshTriggers>,
    ctx_holder: Arc<Mutex<Option<egui::Context>>>,
    ssh_pids: Arc<Mutex<HashMap<String, u32>>>,
) {
    let cache_path = base_dir.join("runtime").join("github-cache.json");
    if let Some(cached) = load_cached_github(&cache_path) {
        let cfg = cfg_lock.read().map(|g| g.clone()).unwrap_or_default();
        if let Ok(mut st) = shared.lock() {
            st.github = cached;
            st.recompute_links_and_alerts(&cfg);
        }
    }

    let notify = |holder: &Arc<Mutex<Option<egui::Context>>>| {
        if let Ok(g) = holder.lock() {
            if let Some(ref ctx) = *g {
                ctx.request_repaint();
            }
        }
    };

    // 1. Local Compute Node Loop (Windows Win32+NVML / macOS Apple Silicon / Linux /proc+NVML/ROCm/DRM)
    {
        let cfg_lock = Arc::clone(&cfg_lock);
        let shared = Arc::clone(&shared);
        let triggers = Arc::clone(&triggers);
        let ctx_h = Arc::clone(&ctx_holder);
        thread::spawn(move || {
            let mut tracker = CpuTracker::new();
            let gpu_backend = GpuBackend::try_init();
            let identity = platform::detect_host_identity();
            thread::sleep(Duration::from_millis(120));
            loop {
                triggers.local_hw.store(false, Ordering::Relaxed);
                let cfg = cfg_lock.read().map(|g| g.clone()).unwrap_or_default();
                let snap = collect_local_node(&cfg, &mut tracker, gpu_backend.as_ref(), &identity);
                if let Ok(mut st) = shared.lock() {
                    st.history.local.record(snap.cpu_pct, snap.ram.pct, &snap.gpus);
                    st.local = snap;
                    st.recompute_links_and_alerts(&cfg);
                }
                notify(&ctx_h);
                wait_or_triggered(
                    &triggers.local_hw,
                    Duration::from_secs(cfg.intervals.local_hw_sec.max(1)),
                );
            }
        });
    }

    // 2A. Mtime-Guarded AI Agent Fleet Watcher
    {
        let cfg_lock = Arc::clone(&cfg_lock);
        let shared = Arc::clone(&shared);
        let triggers = Arc::clone(&triggers);
        let ctx_h = Arc::clone(&ctx_holder);
        thread::spawn(move || {
            let mut last_fp: Option<u64> = None;
            let mut last_full = Instant::now() - Duration::from_secs(60);
            loop {
                let forced = triggers.ai.swap(false, Ordering::Relaxed);
                let cfg = cfg_lock.read().map(|g| g.clone()).unwrap_or_default();
                if !cfg.ai_fleet.enabled {
                    wait_or_triggered(&triggers.ai, Duration::from_secs(3));
                    continue;
                }
                let fp = ai_fleet_fingerprint(&cfg);
                if forced || last_fp != Some(fp) || last_full.elapsed() >= Duration::from_secs(15)
                {
                    let ai = collect_ai_fleet(&cfg);
                    if let Ok(mut st) = shared.lock() {
                        st.ai_fleet = ai;
                        st.recompute_links_and_alerts(&cfg);
                    }
                    notify(&ctx_h);
                    last_fp = Some(fp);
                    last_full = Instant::now();
                }
                wait_or_triggered(
                    &triggers.ai,
                    Duration::from_secs(cfg.intervals.local_files_sec.clamp(1, 5)),
                );
            }
        });
    }

    // 2B. Mtime-Guarded Local Git & Worktrees Watcher
    {
        let cfg_lock = Arc::clone(&cfg_lock);
        let shared = Arc::clone(&shared);
        let triggers = Arc::clone(&triggers);
        let ctx_h = Arc::clone(&ctx_holder);
        thread::spawn(move || {
            let mut last_fp: Option<u64> = None;
            let mut tracked_paths: Vec<String> = Vec::new();
            let mut last_full = Instant::now() - Duration::from_secs(60);
            loop {
                let forced = triggers.git.swap(false, Ordering::Relaxed);
                let cfg = cfg_lock.read().map(|g| g.clone()).unwrap_or_default();
                if !cfg.show_code_deck {
                    wait_or_triggered(&triggers.git, Duration::from_secs(3));
                    continue;
                }
                let fp = git_local_fingerprint(&cfg, &tracked_paths);
                if forced || last_fp != Some(fp) || last_full.elapsed() >= Duration::from_secs(20)
                {
                    let git = collect_git_local(&cfg);
                    tracked_paths = git.worktrees.iter().map(|w| w.path.clone()).collect();
                    let new_fp = git_local_fingerprint(&cfg, &tracked_paths);
                    if let Ok(mut st) = shared.lock() {
                        st.git_local = git;
                        st.recompute_links_and_alerts(&cfg);
                    }
                    notify(&ctx_h);
                    last_fp = Some(new_fp);
                    last_full = Instant::now();
                }
                wait_or_triggered(&triggers.git, Duration::from_secs(2));
            }
        });
    }

    // 3. Dynamic 0..N Multi-OS Remote SSH Cluster Supervisor
    {
        let cfg_lock = Arc::clone(&cfg_lock);
        let cfg_gen = Arc::clone(&cfg_gen);
        let shared = Arc::clone(&shared);
        let triggers = Arc::clone(&triggers);
        let ctx_h = Arc::clone(&ctx_holder);
        let ssh_pids = Arc::clone(&ssh_pids);
        thread::spawn(move || {
            let mut active_gen = u64::MAX;
            loop {
                let cur_gen = cfg_gen.load(Ordering::Relaxed);
                if cur_gen != active_gen {
                    active_gen = cur_gen;
                    let cfg = cfg_lock.read().map(|g| g.clone()).unwrap_or_default();
                    let valid_ids: Vec<String> = cfg
                        .remote_nodes
                        .iter()
                        .enumerate()
                        .filter(|(_, n)| n.enabled && !n.ssh_host.trim().is_empty())
                        .map(|(i, n)| n.effective_id(i))
                        .collect();
                    if let Ok(mut st) = shared.lock() {
                        st.prune_remotes(&valid_ids);
                        st.recompute_links_and_alerts(&cfg);
                    }
                    notify(&ctx_h);

                    for (idx, node) in cfg.remote_nodes.iter().enumerate() {
                        if !node.enabled || node.ssh_host.trim().is_empty() {
                            continue;
                        }
                        let node_c = node.clone();
                        let cfg_c = cfg.clone();
                        let cfg_gen_c = Arc::clone(&cfg_gen);
                        let shared_c = Arc::clone(&shared);
                        let triggers_c = Arc::clone(&triggers);
                        let ctx_c = Arc::clone(&ctx_h);
                        let pids_c = Arc::clone(&ssh_pids);
                        let my_gen = cur_gen;

                        thread::spawn(move || {
                            let mut last_seen = String::new();
                            while cfg_gen_c.load(Ordering::Relaxed) == my_gen {
                                run_remote_stream_session(
                                    &node_c,
                                    idx,
                                    &cfg_c.timezone,
                                    cfg_c.intervals.remote_sec,
                                    &mut last_seen,
                                    &pids_c,
                                    &triggers_c.remote,
                                    &cfg_gen_c,
                                    my_gen,
                                    |rem| {
                                        if let Ok(mut st) = shared_c.lock() {
                                            st.upsert_remote(rem);
                                            st.recompute_links_and_alerts(&cfg_c);
                                        }
                                        if let Ok(g) = ctx_c.lock() {
                                            if let Some(ref ctx) = *g {
                                                ctx.request_repaint();
                                            }
                                        }
                                    },
                                );
                                if cfg_gen_c.load(Ordering::Relaxed) != my_gen {
                                    break;
                                }
                                wait_or_triggered(&triggers_c.remote, Duration::from_secs(6));
                            }
                        });
                    }
                }
                thread::sleep(Duration::from_millis(250));
            }
        });
    }

    // 4. Parallel Multi-Repo GitHub Loop
    {
        let cfg_lock = Arc::clone(&cfg_lock);
        let shared = Arc::clone(&shared);
        let triggers = Arc::clone(&triggers);
        let ctx_h = Arc::clone(&ctx_holder);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(500));
            loop {
                triggers.github.store(false, Ordering::Relaxed);
                let cfg = cfg_lock.read().map(|g| g.clone()).unwrap_or_default();
                if !cfg.show_code_deck {
                    wait_or_triggered(&triggers.github, Duration::from_secs(5));
                    continue;
                }
                let discovered = shared
                    .lock()
                    .map(|st| st.git_local.discovered_slugs.clone())
                    .unwrap_or_default();
                let gh = collect_github(&cfg, &discovered, &cache_path);
                if let Ok(mut st) = shared.lock() {
                    st.github = gh;
                    st.recompute_links_and_alerts(&cfg);
                }
                notify(&ctx_h);
                wait_or_triggered(
                    &triggers.github,
                    Duration::from_secs(cfg.intervals.github_sec.max(15)),
                );
            }
        });
    }
}

fn wait_or_triggered(flag: &std::sync::atomic::AtomicBool, dur: Duration) {
    let start = Instant::now();
    while start.elapsed() < dur {
        if flag.load(Ordering::Relaxed) {
            break;
        }
        thread::sleep(Duration::from_millis(120));
    }
}

fn kill_all_ssh_pids(ssh_pids: &Arc<Mutex<HashMap<String, u32>>>) {
    if let Ok(mut g) = ssh_pids.lock() {
        for (_, pid) in g.drain() {
            kill_tree(pid);
        }
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = env::args().collect();
    let base_dir = resolve_base_dir();
    let initial_cfg = load_config(&base_dir);

    if args.iter().any(|a| a == "--check-once") {
        let mut tracker = CpuTracker::new();
        let gpu_backend = GpuBackend::try_init();
        let identity = platform::detect_host_identity();
        thread::sleep(Duration::from_millis(120));
        let t0 = Instant::now();
        let loc = collect_local_node(&initial_cfg, &mut tracker, gpu_backend.as_ref(), &identity);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let out = serde_json::json!({
            "ok": true,
            "app": "CoreDeck",
            "host": loc.name,
            "os": loc.os_label,
            "cpu": loc.cpu_model,
            "cores": loc.logical_cores,
            "unified_memory": loc.is_unified_memory,
            "ram_total_gb": loc.ram.total_gb,
            "gpu_backend_ready": gpu_backend.is_some(),
            "poll_ms": (ms * 100.0).round() / 100.0,
            "gpus": loc.gpus.len(),
            "disks": loc.disks.len(),
            "remote_nodes_configured": initial_cfg.remote_nodes.len(),
        });
        println!("{out}");
        return Ok(());
    }

    let cfg_lock = Arc::new(RwLock::new(initial_cfg));
    let cfg_gen = Arc::new(AtomicU64::new(0));
    let shared = Arc::new(Mutex::new(TowerState::default()));
    let triggers = Arc::new(RefreshTriggers::new());
    let ctx_holder: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let ssh_pids: Arc<Mutex<HashMap<String, u32>>> = Arc::new(Mutex::new(HashMap::new()));
    let prefs_path = base_dir.join("runtime").join("ui-prefs.json");
    let config_save_path = base_dir.join("config.json");

    spawn_collectors(
        base_dir,
        Arc::clone(&cfg_lock),
        Arc::clone(&cfg_gen),
        Arc::clone(&shared),
        Arc::clone(&triggers),
        Arc::clone(&ctx_holder),
        Arc::clone(&ssh_pids),
    );

    let viewport = egui::ViewportBuilder::default()
        .with_title("CoreDeck")
        .with_inner_size([1180.0, 900.0])
        .with_min_inner_size([380.0, 420.0])
        .with_icon(Arc::new(build_window_icon()));

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let ssh_exit = Arc::clone(&ssh_pids);
    let res = eframe::run_native(
        "CoreDeck",
        options,
        Box::new(move |cc| {
            if let Ok(mut h) = ctx_holder.lock() {
                *h = Some(cc.egui_ctx.clone());
            }
            Ok(Box::new(CoreDeckApp::new(
                cc,
                cfg_lock,
                cfg_gen,
                config_save_path,
                shared,
                triggers,
                prefs_path,
                ssh_pids,
            )))
        }),
    );
    kill_all_ssh_pids(&ssh_exit);
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{classify_worktree_status, PullRequest, RamInfo, RemoteNodeConfig, WorktreeInfo};
    use crate::platform::{
        parse_linux_meminfo, parse_macos_ioreg_gpu, parse_macos_vm_stat,
        parse_nvidia_smi_with_ram, parse_rocm_smi_json,
    };
    use crate::util::{
        age_text, format_epoch, format_gb, format_mem_pair, parse_github_slug, parse_to_epoch,
        redact_secrets,
    };

    #[test]
    fn test_slug_and_secret_redaction() {
        assert_eq!(
            parse_github_slug("https://user:token123@github.com/octocat/hello-world.git").as_deref(),
            Some("octocat/hello-world")
        );
        assert_eq!(
            parse_github_slug("git@github.com:Unc-Interactive/coredeck.git").as_deref(),
            Some("Unc-Interactive/coredeck")
        );
        assert!(parse_github_slug("https://gitlab.com/a/b").is_none());
        assert_eq!(
            redact_secrets("token sk-ant-abcdef1234567890 ok"),
            "token <redacted> ok"
        );
    }

    #[test]
    fn test_timestamps_age_and_capacity_formatting() {
        let ep = parse_to_epoch("2026-12-08T15:30:00Z").expect("iso");
        let ts = format_epoch(ep, "America/Chicago", false);
        assert!(ts.contains("9:30 AM"), "got {ts}");
        assert_eq!(age_text(1000, 1000 + 35 * 60), "35m");

        assert_eq!(format_gb(15.9), "15.9 GB");
        assert_eq!(format_gb(128.0), "128 GB");
        assert_eq!(format_gb(1536.0), "1.50 TB");
        assert_eq!(format_mem_pair(42.5, 128.0), "42.5 / 128 GB");
        assert_eq!(format_mem_pair(512.0, 1536.0), "0.50 / 1.50 TB");
    }

    #[test]
    fn test_nvidia_discrete_and_128gb_unified_ai_rig() {
        let ram16 = RamInfo {
            used_gb: 8.0,
            total_gb: 16.0,
            free_gb: 8.0,
            pct: 50.0,
        };
        let discrete = parse_nvidia_smi_with_ram(
            "0, NVIDIA GeForce RTX 4090, 75, 8192, 24576, 61, 210.5\n",
            &ram16,
        );
        assert_eq!(discrete.len(), 1);
        assert_eq!(discrete[0].short_name, "RTX 4090");
        assert!(!discrete[0].unified_memory);
        assert_eq!(discrete[0].memory_label, "VRAM");

        // NVIDIA DGX Spark / GB10 128 GB unified memory reports [N/A] for VRAM total
        let ram128 = RamInfo {
            used_gb: 48.2,
            total_gb: 128.0,
            free_gb: 79.8,
            pct: 37.7,
        };
        let gb10 = parse_nvidia_smi_with_ram(
            "0, NVIDIA GB10, 62, [N/A], [N/A], 54, 88.4\n",
            &ram128,
        );
        assert_eq!(gb10.len(), 1);
        assert!(gb10[0].unified_memory);
        assert_eq!(gb10[0].memory_label, "UNIFIED");
        assert_eq!(gb10[0].vram_total_gb, 128.0);
        assert_eq!(gb10[0].vram_used_gb, 48.2);
    }

    #[test]
    fn test_apple_m5_unified_memory_and_ioreg_parser() {
        let vm_out = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n\
                      Pages free:                               100000.\n\
                      Pages active:                            2000000.\n\
                      Pages wired down:                         500000.\n\
                      Pages occupied by compressor:             121440.\n";
        let ram = parse_macos_vm_stat(vm_out, 128u64 * 1024 * 1024 * 1024);
        assert_eq!(ram.total_gb, 128.0);
        assert!(ram.used_gb > 35.0 && ram.used_gb < 45.0, "got {}", ram.used_gb);

        let ioreg = r#"
          "model" = "Apple M5 Max"
          "gpu-core-count" = 40
          "PerformanceStatistics" = {"Device Utilization %"=44,"In use system memory"=34359738368}
        "#;
        let gpus = parse_macos_ioreg_gpu(ioreg, "Apple M5 Max", &ram);
        assert_eq!(gpus.len(), 1);
        assert!(gpus[0].unified_memory);
        assert_eq!(gpus[0].backend, "APPLE METAL");
        assert_eq!(gpus[0].memory_label, "UNIFIED");
        assert_eq!(gpus[0].util_pct, 44.0);
        assert_eq!(gpus[0].vram_used_gb, 32.0);
        assert_eq!(gpus[0].vram_total_gb, 128.0);
    }

    #[test]
    fn test_linux_meminfo_rocm_and_multi_gpu_remote_json() {
        let mem = parse_linux_meminfo("MemTotal:       134217728 kB\nMemAvailable:    83886080 kB\n");
        assert_eq!(mem.total_gb, 128.0);
        assert_eq!(mem.free_gb, 80.0);
        assert_eq!(mem.used_gb, 48.0);

        let rocm_json = r#"{"card0":{"Card series":"AMD Instinct MI300X","GPU use (%)":"82","VRAM Total Used Memory (B)":"68719476736","VRAM Total Memory (B)":"206158430208","Temperature (Sensor junction) (C)":"64.0"}}"#;
        let amd = parse_rocm_smi_json(rocm_json);
        assert_eq!(amd.len(), 1);
        assert_eq!(amd[0].backend, "ROCM");
        assert_eq!(amd[0].util_pct, 82.0);
        assert_eq!(amd[0].vram_total_gb, 192.0);

        let node_cfg = RemoteNodeConfig {
            id: "ai-box".into(),
            enabled: true,
            name: "DGX-BOX".into(),
            ssh_host: "dgx-local".into(),
            os_kind: "linux".into(),
            ..Default::default()
        };
        let sample = r#"{"os_label":"LINUX · AARCH64","cpu_model":"NVIDIA Grace","logical_cores":20,"cpu_pct":18.5,"cpu_temp_c":49.0,"ram":{"used_gb":44.0,"total_gb":128.0,"free_gb":84.0,"pct":34.4},"disk_label":"MOUNT /","disk_free_gb":1420.0,"disk_total_gb":4000.0,"gpus":[{"index":0,"name":"NVIDIA GB10","util_pct":71.0,"vram_used_mib":0,"vram_total_mib":0,"temp_c":58,"power_w":92.0,"backend":"NVIDIA-SMI"}],"processes":[],"service_online":true,"jobs":[]}"#;
        let snap = parse_remote_json(&node_cfg, 0, "UTC", "linux", "", sample);
        assert!(snap.online);
        assert!(snap.is_unified_memory);
        assert_eq!(snap.gpus.len(), 1);
        assert_eq!(snap.gpus[0].vram_total_gb, 128.0);
        assert_eq!(snap.gpus[0].memory_label, "UNIFIED");
        assert_eq!(snap.gpus[0].power_w, Some(92.0));

        // Guard against Blackwell/mobile NVML PMU multi-kilowatt spike glitches (e.g. 11326 W / 58422 W)
        let glitch_sample = r#"{"os_label":"WINDOWS · SSH","cpu_model":"Ryzen AI 7","logical_cores":16,"cpu_pct":10.0,"ram":{"used_gb":8.0,"total_gb":16.0,"free_gb":8.0,"pct":50.0},"gpus":[{"index":0,"name":"NVIDIA GeForce RTX 5060 Laptop GPU","util_pct":0.0,"vram_used_mib":252,"vram_total_mib":8151,"temp_c":38,"power_w":58422.5,"backend":"NVML"}]}"#;
        let gsnap = parse_remote_json(&node_cfg, 0, "UTC", "windows", "", glitch_sample);
        assert_eq!(gsnap.gpus.len(), 1);
        assert_eq!(gsnap.gpus[0].power_w, None);
    }

    #[test]
    fn test_worktree_status_ci_and_job_guard() {
        let mut wt = WorktreeInfo {
            branch: "feat/hud".into(),
            is_worktree: true,
            has_upstream: true,
            ahead_main: 2,
            ..Default::default()
        };
        let pr = PullRequest {
            state: "OPEN".into(),
            ..Default::default()
        };
        assert_eq!(classify_worktree_status(&wt, Some(&pr)), "PR OPEN");
        wt.dirty_count = 1;
        assert_eq!(classify_worktree_status(&wt, Some(&pr)), "UNSAVED EDITS");

        let rollup = serde_json::json!([
            {"name": "UnitTests", "conclusion": "SUCCESS"},
            {"name": "Clippy", "conclusion": "FAILURE"}
        ]);
        let (st, sum, fail) = summarize_ci_rollup(Some(&rollup));
        assert_eq!(st, "fail");
        assert_eq!(sum, "1/2 failed");
        assert_eq!(fail, vec!["Clippy".to_string()]);

        assert!(is_safe_job_name("ci-build_42.run"));
        assert!(!is_safe_job_name("../evil;whoami"));
    }

    #[test]
    fn test_local_host_identity_and_memory() {
        let id = platform::detect_host_identity();
        assert!(!id.hostname.is_empty());
        assert!(!id.cpu_model.is_empty());
        assert!(id.logical_cores >= 1);
        let ram = platform::get_memory_info();
        assert!(ram.total_gb > 0.0);
    }
}
