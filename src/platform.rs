use crate::model::{DiskInfo, GpuCard, RamInfo, SelfUsage};
use crate::util::run_cmd;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct HostIdentity {
    pub hostname: String,
    pub os_label: String,
    pub cpu_model: String,
    pub logical_cores: u32,
    pub is_unified_memory: bool,
    pub default_role: String,
}

pub fn shorten_gpu_name(name: &str) -> String {
    let mut s = name.trim();
    for pref in [
        "NVIDIA GeForce ",
        "NVIDIA RTX ",
        "NVIDIA ",
        "GeForce ",
        "AMD Radeon ",
        "AMD Instinct ",
        "Intel(R) ",
        "Intel ",
    ] {
        if let Some(rest) = s.strip_prefix(pref) {
            if pref == "NVIDIA RTX " {
                return format!("RTX {}", rest.trim());
            }
            if pref == "AMD Radeon " {
                return format!("Radeon {}", rest.trim());
            }
            if pref == "AMD Instinct " {
                return format!("Instinct {}", rest.trim());
            }
            s = rest.trim();
            break;
        }
    }
    s.to_string()
}

pub fn is_unified_gpu_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.contains("apple m")
        || low.contains("gb10")
        || low.contains("dgx spark")
        || low.contains("grace")
        || low.contains("jetson")
        || low.contains("orin")
        || low.contains("thor")
        || low.contains("tegra")
        || low.contains("radeon 8060s")
        || low.contains("radeon 8050s")
        || low.contains("radeon 890m")
        || low.contains("radeon 880m")
        || low.contains("radeon 860m")
        || low.contains("radeon 780m")
        || low.contains("(apu)")
}

/// Parses `nvidia-smi --query-gpu=index,name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw`
/// and gracefully handles unified-memory NVIDIA AI hardware (e.g. GB10 / DGX Spark 128 GB, Jetson/Orin)
/// where `memory.total` or `memory.used` reports `[N/A]` or `0`.
pub fn parse_nvidia_smi_with_ram(stdout: &str, system_ram: &RamInfo) -> Vec<GpuCard> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        let parts: Vec<&str> = s.split(',').map(|p| p.trim()).collect();
        if parts.len() < 6 {
            continue;
        }
        let Ok(index) = parts[0].parse::<usize>() else {
            continue;
        };
        let name = parts[1].to_string();
        let util = parts[2].parse::<f32>().unwrap_or(0.0).clamp(0.0, 100.0);
        let used_mib_opt = parts[3].parse::<f32>().ok();
        let total_mib_opt = parts[4].parse::<f32>().ok().filter(|v| *v > 0.0);
        let temp_c = parts[5].parse::<f32>().ok().map(|v| v.round() as i32);
        let power_w = parts
            .get(6)
            .and_then(|p| p.parse::<f32>().ok())
            .filter(|v| v.is_finite() && (0.0..=2000.0).contains(v))
            .map(|v| (v * 10.0).round() / 10.0);

        let unified = total_mib_opt.is_none() || is_unified_gpu_name(&name);
        let (vram_used_gb, vram_total_gb, vram_pct, memory_label) = if let Some(tot_mib) = total_mib_opt {
            let used_mib = used_mib_opt.unwrap_or(0.0);
            let pct = (used_mib / tot_mib * 100.0).clamp(0.0, 100.0);
            (
                ((used_mib / 1024.0) * 100.0).round() / 100.0,
                ((tot_mib / 1024.0) * 10.0).round() / 10.0,
                (pct * 10.0).round() / 10.0,
                if unified { "UNIFIED".to_string() } else { "VRAM".to_string() },
            )
        } else if system_ram.total_gb > 0.0 {
            let used_gb = used_mib_opt
                .map(|m| ((m / 1024.0) * 100.0).round() / 100.0)
                .unwrap_or(system_ram.used_gb);
            let pct = (used_gb / system_ram.total_gb * 100.0).clamp(0.0, 100.0);
            (
                used_gb,
                system_ram.total_gb,
                (pct * 10.0).round() / 10.0,
                "UNIFIED".to_string(),
            )
        } else {
            (0.0, 0.0, 0.0, "VRAM".to_string())
        };

        out.push(GpuCard {
            index,
            short_name: shorten_gpu_name(&name),
            name,
            util_pct: (util * 10.0).round() / 10.0,
            vram_used_gb,
            vram_total_gb,
            vram_pct,
            temp_c,
            power_w,
            state: if util >= 30.0 {
                "BUSY".to_string()
            } else {
                "FREE".to_string()
            },
            claimed_by_pid: 0,
            compute_apps: Vec::new(),
            unified_memory: unified,
            backend: "NVIDIA-SMI".to_string(),
            memory_label,
        });
    }
    out
}

pub fn parse_pmon_jobs(stdout: &str) -> HashMap<usize, Vec<String>> {
    const JOB_NAMES: &[&str] = &[
        "blender", "python", "comfy", "llama", "ollama", "vllm", "unity", "unreal", "ffmpeg",
        "handbrake", "pytorch", "triton",
    ];
    let mut map: HashMap<usize, Vec<String>> = HashMap::new();
    for line in stdout.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = s.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let Ok(idx) = parts[0].parse::<usize>() else {
            continue;
        };
        let kind = parts[2];
        let app = *parts.last().unwrap_or(&"");
        let low = app.to_ascii_lowercase();
        if kind == "C" || JOB_NAMES.iter().any(|n| low.contains(n)) {
            let entry = map.entry(idx).or_default();
            let app_s = app.to_string();
            if !entry.contains(&app_s) {
                entry.push(app_s);
            }
        }
    }
    map
}

/// Parses `rocm-smi --showuse --showmeminfo vram --showtemp --showpower --showproductname --json`
pub fn parse_rocm_smi_json(stdout: &str) -> Vec<GpuCard> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(stdout.trim()) else {
        return Vec::new();
    };
    let Some(obj) = val.as_object() else {
        return Vec::new();
    };
    let mut keys: Vec<&String> = obj.keys().filter(|k| k.starts_with("card")).collect();
    keys.sort();
    let mut out = Vec::new();
    for (idx, key) in keys.into_iter().enumerate() {
        let Some(card) = obj.get(key).and_then(|v| v.as_object()) else {
            continue;
        };
        let get_str = |needles: &[&str]| -> Option<String> {
            for (k, v) in card {
                let kl = k.to_ascii_lowercase();
                if needles.iter().any(|n| kl.contains(n)) {
                    if let Some(s) = v.as_str() {
                        if !s.trim().is_empty() {
                            return Some(s.trim().to_string());
                        }
                    } else if let Some(n) = v.as_f64() {
                        return Some(n.to_string());
                    }
                }
            }
            None
        };
        let name = get_str(&["card series", "card model", "product name"])
            .unwrap_or_else(|| format!("AMD GPU {idx}"));
        let util_pct = get_str(&["gpu use"])
            .and_then(|s| s.trim_end_matches('%').trim().parse::<f32>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 100.0);
        let used_b = get_str(&["vram total used memory"])
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let tot_b = get_str(&["vram total memory"])
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let temp_c = get_str(&["temperature (sensor junction)", "temperature (sensor edge)", "temp"])
            .and_then(|s| s.parse::<f32>().ok())
            .map(|v| v.round() as i32);
        let power_w = get_str(&["average graphics package power", "current socket graphics package power", "power"])
            .and_then(|s| s.parse::<f32>().ok())
            .map(|v| (v * 10.0).round() / 10.0);
        let gb = 1024.0 * 1024.0 * 1024.0;
        let used_gb = ((used_b / gb) * 100.0).round() as f32 / 100.0;
        let tot_gb = ((tot_b / gb) * 10.0).round() as f32 / 10.0;
        let vram_pct = if tot_b > 0.0 {
            ((used_b / tot_b * 100.0) * 10.0).round() as f32 / 10.0
        } else {
            0.0
        };
        let unified = is_unified_gpu_name(&name);
        out.push(GpuCard {
            index: idx,
            short_name: shorten_gpu_name(&name),
            name,
            util_pct,
            vram_used_gb: used_gb,
            vram_total_gb: tot_gb,
            vram_pct,
            temp_c,
            power_w,
            state: if util_pct >= 30.0 { "BUSY".into() } else { "FREE".into() },
            claimed_by_pid: 0,
            compute_apps: Vec::new(),
            unified_memory: unified,
            backend: "ROCM".into(),
            memory_label: if unified { "UNIFIED".into() } else { "VRAM".into() },
        });
    }
    out
}

/// Parses `ioreg -r -d 1 -w 0 -c IOAccelerator` output on macOS (Apple Silicon M1-M5+ & Intel)
/// without requiring root/sudo privileges.
#[allow(dead_code)]
pub fn parse_macos_ioreg_gpu(stdout: &str, cpu_brand: &str, system_ram: &RamInfo) -> Vec<GpuCard> {
    let mut model = String::new();
    let mut gpu_cores: Option<u32> = None;
    let mut util_pct: Option<f32> = None;
    let mut in_use_bytes: Option<u64> = None;
    let mut alloc_bytes: Option<u64> = None;

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if model.is_empty() && line.contains("\"model\"") {
            if let Some((_, rhs)) = line.split_once('=') {
                let cleaned = rhs.trim().trim_matches('"').trim();
                if !cleaned.is_empty() {
                    model = cleaned.to_string();
                }
            }
        }
        if gpu_cores.is_none() && line.contains("\"gpu-core-count\"") {
            if let Some((_, rhs)) = line.split_once('=') {
                gpu_cores = rhs.trim().parse::<u32>().ok();
            }
        }
        if line.contains("PerformanceStatistics") {
            if util_pct.is_none() {
                util_pct = extract_ioreg_u64(line, "\"Device Utilization %\"").map(|v| v as f32);
            }
            if in_use_bytes.is_none() {
                in_use_bytes = extract_ioreg_u64(line, "\"In use system memory\"");
            }
            if alloc_bytes.is_none() {
                alloc_bytes = extract_ioreg_u64(line, "\"Alloc system memory\"");
            }
        }
    }

    if model.is_empty() && util_pct.is_none() && in_use_bytes.is_none() {
        if !cpu_brand.to_ascii_lowercase().contains("apple") {
            return Vec::new();
        }
        model = format!("{} GPU", cpu_brand.trim());
    }

    let is_apple = model.to_ascii_lowercase().contains("apple")
        || cpu_brand.to_ascii_lowercase().contains("apple");
    let display_name = match gpu_cores {
        Some(c) if !model.contains("Core") => format!("{model} ({c}-Core GPU)"),
        _ => model.clone(),
    };
    let util = util_pct.unwrap_or(0.0).clamp(0.0, 100.0);
    let gb = 1024.0 * 1024.0 * 1024.0;
    let used_gb = in_use_bytes
        .or(alloc_bytes)
        .map(|b| ((b as f64 / gb) * 100.0).round() as f32 / 100.0)
        .unwrap_or(0.0);
    let total_gb = system_ram.total_gb;
    let vram_pct = if total_gb > 0.0 {
        ((used_gb / total_gb * 100.0) * 10.0).round() / 10.0
    } else {
        0.0
    };

    vec![GpuCard {
        index: 0,
        short_name: display_name.clone(),
        name: display_name,
        util_pct: (util * 10.0).round() / 10.0,
        vram_used_gb: used_gb,
        vram_total_gb: total_gb,
        vram_pct: vram_pct.clamp(0.0, 100.0),
        temp_c: None,
        power_w: None,
        state: if util >= 30.0 {
            "BUSY".into()
        } else {
            "FREE".into()
        },
        claimed_by_pid: 0,
        compute_apps: Vec::new(),
        unified_memory: is_apple,
        backend: if is_apple { "APPLE METAL".into() } else { "IOKIT".into() },
        memory_label: if is_apple { "UNIFIED".into() } else { "VRAM".into() },
    }]
}

#[allow(dead_code)]
fn extract_ioreg_u64(haystack: &str, key: &str) -> Option<u64> {
    let idx = haystack.find(key)?;
    let rest = &haystack[idx + key.len()..];
    let eq = rest.find('=')?;
    let after = rest[eq + 1..].trim_start();
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().ok()
}

/// Parses Linux `/proc/meminfo` cleanly for any capacity (8 GB up to multi-TB AI servers).
#[allow(dead_code)]
pub fn parse_linux_meminfo(content: &str) -> RamInfo {
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    let mut free_kb = 0u64;
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(k) = parts.next() else {
            continue;
        };
        let Some(val) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        match k {
            "MemTotal:" => total_kb = val,
            "MemAvailable:" => avail_kb = val,
            "MemFree:" => free_kb = val,
            _ => {}
        }
    }
    if total_kb == 0 {
        return RamInfo::default();
    }
    let avail = if avail_kb > 0 { avail_kb } else { free_kb };
    let total_gb = total_kb as f64 / (1024.0 * 1024.0);
    let free_gb = avail as f64 / (1024.0 * 1024.0);
    let used_gb = (total_gb - free_gb).max(0.0);
    let pct = (used_gb / total_gb * 100.0).clamp(0.0, 100.0);
    RamInfo {
        used_gb: ((used_gb * 10.0).round() / 10.0) as f32,
        total_gb: ((total_gb * 10.0).round() / 10.0) as f32,
        free_gb: ((free_gb * 10.0).round() / 10.0) as f32,
        pct: ((pct * 10.0).round() / 10.0) as f32,
    }
}

/// Parses macOS `vm_stat` + total `hw.memsize` bytes (supports 16 GB .. 512 GB+ Apple Silicon unified memory).
#[allow(dead_code)]
pub fn parse_macos_vm_stat(vm_stat_out: &str, total_bytes: u64) -> RamInfo {
    if total_bytes == 0 {
        return RamInfo::default();
    }
    let mut page_size: u64 = 16384;
    let mut active: u64 = 0;
    let mut wired: u64 = 0;
    let mut compressed: u64 = 0;
    let mut speculative: u64 = 0;

    for line in vm_stat_out.lines() {
        let trimmed = line.trim();
        if trimmed.contains("page size of") {
            for tok in trimmed.split_whitespace() {
                if let Ok(ps) = tok.parse::<u64>() {
                    if ps >= 4096 {
                        page_size = ps;
                        break;
                    }
                }
            }
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once(':') else {
            continue;
        };
        let count = rhs
            .trim()
            .trim_end_matches('.')
            .parse::<u64>()
            .unwrap_or(0);
        match lhs.trim() {
            "Pages active" => active = count,
            "Pages wired down" => wired = count,
            "Pages occupied by compressor" => compressed = count,
            "Pages speculative" => speculative = count,
            _ => {}
        }
    }

    let gb = 1024.0 * 1024.0 * 1024.0;
    let total_gb = total_bytes as f64 / gb;
    let used_bytes = active
        .saturating_add(wired)
        .saturating_add(compressed)
        .saturating_add(speculative)
        .saturating_mul(page_size)
        .min(total_bytes);
    let used_gb = used_bytes as f64 / gb;
    let free_gb = (total_gb - used_gb).max(0.0);
    let pct = (used_gb / total_gb * 100.0).clamp(0.0, 100.0);
    RamInfo {
        used_gb: ((used_gb * 10.0).round() / 10.0) as f32,
        total_gb: ((total_gb * 10.0).round() / 10.0) as f32,
        free_gb: ((free_gb * 10.0).round() / 10.0) as f32,
        pct: ((pct * 10.0).round() / 10.0) as f32,
    }
}

pub fn poll_cli_gpus_fallback(system_ram: &RamInfo) -> Vec<GpuCard> {
    let smi = run_cmd(
        "nvidia-smi",
        &[
            "--query-gpu=index,name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw",
            "--format=csv,noheader,nounits",
        ],
        None,
        Duration::from_secs(4),
        None,
    );
    if smi.code == 0 {
        let mut parsed = parse_nvidia_smi_with_ram(&smi.stdout, system_ram);
        if !parsed.is_empty() {
            let pmon = run_cmd(
                "nvidia-smi",
                &["pmon", "-c", "1", "-s", "u"],
                None,
                Duration::from_secs(4),
                None,
            );
            let jobs = if pmon.code == 0 {
                parse_pmon_jobs(&pmon.stdout)
            } else {
                HashMap::new()
            };
            for card in &mut parsed {
                card.compute_apps = jobs.get(&card.index).cloned().unwrap_or_default();
            }
            return parsed;
        }
    }

    let rocm = run_cmd(
        "rocm-smi",
        &[
            "--showuse",
            "--showmeminfo",
            "vram",
            "--showtemp",
            "--showpower",
            "--showproductname",
            "--json",
        ],
        None,
        Duration::from_secs(4),
        None,
    );
    if rocm.code == 0 {
        let parsed = parse_rocm_smi_json(&rocm.stdout);
        if !parsed.is_empty() {
            return parsed;
        }
    }
    Vec::new()
}

// ============================================================================
// WINDOWS NATIVE BACKEND (Win32 + direct in-process nvml.dll FFI)
// ============================================================================
#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::env;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Memory::{
        MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ,
        MEMORY_BASIC_INFORMATION,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::SystemInformation::{
        GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, GetSystemTimes, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
        fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            lp_sub_key: *const u16,
            lp_value: *const u16,
            dw_flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    const HKEY_LOCAL_MACHINE: isize = -2147483646_i32 as isize;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const DRIVE_FIXED: u32 = 3;

    pub fn detect_host_identity() -> HostIdentity {
        let hostname = env::var("COMPUTERNAME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "LOCAL-PC".to_string());
        let (cpu_model, logical_cores) = get_cpu_brand_and_cores();
        let arch = std::env::consts::ARCH.to_ascii_uppercase();
        let low_cpu = cpu_model.to_ascii_lowercase();
        let is_unified = low_cpu.contains("ryzen ai max") || low_cpu.contains("snapdragon");
        let default_role = if is_unified {
            "UNIFIED AI PC · LOCAL".to_string()
        } else {
            "WORKSTATION · LOCAL".to_string()
        };
        HostIdentity {
            hostname,
            os_label: format!("WINDOWS · {arch}"),
            cpu_model,
            logical_cores,
            is_unified_memory: is_unified,
            default_role,
        }
    }

    fn get_cpu_brand_and_cores() -> (String, u32) {
        let cores = unsafe {
            let mut si: SYSTEM_INFO = zeroed();
            GetSystemInfo(&mut si);
            si.dwNumberOfProcessors.max(1)
        };
        let brand = unsafe {
            let subkey: Vec<u16> = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let val_name: Vec<u16> = "ProcessorNameString".encode_utf16().chain(Some(0)).collect();
            let mut buf = [0u16; 256];
            let mut bytes_len = (buf.len() * 2) as u32;
            let rc = RegGetValueW(
                HKEY_LOCAL_MACHINE,
                subkey.as_ptr(),
                val_name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut c_void,
                &mut bytes_len,
            );
            if rc == 0 && bytes_len >= 2 {
                let units = (bytes_len as usize / 2).min(buf.len());
                let end = buf[..units].iter().position(|&c| c == 0).unwrap_or(units);
                let raw = String::from_utf16_lossy(&buf[..end]);
                raw.split_whitespace().collect::<Vec<_>>().join(" ")
            } else {
                format!("{cores}-Thread CPU")
            }
        };
        (brand, cores)
    }

    fn ft_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    pub struct CpuTracker {
        prev_sys: Option<(u64, u64, u64)>,
        prev_self: Option<(u64, u64)>,
    }

    impl CpuTracker {
        pub fn new() -> Self {
            let mut s = Self {
                prev_sys: None,
                prev_self: None,
            };
            let _ = s.sample_cpu_and_self();
            s
        }

        pub fn sample_cpu_and_self(&mut self) -> (f32, SelfUsage) {
            let mut idle: FILETIME = unsafe { zeroed() };
            let mut kernel: FILETIME = unsafe { zeroed() };
            let mut user: FILETIME = unsafe { zeroed() };
            let ok_sys = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0;
            let cur_idle = ft_to_u64(idle);
            let cur_kernel = ft_to_u64(kernel);
            let cur_user = ft_to_u64(user);
            let sys_total = cur_kernel.saturating_add(cur_user);

            let sys_cpu_pct = if ok_sys {
                if let Some((pi, pk, pu)) = self.prev_sys {
                    let d_idle = cur_idle.saturating_sub(pi);
                    let d_tot = cur_kernel
                        .saturating_sub(pk)
                        .saturating_add(cur_user.saturating_sub(pu));
                    if d_tot > 0 {
                        ((d_tot.saturating_sub(d_idle) as f64 / d_tot as f64) * 100.0)
                            .clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    }
                } else {
                    0.0
                }
            } else {
                0.0
            };
            if ok_sys {
                self.prev_sys = Some((cur_idle, cur_kernel, cur_user));
            }

            let h_self = unsafe { GetCurrentProcess() };
            let ram_mb = process_working_set_handle(h_self);
            let mut c_time: FILETIME = unsafe { zeroed() };
            let mut e_time: FILETIME = unsafe { zeroed() };
            let mut p_kern: FILETIME = unsafe { zeroed() };
            let mut p_user: FILETIME = unsafe { zeroed() };
            let ok_proc = unsafe {
                GetProcessTimes(h_self, &mut c_time, &mut e_time, &mut p_kern, &mut p_user)
            } != 0;
            let proc_total = ft_to_u64(p_kern).saturating_add(ft_to_u64(p_user));

            let self_cpu_pct = if ok_sys && ok_proc {
                if let Some((prev_p, prev_s)) = self.prev_self {
                    let d_p = proc_total.saturating_sub(prev_p);
                    let d_s = sys_total.saturating_sub(prev_s);
                    if d_s > 0 {
                        ((d_p as f64 / d_s as f64) * 100.0).clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    }
                } else {
                    0.0
                }
            } else {
                0.0
            };
            if ok_sys && ok_proc {
                self.prev_self = Some((proc_total, sys_total));
            }

            (
                (sys_cpu_pct * 10.0).round() / 10.0,
                SelfUsage {
                    ram_mb: (ram_mb * 10.0).round() / 10.0,
                    cpu_pct: (self_cpu_pct * 10.0).round() / 10.0,
                },
            )
        }
    }

    fn process_working_set_handle(handle: *mut c_void) -> f32 {
        unsafe {
            let mut pmc: PROCESS_MEMORY_COUNTERS = zeroed();
            pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            if K32GetProcessMemoryInfo(handle, &mut pmc, pmc.cb) != 0 {
                (pmc.WorkingSetSize as f64 / (1024.0 * 1024.0)) as f32
            } else {
                0.0
            }
        }
    }

    pub fn process_working_set_mb(pid: u32) -> f32 {
        if pid == 0 {
            return 0.0;
        }
        unsafe {
            let mut h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
            if h.is_null() {
                h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            }
            if h.is_null() {
                return 0.0;
            }
            let mb = process_working_set_handle(h);
            CloseHandle(h);
            (mb * 10.0).round() / 10.0
        }
    }

    pub fn pid_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return false;
            }
            let mut code: u32 = 0;
            let ok = GetExitCodeProcess(h, &mut code) != 0;
            CloseHandle(h);
            ok && code == 259
        }
    }

    pub fn get_memory_info() -> RamInfo {
        unsafe {
            let mut ms: MEMORYSTATUSEX = zeroed();
            ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut ms) == 0 || ms.ullTotalPhys == 0 {
                return RamInfo::default();
            }
            let gb = 1024.0 * 1024.0 * 1024.0;
            let total = ms.ullTotalPhys as f64 / gb;
            let free = ms.ullAvailPhys as f64 / gb;
            let used = (total - free).max(0.0);
            let pct = (used / total * 100.0).clamp(0.0, 100.0);
            RamInfo {
                used_gb: ((used * 10.0).round() / 10.0) as f32,
                total_gb: ((total * 10.0).round() / 10.0) as f32,
                free_gb: ((free * 10.0).round() / 10.0) as f32,
                pct: ((pct * 10.0).round() / 10.0) as f32,
            }
        }
    }

    fn discover_fixed_drives() -> Vec<String> {
        let mask = unsafe { GetLogicalDrives() };
        let mut out = Vec::new();
        for i in 0..26u32 {
            if (mask & (1 << i)) == 0 {
                continue;
            }
            let letter = (b'A' + i as u8) as char;
            let root_w: Vec<u16> = format!("{letter}:\\\0").encode_utf16().collect();
            if unsafe { GetDriveTypeW(root_w.as_ptr()) } == DRIVE_FIXED {
                out.push(format!("{letter}:"));
            }
        }
        out
    }

    pub fn get_disks_info(drives: &[String], warn_gb: f64, crit_gb: f64) -> Vec<DiskInfo> {
        let auto_list;
        let targets: &[String] = if drives.is_empty() {
            auto_list = discover_fixed_drives();
            &auto_list
        } else {
            drives
        };
        let mut out = Vec::new();
        for raw in targets {
            let letter = raw
                .trim()
                .trim_end_matches(&[':', '\\', '/'][..])
                .to_uppercase();
            if letter.is_empty() {
                continue;
            }
            let root_w: Vec<u16> = format!("{letter}:\\\0").encode_utf16().collect();
            let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
            let ok = unsafe {
                GetDiskFreeSpaceExW(root_w.as_ptr(), &mut avail, &mut total, &mut free)
            } != 0;
            if !ok || total == 0 {
                continue;
            }
            let gb = 1024.0 * 1024.0 * 1024.0;
            let free_gb = avail as f64 / gb;
            let total_gb = total as f64 / gb;
            let used_pct = ((1.0 - free_gb / total_gb) * 100.0).clamp(0.0, 100.0);
            let level = if free_gb < crit_gb {
                "crit"
            } else if free_gb < warn_gb {
                "warn"
            } else {
                "ok"
            };
            out.push(DiskInfo {
                drive: format!("{letter}:"),
                free_gb: ((free_gb * 10.0).round() / 10.0) as f32,
                total_gb: ((total_gb * 10.0).round() / 10.0) as f32,
                used_pct: ((used_pct * 10.0).round() / 10.0) as f32,
                level: level.to_string(),
            });
        }
        out
    }

    pub fn read_cpu_temp_c() -> Option<f32> {
        unsafe {
            let name: Vec<u16> = "MAHMSharedMemory\0".encode_utf16().collect();
            let h = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
            if h.is_null() {
                return None;
            }
            let view = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 0);
            if view.Value.is_null() {
                CloseHandle(h);
                return None;
            }
            let mut result: Option<f32> = None;
            let base = view.Value as *const u8;
            let mut mbi: MEMORY_BASIC_INFORMATION = zeroed();
            let queried = VirtualQuery(view.Value, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>());
            let region_len = if queried > 0 { mbi.RegionSize } else { 0 };
            if region_len >= 24 {
                let sig = u32::from_le_bytes(*(base as *const [u8; 4]));
                let hdr_sz = u32::from_le_bytes(*(base.add(8) as *const [u8; 4])) as usize;
                let num_entries = u32::from_le_bytes(*(base.add(12) as *const [u8; 4])) as usize;
                let entry_sz = u32::from_le_bytes(*(base.add(16) as *const [u8; 4])) as usize;
                if (sig == 0x4D41_484D || sig == 0x4D48_414D)
                    && entry_sz >= 1304
                    && num_entries <= 512
                    && hdr_sz.saturating_add(num_entries.saturating_mul(entry_sz)) <= region_len
                {
                    let mut fallback: Option<f32> = None;
                    for i in 0..num_entries {
                        let e_ptr = base.add(hdr_sz + i * entry_sz);
                        let src = std::slice::from_raw_parts(e_ptr, 260);
                        let end = src.iter().position(|&b| b == 0).unwrap_or(260);
                        let src_name = String::from_utf8_lossy(&src[..end]);
                        let val = f32::from_le_bytes(*(e_ptr.add(1300) as *const [u8; 4]));
                        if !val.is_finite() || !(5.0..=125.0).contains(&val) {
                            continue;
                        }
                        if src_name.eq_ignore_ascii_case("CPU temperature") {
                            result = Some((val * 10.0).round() / 10.0);
                            break;
                        }
                        let low = src_name.to_ascii_lowercase();
                        if low.starts_with("cpu") && low.ends_with("temperature") {
                            let rounded = (val * 10.0).round() / 10.0;
                            fallback = Some(fallback.map_or(rounded, |m| m.max(rounded)));
                        }
                    }
                    if result.is_none() {
                        result = fallback;
                    }
                }
            }
            UnmapViewOfFile(view);
            CloseHandle(h);
            result
        }
    }

    pub fn list_running_processes() -> Vec<(String, u32, Option<f32>)> {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return Vec::new();
            }
            let mut out = Vec::with_capacity(256);
            let mut entry: PROCESSENTRY32W = zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                    out.push((name, entry.th32ProcessID, None));
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            out
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NvmlUtilization {
        gpu: u32,
        memory: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NvmlMemory {
        total: u64,
        free: u64,
        used: u64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NvmlProcessInfo {
        pid: u32,
        used_gpu_memory: u64,
        gpu_instance_id: u32,
        compute_instance_id: u32,
    }

    type FnNvmlInit = unsafe extern "C" fn() -> u32;
    type FnNvmlShutdown = unsafe extern "C" fn() -> u32;
    type FnNvmlDeviceGetCount = unsafe extern "C" fn(*mut u32) -> u32;
    type FnNvmlDeviceGetHandleByIndex = unsafe extern "C" fn(u32, *mut *mut c_void) -> u32;
    type FnNvmlDeviceGetName = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> u32;
    type FnNvmlDeviceGetUtilization = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> u32;
    type FnNvmlDeviceGetMemory = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> u32;
    type FnNvmlDeviceGetTemp = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32;
    type FnNvmlDeviceGetPower = unsafe extern "C" fn(*mut c_void, *mut u32) -> u32;
    type FnNvmlDeviceGetComputeProcs =
        unsafe extern "C" fn(*mut c_void, *mut u32, *mut NvmlProcessInfo) -> u32;

    struct CachedNvmlDevice {
        index: usize,
        handle: *mut c_void,
        name: String,
        short_name: String,
        max_sane_w: f32,
        last_good_w: std::cell::Cell<Option<f32>>,
    }

    pub struct GpuBackend {
        module: *mut c_void,
        shutdown: FnNvmlShutdown,
        get_util: FnNvmlDeviceGetUtilization,
        get_mem: FnNvmlDeviceGetMemory,
        get_temp: FnNvmlDeviceGetTemp,
        get_power: Option<FnNvmlDeviceGetPower>,
        get_compute_procs: Option<FnNvmlDeviceGetComputeProcs>,
        devices: Vec<CachedNvmlDevice>,
    }

    unsafe impl Send for GpuBackend {}

    unsafe fn load_sym<T>(module: *mut c_void, name_nul: &[u8]) -> Option<T> {
        let ptr = GetProcAddress(module, name_nul.as_ptr());
        if ptr.is_null() {
            None
        } else {
            Some(std::mem::transmute_copy(&ptr))
        }
    }

    impl GpuBackend {
        pub fn try_init() -> Option<Self> {
            unsafe {
                let candidates = [
                    "nvml.dll\0",
                    r"C:\Windows\System32\nvml.dll\0",
                    r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll\0",
                ];
                let mut module: *mut c_void = std::ptr::null_mut();
                for cand in candidates {
                    let wide: Vec<u16> = cand.encode_utf16().collect();
                    module = LoadLibraryW(wide.as_ptr());
                    if !module.is_null() {
                        break;
                    }
                }
                if module.is_null() {
                    return None;
                }
                let init_fn: FnNvmlInit = load_sym(module, b"nvmlInit_v2\0")
                    .or_else(|| load_sym(module, b"nvmlInit\0"))?;
                let shutdown: FnNvmlShutdown = load_sym(module, b"nvmlShutdown\0")?;
                let get_count: FnNvmlDeviceGetCount =
                    load_sym(module, b"nvmlDeviceGetCount_v2\0")
                        .or_else(|| load_sym(module, b"nvmlDeviceGetCount\0"))?;
                let get_handle: FnNvmlDeviceGetHandleByIndex =
                    load_sym(module, b"nvmlDeviceGetHandleByIndex_v2\0")
                        .or_else(|| load_sym(module, b"nvmlDeviceGetHandleByIndex\0"))?;
                let get_name: FnNvmlDeviceGetName = load_sym(module, b"nvmlDeviceGetName\0")?;
                let get_util: FnNvmlDeviceGetUtilization =
                    load_sym(module, b"nvmlDeviceGetUtilizationRates\0")?;
                let get_mem: FnNvmlDeviceGetMemory =
                    load_sym(module, b"nvmlDeviceGetMemoryInfo\0")?;
                let get_temp: FnNvmlDeviceGetTemp =
                    load_sym(module, b"nvmlDeviceGetTemperature\0")?;
                let get_power: Option<FnNvmlDeviceGetPower> =
                    load_sym(module, b"nvmlDeviceGetPowerUsage\0");
                let get_power_limit: Option<FnNvmlDeviceGetPower> =
                    load_sym(module, b"nvmlDeviceGetEnforcedPowerLimit\0")
                        .or_else(|| load_sym(module, b"nvmlDeviceGetPowerManagementLimit\0"));
                let get_compute_procs: Option<FnNvmlDeviceGetComputeProcs> =
                    load_sym(module, b"nvmlDeviceGetComputeRunningProcesses_v3\0")
                        .or_else(|| load_sym(module, b"nvmlDeviceGetComputeRunningProcesses_v2\0"));

                if init_fn() != 0 {
                    FreeLibrary(module);
                    return None;
                }
                let mut count = 0u32;
                if get_count(&mut count) != 0 || count == 0 {
                    shutdown();
                    FreeLibrary(module);
                    return None;
                }
                let mut devices = Vec::with_capacity(count as usize);
                for i in 0..count {
                    let mut handle: *mut c_void = std::ptr::null_mut();
                    if get_handle(i, &mut handle) != 0 || handle.is_null() {
                        continue;
                    }
                    let mut name_buf = [0u8; 96];
                    let name =
                        if get_name(handle, name_buf.as_mut_ptr(), name_buf.len() as u32) == 0 {
                            let end = name_buf
                                .iter()
                                .position(|&b| b == 0)
                                .unwrap_or(name_buf.len());
                            String::from_utf8_lossy(&name_buf[..end]).trim().to_string()
                        } else {
                            format!("NVIDIA GPU {i}")
                        };
                    let mut max_sane_w = 1600.0_f32;
                    if let Some(lim_fn) = get_power_limit {
                        let mut lim_mw = 0u32;
                        if lim_fn(handle, &mut lim_mw) == 0 && (10_000..=1_500_000).contains(&lim_mw) {
                            max_sane_w = ((lim_mw as f32 / 1000.0) * 1.6).clamp(200.0, 2000.0);
                        }
                    }
                    devices.push(CachedNvmlDevice {
                        index: i as usize,
                        handle,
                        short_name: shorten_gpu_name(&name),
                        name,
                        max_sane_w,
                        last_good_w: std::cell::Cell::new(None),
                    });
                }
                if devices.is_empty() {
                    shutdown();
                    FreeLibrary(module);
                    return None;
                }
                Some(Self {
                    module,
                    shutdown,
                    get_util,
                    get_mem,
                    get_temp,
                    get_power,
                    get_compute_procs,
                    devices,
                })
            }
        }

        pub fn poll_gpus(
            &self,
            pid_names: &HashMap<u32, String>,
            _cpu_brand: &str,
            system_ram: &RamInfo,
        ) -> Vec<GpuCard> {
            let mut out = Vec::with_capacity(self.devices.len());
            unsafe {
                for dev in &self.devices {
                    let mut util = NvmlUtilization::default();
                    let util_pct = if (self.get_util)(dev.handle, &mut util) == 0 {
                        (util.gpu as f32).clamp(0.0, 100.0)
                    } else {
                        0.0
                    };
                    let mut mem = NvmlMemory::default();
                    let mem_ok = (self.get_mem)(dev.handle, &mut mem) == 0 && mem.total > 0;
                    let unified = !mem_ok || is_unified_gpu_name(&dev.name);
                    let (vram_used_gb, vram_total_gb, vram_pct, memory_label) = if mem_ok {
                        let gb = 1024.0 * 1024.0 * 1024.0;
                        let used = mem.used as f64 / gb;
                        let tot = mem.total as f64 / gb;
                        let pct = (mem.used as f64 / mem.total as f64 * 100.0).clamp(0.0, 100.0);
                        (
                            ((used * 100.0).round() / 100.0) as f32,
                            ((tot * 10.0).round() / 10.0) as f32,
                            ((pct * 10.0).round() / 10.0) as f32,
                            if unified { "UNIFIED".into() } else { "VRAM".into() },
                        )
                    } else if system_ram.total_gb > 0.0 {
                        (
                            system_ram.used_gb,
                            system_ram.total_gb,
                            system_ram.pct,
                            "UNIFIED".into(),
                        )
                    } else {
                        (0.0, 0.0, 0.0, "VRAM".into())
                    };
                    let mut temp = 0u32;
                    let temp_c = if (self.get_temp)(dev.handle, 0, &mut temp) == 0 && temp < 140 {
                        Some(temp as i32)
                    } else {
                        None
                    };
                    let power_w = self.get_power.and_then(|f| {
                        let mut mw = 0u32;
                        if f(dev.handle, &mut mw) == 0 {
                            let w = ((mw as f32 / 1000.0) * 10.0).round() / 10.0;
                            if w.is_finite() && (0.0..=dev.max_sane_w).contains(&w) {
                                dev.last_good_w.set(Some(w));
                                return Some(w);
                            }
                        }
                        dev.last_good_w.get()
                    });
                    let mut compute_apps = Vec::new();
                    if let Some(f) = self.get_compute_procs {
                        let mut buf = [NvmlProcessInfo::default(); 32];
                        let mut cnt = buf.len() as u32;
                        let rc = f(dev.handle, &mut cnt, buf.as_mut_ptr());
                        if rc == 0 || rc == 7 {
                            let n = (cnt as usize).min(buf.len());
                            for info in &buf[..n] {
                                let app = pid_names
                                    .get(&info.pid)
                                    .cloned()
                                    .unwrap_or_else(|| format!("PID {}", info.pid));
                                if !compute_apps.contains(&app) {
                                    compute_apps.push(app);
                                }
                            }
                        }
                    }
                    out.push(GpuCard {
                        index: dev.index,
                        name: dev.name.clone(),
                        short_name: dev.short_name.clone(),
                        util_pct,
                        vram_used_gb,
                        vram_total_gb,
                        vram_pct,
                        temp_c,
                        power_w,
                        state: "FREE".to_string(),
                        claimed_by_pid: 0,
                        compute_apps,
                        unified_memory: unified,
                        backend: "NVML".to_string(),
                        memory_label,
                    });
                }
            }
            out
        }
    }

    impl Drop for GpuBackend {
        fn drop(&mut self) {
            unsafe {
                (self.shutdown)();
                if !self.module.is_null() {
                    FreeLibrary(self.module);
                }
            }
        }
    }
}

// ============================================================================
// MACOS NATIVE BACKEND (Apple Silicon M1-M5+ Unified Memory & Intel)
// ============================================================================
#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::env;
    use std::process;

    pub fn detect_host_identity() -> HostIdentity {
        let hostname = {
            let r = run_cmd("scutil", &["--get", "ComputerName"], None, Duration::from_secs(2), None);
            if r.code == 0 && !r.stdout.trim().is_empty() {
                r.stdout.trim().to_string()
            } else {
                let h = run_cmd("hostname", &["-s"], None, Duration::from_secs(2), None);
                if h.code == 0 && !h.stdout.trim().is_empty() {
                    h.stdout.trim().to_string()
                } else {
                    env::var("HOSTNAME").unwrap_or_else(|_| "MAC-NODE".to_string())
                }
            }
        };
        let cpu_model = {
            let r = run_cmd("sysctl", &["-n", "machdep.cpu.brand_string"], None, Duration::from_secs(2), None);
            if r.code == 0 && !r.stdout.trim().is_empty() {
                r.stdout.trim().to_string()
            } else {
                "Apple Silicon".to_string()
            }
        };
        let logical_cores = run_cmd("sysctl", &["-n", "hw.ncpu"], None, Duration::from_secs(2), None)
            .stdout
            .trim()
            .parse::<u32>()
            .unwrap_or_else(|_| {
                std::thread::available_parallelism()
                    .map(|p| p.get() as u32)
                    .unwrap_or(1)
            });
        let is_apple_silicon =
            cfg!(target_arch = "aarch64") || cpu_model.to_ascii_lowercase().contains("apple");
        let os_label = if is_apple_silicon {
            "MACOS · APPLE SILICON".to_string()
        } else {
            format!("MACOS · {}", std::env::consts::ARCH.to_ascii_uppercase())
        };
        let default_role = if is_apple_silicon {
            "APPLE SILICON · UNIFIED LOCAL".to_string()
        } else {
            "MAC WORKSTATION · LOCAL".to_string()
        };
        HostIdentity {
            hostname,
            os_label,
            cpu_model,
            logical_cores,
            is_unified_memory: is_apple_silicon,
            default_role,
        }
    }

    pub struct CpuTracker;
    impl CpuTracker {
        pub fn new() -> Self {
            Self
        }
        pub fn sample_cpu_and_self(&mut self) -> (f32, SelfUsage) {
            let top = run_cmd("top", &["-l", "1", "-n", "0", "-s", "0"], None, Duration::from_secs(3), None);
            let mut cpu_pct = 0.0f32;
            for line in top.stdout.lines() {
                if line.starts_with("CPU usage:") {
                    // CPU usage: 6.12% user, 4.35% sys, 89.52% idle
                    let mut user = 0.0f32;
                    let mut sys = 0.0f32;
                    let mut idle: Option<f32> = None;
                    for seg in line.trim_start_matches("CPU usage:").split(',') {
                        let t = seg.trim();
                        if let Some(v) = t.split('%').next().and_then(|n| n.trim().parse::<f32>().ok()) {
                            if t.contains("user") {
                                user = v;
                            } else if t.contains("sys") {
                                sys = v;
                            } else if t.contains("idle") {
                                idle = Some(v);
                            }
                        }
                    }
                    cpu_pct = idle
                        .map(|id| (100.0 - id).clamp(0.0, 100.0))
                        .unwrap_or_else(|| (user + sys).clamp(0.0, 100.0));
                    break;
                }
            }
            let pid = process::id().to_string();
            let ps = run_cmd("ps", &["-o", "rss=,pcpu=", "-p", &pid], None, Duration::from_secs(2), None);
            let mut ram_mb = 0.0f32;
            let mut self_cpu = 0.0f32;
            let parts: Vec<&str> = ps.stdout.split_whitespace().collect();
            if parts.len() >= 2 {
                ram_mb = parts[0].parse::<f32>().unwrap_or(0.0) / 1024.0;
                self_cpu = parts[1].parse::<f32>().unwrap_or(0.0);
            }
            (
                (cpu_pct * 10.0).round() / 10.0,
                SelfUsage {
                    ram_mb: (ram_mb * 10.0).round() / 10.0,
                    cpu_pct: (self_cpu * 10.0).round() / 10.0,
                },
            )
        }
    }

    pub fn process_working_set_mb(_pid: u32) -> f32 {
        0.0
    }

    pub fn pid_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        run_cmd("kill", &["-0", &pid.to_string()], None, Duration::from_secs(1), None).code == 0
    }

    pub fn get_memory_info() -> RamInfo {
        let total_bytes = run_cmd("sysctl", &["-n", "hw.memsize"], None, Duration::from_secs(2), None)
            .stdout
            .trim()
            .parse::<u64>()
            .unwrap_or(0);
        let vm = run_cmd("vm_stat", &[], None, Duration::from_secs(2), None);
        parse_macos_vm_stat(&vm.stdout, total_bytes)
    }

    pub fn get_disks_info(mounts: &[String], warn_gb: f64, crit_gb: f64) -> Vec<DiskInfo> {
        let targets: Vec<String> = if mounts.is_empty() {
            vec!["/".to_string()]
        } else {
            mounts.to_vec()
        };
        let mut out = Vec::new();
        for mnt in targets {
            let trimmed = mnt.trim();
            if trimmed.is_empty() {
                continue;
            }
            let df = run_cmd("df", &["-Pk", trimmed], None, Duration::from_secs(2), None);
            if df.code != 0 {
                continue;
            }
            if let Some(line) = df.stdout.lines().nth(1) {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 5 {
                    let tot_k = parts[1].parse::<f64>().unwrap_or(0.0);
                    let avail_k = parts[3].parse::<f64>().unwrap_or(0.0);
                    if tot_k > 0.0 {
                        let total_gb = tot_k / (1024.0 * 1024.0);
                        let free_gb = avail_k / (1024.0 * 1024.0);
                        let used_pct = ((1.0 - free_gb / total_gb) * 100.0).clamp(0.0, 100.0);
                        let level = if free_gb < crit_gb {
                            "crit"
                        } else if free_gb < warn_gb {
                            "warn"
                        } else {
                            "ok"
                        };
                        let label = if trimmed == "/" {
                            "MACINTOSH HD".to_string()
                        } else {
                            trimmed.to_string()
                        };
                        out.push(DiskInfo {
                            drive: label,
                            free_gb: ((free_gb * 10.0).round() / 10.0) as f32,
                            total_gb: ((total_gb * 10.0).round() / 10.0) as f32,
                            used_pct: ((used_pct * 10.0).round() / 10.0) as f32,
                            level: level.to_string(),
                        });
                    }
                }
            }
        }
        out
    }

    pub fn read_cpu_temp_c() -> Option<f32> {
        None
    }

    pub fn list_running_processes() -> Vec<(String, u32, Option<f32>)> {
        let ps = run_cmd("ps", &["-axo", "pid=,rss=,comm="], None, Duration::from_secs(3), None);
        let mut out = Vec::new();
        for line in ps.stdout.lines() {
            let s = line.trim();
            if s.is_empty() {
                continue;
            }
            let mut it = s.splitn(3, char::is_whitespace);
            let Some(pid_s) = it.next() else { continue };
            let rest = s[pid_s.len()..].trim_start();
            let Some((rss_s, comm)) = rest.split_once(char::is_whitespace) else {
                continue;
            };
            let Ok(pid) = pid_s.trim().parse::<u32>() else {
                continue;
            };
            let rss_kb = rss_s.trim().parse::<f32>().unwrap_or(0.0);
            let name = std::path::Path::new(comm.trim())
                .file_name()
                .and_then(|x| x.to_str())
                .unwrap_or(comm.trim())
                .to_string();
            out.push((name, pid, Some(((rss_kb / 1024.0) * 10.0).round() / 10.0)));
        }
        out
    }

    pub struct GpuBackend;
    impl GpuBackend {
        pub fn try_init() -> Option<Self> {
            Some(Self)
        }
        pub fn poll_gpus(
            &self,
            _pid_names: &HashMap<u32, String>,
            cpu_brand: &str,
            system_ram: &RamInfo,
        ) -> Vec<GpuCard> {
            let io = run_cmd(
                "ioreg",
                &["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"],
                None,
                Duration::from_secs(3),
                None,
            );
            if io.code == 0 {
                let cards = parse_macos_ioreg_gpu(&io.stdout, cpu_brand, system_ram);
                if !cards.is_empty() {
                    return cards;
                }
            }
            poll_cli_gpus_fallback(system_ram)
        }
    }
}

// ============================================================================
// LINUX NATIVE BACKEND (x86_64 & ARM64 — DGX Spark/GB10 128 GB, H100/RTX, ROCm)
// ============================================================================
#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::env;
    use std::fs;
    use std::path::Path;

    pub fn detect_host_identity() -> HostIdentity {
        let hostname = fs::read_to_string("/etc/hostname")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| env::var("HOSTNAME").ok().filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| "LINUX-NODE".to_string());

        let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let mut model = String::new();
        let mut cores = 0u32;
        for line in cpuinfo.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let kt = k.trim();
                let vt = v.trim();
                if kt == "processor" {
                    cores += 1;
                } else if model.is_empty()
                    && (kt == "model name" || kt == "Model" || kt == "Hardware")
                    && !vt.is_empty()
                {
                    model = vt.to_string();
                }
            }
        }
        if cores == 0 {
            cores = std::thread::available_parallelism()
                .map(|p| p.get() as u32)
                .unwrap_or(1);
        }
        if model.is_empty() {
            model = format!("{} {cores}-Core CPU", std::env::consts::ARCH.to_uppercase());
        }
        let arch = std::env::consts::ARCH.to_ascii_uppercase();
        let low = model.to_ascii_lowercase();
        let is_unified = low.contains("grace")
            || low.contains("gb10")
            || low.contains("tegra")
            || low.contains("jetson")
            || low.contains("ryzen ai max");
        let default_role = if is_unified {
            "LINUX AI UNIFIED · LOCAL".to_string()
        } else {
            format!("LINUX {arch} · LOCAL")
        };
        HostIdentity {
            hostname,
            os_label: format!("LINUX · {arch}"),
            cpu_model: model,
            logical_cores: cores,
            is_unified_memory: is_unified,
            default_role,
        }
    }

    pub struct CpuTracker {
        prev_sys: Option<(u64, u64)>,
        prev_proc: Option<(u64, u64)>,
    }

    fn read_proc_stat_totals() -> Option<(u64, u64)> {
        let txt = fs::read_to_string("/proc/stat").ok()?;
        let first = txt.lines().next()?;
        let vals: Vec<u64> = first
            .split_whitespace()
            .skip(1)
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if vals.len() < 4 {
            return None;
        }
        let idle = vals[3].saturating_add(*vals.get(4).unwrap_or(&0));
        let total: u64 = vals.iter().sum();
        Some((idle, total))
    }

    fn read_self_proc_jiffies() -> Option<u64> {
        let txt = fs::read_to_string("/proc/self/stat").ok()?;
        let rparen = txt.rfind(')')?;
        let fields: Vec<&str> = txt[rparen + 2..].split_whitespace().collect();
        let utime = fields.get(11)?.parse::<u64>().ok()?;
        let stime = fields.get(12)?.parse::<u64>().ok()?;
        Some(utime.saturating_add(stime))
    }

    fn read_self_rss_mb() -> f32 {
        let Ok(txt) = fs::read_to_string("/proc/self/status") else {
            return 0.0;
        };
        for line in txt.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse::<f32>().ok()) {
                    return kb / 1024.0;
                }
            }
        }
        0.0
    }

    impl CpuTracker {
        pub fn new() -> Self {
            let mut s = Self {
                prev_sys: None,
                prev_proc: None,
            };
            let _ = s.sample_cpu_and_self();
            s
        }
        pub fn sample_cpu_and_self(&mut self) -> (f32, SelfUsage) {
            let cur = read_proc_stat_totals();
            let sys_pct = match (self.prev_sys, cur) {
                (Some((pi, pt)), Some((ci, ct))) => {
                    let dt = ct.saturating_sub(pt);
                    let di = ci.saturating_sub(pi);
                    if dt > 0 {
                        ((dt.saturating_sub(di) as f64 / dt as f64) * 100.0).clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    }
                }
                _ => 0.0,
            };
            if cur.is_some() {
                self.prev_sys = cur;
            }
            let cur_p = read_self_proc_jiffies();
            let self_cpu = match (self.prev_proc, cur_p, cur) {
                (Some((pp, pt)), Some(cp), Some((_, ct))) => {
                    let dt = ct.saturating_sub(pt);
                    let dp = cp.saturating_sub(pp);
                    if dt > 0 {
                        ((dp as f64 / dt as f64) * 100.0).clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    }
                }
                _ => 0.0,
            };
            if let (Some(cp), Some((_, ct))) = (cur_p, cur) {
                self.prev_proc = Some((cp, ct));
            }
            let ram_mb = read_self_rss_mb();
            (
                (sys_pct * 10.0).round() / 10.0,
                SelfUsage {
                    ram_mb: (ram_mb * 10.0).round() / 10.0,
                    cpu_pct: (self_cpu * 10.0).round() / 10.0,
                },
            )
        }
    }

    pub fn process_working_set_mb(_pid: u32) -> f32 {
        0.0
    }

    pub fn pid_alive(pid: u32) -> bool {
        pid > 0 && Path::new(&format!("/proc/{pid}")).exists()
    }

    pub fn get_memory_info() -> RamInfo {
        let txt = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        parse_linux_meminfo(&txt)
    }

    pub fn get_disks_info(mounts: &[String], warn_gb: f64, crit_gb: f64) -> Vec<DiskInfo> {
        let mut targets: Vec<String> = mounts
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if targets.is_empty() {
            targets.push("/".to_string());
        }
        let mut out = Vec::new();
        for mnt in targets {
            let df = run_cmd("df", &["-Pk", &mnt], None, Duration::from_secs(2), None);
            if df.code != 0 {
                continue;
            }
            if let Some(line) = df.stdout.lines().nth(1) {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 5 {
                    let tot_k = parts[1].parse::<f64>().unwrap_or(0.0);
                    let avail_k = parts[3].parse::<f64>().unwrap_or(0.0);
                    if tot_k > 0.0 {
                        let total_gb = tot_k / (1024.0 * 1024.0);
                        let free_gb = avail_k / (1024.0 * 1024.0);
                        let used_pct = ((1.0 - free_gb / total_gb) * 100.0).clamp(0.0, 100.0);
                        let level = if free_gb < crit_gb {
                            "crit"
                        } else if free_gb < warn_gb {
                            "warn"
                        } else {
                            "ok"
                        };
                        out.push(DiskInfo {
                            drive: mnt,
                            free_gb: ((free_gb * 10.0).round() / 10.0) as f32,
                            total_gb: ((total_gb * 10.0).round() / 10.0) as f32,
                            used_pct: ((used_pct * 10.0).round() / 10.0) as f32,
                            level: level.to_string(),
                        });
                    }
                }
            }
        }
        out
    }

    pub fn read_cpu_temp_c() -> Option<f32> {
        if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
            let mut preferred: Option<f32> = None;
            for entry in entries.flatten() {
                let dir = entry.path();
                let name = fs::read_to_string(dir.join("name"))
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "k10temp" | "coretemp" | "zenpower" | "cpu_thermal" | "soc_thermal" | "acpitz"
                ) {
                    if let Ok(raw) = fs::read_to_string(dir.join("temp1_input")) {
                        if let Ok(mc) = raw.trim().parse::<f32>() {
                            let c = if mc > 1000.0 { mc / 1000.0 } else { mc };
                            if (5.0..=125.0).contains(&c) {
                                let r = (c * 10.0).round() / 10.0;
                                preferred = Some(preferred.map_or(r, |m| m.max(r)));
                            }
                        }
                    }
                }
            }
            if preferred.is_some() {
                return preferred;
            }
        }
        if let Ok(entries) = fs::read_dir("/sys/class/thermal") {
            let mut max_c: Option<f32> = None;
            for entry in entries.flatten() {
                let dir = entry.path();
                if let Ok(raw) = fs::read_to_string(dir.join("temp")) {
                    if let Ok(mc) = raw.trim().parse::<f32>() {
                        let c = if mc > 1000.0 { mc / 1000.0 } else { mc };
                        if (5.0..=125.0).contains(&c) {
                            let r = (c * 10.0).round() / 10.0;
                            max_c = Some(max_c.map_or(r, |m| m.max(r)));
                        }
                    }
                }
            }
            return max_c;
        }
        None
    }

    pub fn list_running_processes() -> Vec<(String, u32, Option<f32>)> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir("/proc") else {
            return out;
        };
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid_s) = fname.to_str() else { continue };
            let Ok(pid) = pid_s.parse::<u32>() else { continue };
            let dir = entry.path();
            let Ok(comm) = fs::read_to_string(dir.join("comm")) else {
                continue;
            };
            let name = comm.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let mem_mb = fs::read_to_string(dir.join("statm"))
                .ok()
                .and_then(|s| s.split_whitespace().nth(1)?.parse::<f64>().ok())
                .map(|pages| ((pages * 4096.0 / (1024.0 * 1024.0)) * 10.0).round() as f32 / 10.0);
            out.push((name, pid, mem_mb));
        }
        out
    }

    pub struct GpuBackend;
    impl GpuBackend {
        pub fn try_init() -> Option<Self> {
            Some(Self)
        }
        pub fn poll_gpus(
            &self,
            _pid_names: &HashMap<u32, String>,
            _cpu_brand: &str,
            system_ram: &RamInfo,
        ) -> Vec<GpuCard> {
            let cli = poll_cli_gpus_fallback(system_ram);
            if !cli.is_empty() {
                return cli;
            }
            // Fallback: Linux DRM sysfs (works on AMD Strix Halo / Radeon APUs / Intel Xe)
            let mut drm_cards = Vec::new();
            if let Ok(entries) = fs::read_dir("/sys/class/drm") {
                let mut cards: Vec<_> = entries
                    .flatten()
                    .filter(|e| {
                        let s = e.file_name().to_string_lossy().to_string();
                        s.starts_with("card") && s[4..].chars().all(|c| c.is_ascii_digit())
                    })
                    .collect();
                cards.sort_by_key(|e| e.file_name());
                for (idx, entry) in cards.into_iter().enumerate() {
                    let dev = entry.path().join("device");
                    let busy_path = dev.join("gpu_busy_percent");
                    let Ok(busy_raw) = fs::read_to_string(&busy_path) else {
                        continue;
                    };
                    let util = busy_raw.trim().parse::<f32>().unwrap_or(0.0).clamp(0.0, 100.0);
                    let used_b = fs::read_to_string(dev.join("mem_info_vram_used"))
                        .ok()
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let tot_b = fs::read_to_string(dev.join("mem_info_vram_total"))
                        .ok()
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let gb = 1024.0 * 1024.0 * 1024.0;
                    let unified = tot_b == 0.0;
                    let (vram_used_gb, vram_total_gb, vram_pct) = if tot_b > 0.0 {
                        (
                            ((used_b / gb) * 100.0).round() as f32 / 100.0,
                            ((tot_b / gb) * 10.0).round() as f32 / 10.0,
                            ((used_b / tot_b * 100.0) * 10.0).round() as f32 / 10.0,
                        )
                    } else {
                        (system_ram.used_gb, system_ram.total_gb, system_ram.pct)
                    };
                    drm_cards.push(GpuCard {
                        index: idx,
                        name: format!("DRM GPU {idx}"),
                        short_name: format!("DRM GPU {idx}"),
                        util_pct: util,
                        vram_used_gb,
                        vram_total_gb,
                        vram_pct,
                        temp_c: None,
                        power_w: None,
                        state: if util >= 30.0 { "BUSY".into() } else { "FREE".into() },
                        claimed_by_pid: 0,
                        compute_apps: Vec::new(),
                        unified_memory: unified,
                        backend: "DRM".into(),
                        memory_label: if unified { "UNIFIED".into() } else { "VRAM".into() },
                    });
                }
            }
            drm_cards
        }
    }
}

pub use imp::{
    detect_host_identity, get_disks_info, get_memory_info, list_running_processes, pid_alive,
    process_working_set_mb, read_cpu_temp_c, CpuTracker, GpuBackend,
};
