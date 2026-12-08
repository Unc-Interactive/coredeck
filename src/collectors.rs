use crate::model::*;
use crate::platform::{self, CpuTracker, GpuBackend, HostIdentity};
use crate::util::*;
use serde_json::Value;
use std::collections::{hash_map::DefaultHasher, HashMap, HashSet};
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpStream};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

// ============================================================================
// 1. LOCAL COMPUTE NODE COLLECTOR (WINDOWS / MACOS / LINUX)
// ============================================================================

fn gpu_claim_pid(card_name: &str, custom_dir: &str) -> u32 {
    if custom_dir.trim().is_empty() {
        return 0;
    }
    let dir = PathBuf::from(custom_dir.trim());
    let safe: String = card_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let p = dir.join(format!("{safe}.claim"));
    let Some(txt) = read_text_utf8_bom(&p) else {
        return 0;
    };
    let Some(tok) = txt.split_whitespace().next() else {
        return 0;
    };
    let Ok(pid) = tok.parse::<u32>() else {
        return 0;
    };
    if platform::pid_alive(pid) {
        pid
    } else {
        0
    }
}

pub fn collect_local_node(
    cfg: &Config,
    tracker: &mut CpuTracker,
    gpu_backend: Option<&GpuBackend>,
    identity: &HostIdentity,
) -> LocalNodeSnapshot {
    let (cpu_pct, self_usage) = tracker.sample_cpu_and_self();
    let cpu_temp_c = platform::read_cpu_temp_c();
    let ram = platform::get_memory_info();
    let disks = platform::get_disks_info(&cfg.local_node.disks, cfg.disk_warn_gb, cfg.disk_crit_gb);

    let all_procs = platform::list_running_processes();
    let mut pid_names: HashMap<u32, String> = HashMap::with_capacity(all_procs.len());
    let targets: HashSet<String> = cfg
        .local_node
        .heavy_processes
        .iter()
        .map(|n| n.trim().to_ascii_lowercase().trim_end_matches(".exe").to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut grouped: HashMap<String, ProcGroup> = HashMap::new();
    for (exe, pid, pre_mb) in &all_procs {
        let clean_name = exe
            .trim_end_matches(".exe")
            .trim_end_matches(".EXE")
            .to_string();
        pid_names.insert(*pid, clean_name.clone());
        let stem = clean_name.to_ascii_lowercase();
        if !targets.contains(&stem) {
            continue;
        }
        let mb = pre_mb.unwrap_or_else(|| platform::process_working_set_mb(*pid));
        let entry = grouped.entry(stem).or_insert_with(|| ProcGroup {
            name: clean_name,
            count: 0,
            mem_mb: 0.0,
        });
        entry.count += 1;
        entry.mem_mb = ((entry.mem_mb + mb) * 10.0).round() / 10.0;
    }
    let mut processes: Vec<ProcGroup> = grouped.into_values().collect();
    processes.sort_by(|a, b| {
        b.mem_mb
            .partial_cmp(&a.mem_mb)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut gpus = if let Some(backend) = gpu_backend {
        backend.poll_gpus(&pid_names, &identity.cpu_model, &ram)
    } else {
        platform::poll_cli_gpus_fallback(&ram)
    };

    for card in &mut gpus {
        card.claimed_by_pid = gpu_claim_pid(&card.name, &cfg.local_node.gpu_claim_dir);
        card.state = if card.claimed_by_pid > 0 {
            "CLAIMED".into()
        } else if !card.compute_apps.is_empty() || card.util_pct >= 30.0 {
            "BUSY".into()
        } else {
            "FREE".into()
        };
    }

    let is_unified_memory =
        identity.is_unified_memory || gpus.iter().any(|g| g.unified_memory);
    let memory_label = if is_unified_memory {
        "UNIFIED MEMORY POOL".to_string()
    } else {
        "SYSTEM MEMORY".to_string()
    };

    let auto_role = if !cfg.local_node.role_label.trim().is_empty() {
        cfg.local_node.role_label.trim().to_uppercase()
    } else if is_unified_memory {
        if identity.cpu_model.to_ascii_lowercase().contains("apple") {
            format!("APPLE SILICON · {} UNIFIED", format_gb(ram.total_gb))
        } else {
            format!("UNIFIED AI RIG · {}", format_gb(ram.total_gb))
        }
    } else if gpus.len() >= 4 {
        format!("{}-GPU AI NODE · LOCAL", gpus.len())
    } else if gpus.len() >= 2 {
        "MULTI-GPU WORKSTATION · LOCAL".to_string()
    } else if ram.total_gb >= 96.0 || gpus.iter().any(|g| g.vram_total_gb >= 48.0) {
        "AI WORKSTATION · LOCAL".to_string()
    } else {
        identity.default_role.clone()
    };

    let port = cfg.local_node.service_port;
    let service_online = if port > 0 {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
    } else {
        false
    };

    let display_name = if cfg.local_node.name.trim().is_empty() {
        identity.hostname.to_uppercase()
    } else {
        cfg.local_node.name.trim().to_uppercase()
    };

    LocalNodeSnapshot {
        name: display_name,
        role_label: auto_role,
        os_label: identity.os_label.clone(),
        cpu_model: identity.cpu_model.clone(),
        logical_cores: identity.logical_cores,
        cpu_pct,
        cpu_temp_c,
        ram,
        is_unified_memory,
        memory_label,
        disks,
        gpus,
        processes,
        service_online,
        service_port: port,
        service_label: if cfg.local_node.service_label.trim().is_empty() {
            "API".into()
        } else {
            cfg.local_node.service_label.trim().to_uppercase()
        },
        self_usage,
        updated_ts: now_formatted(&cfg.timezone, true),
    }
}

// ============================================================================
// 2. MULTI-OS ZERO-DEPENDENCY REMOTE SSH STREAM COLLECTORS (WIN / LINUX / MAC)
// ============================================================================

const REMOTE_STREAM_WINDOWS_PS: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class CDRemote {
    [StructLayout(LayoutKind.Sequential)] public struct FT { public uint lo; public uint hi; }
    [StructLayout(LayoutKind.Sequential)] public struct MSX {
        public uint len; public uint load;
        public ulong totP, avP, totPf, avPf, totV, avV, avEx;
    }
    [StructLayout(LayoutKind.Sequential)] public struct NUtil { public uint gpu; public uint mem; }
    [StructLayout(LayoutKind.Sequential)] public struct NMem { public ulong tot; public ulong free; public ulong used; }

    [DllImport("kernel32.dll")] static extern bool GetSystemTimes(out FT i, out FT k, out FT u);
    [DllImport("kernel32.dll")] static extern bool GlobalMemoryStatusEx(ref MSX m);
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlInit_v2();
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlDeviceGetCount_v2(out uint count);
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlDeviceGetHandleByIndex_v2(uint idx, out IntPtr dev);
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlDeviceGetName(IntPtr dev, StringBuilder name, uint len);
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlDeviceGetUtilizationRates(IntPtr dev, out NUtil u);
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlDeviceGetMemoryInfo(IntPtr dev, out NMem m);
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlDeviceGetTemperature(IntPtr dev, uint sensor, out uint t);
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlDeviceGetPowerUsage(IntPtr dev, out uint mw);
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlDeviceGetEnforcedPowerLimit(IntPtr dev, out uint mw);
    [DllImport("nvml.dll", CallingConvention=CallingConvention.Cdecl)] static extern uint nvmlDeviceGetPowerManagementLimit(IntPtr dev, out uint mw);

    static ulong pi, pk, pu; static bool hasPrev;
    static List<IntPtr> gpuDevs = new List<IntPtr>();
    static List<string> gpuNames = new List<string>();
    static List<double> gpuMaxSaneW = new List<double>();
    static List<double?> gpuLastGoodW = new List<double?>();
    static bool nvmlTried;

    static ulong U(FT f) { return ((ulong)f.hi << 32) | f.lo; }

    public static double CpuPct() {
        FT i, k, u;
        if (!GetSystemTimes(out i, out k, out u)) return 0.0;
        ulong ci = U(i), ck = U(k), cu = U(u);
        double pct = 0.0;
        if (hasPrev) {
            ulong di = ci - pi, dt = (ck - pk) + (cu - pu);
            if (dt > 0) pct = Math.Max(0.0, Math.Min(100.0, ((double)(dt - di) / dt) * 100.0));
        }
        pi = ci; pk = ck; pu = cu; hasPrev = true;
        return Math.Round(pct, 1);
    }

    public static double[] RamGb() {
        var m = new MSX { len = (uint)Marshal.SizeOf(typeof(MSX)) };
        if (!GlobalMemoryStatusEx(ref m) || m.totP == 0) return new double[] { 0, 0, 0, 0 };
        double g = 1073741824.0;
        double tot = Math.Round(m.totP / g, 1);
        double free = Math.Round(m.avP / g, 1);
        double used = Math.Round(Math.Max(0.0, tot - free), 1);
        double pct = Math.Round((used / tot) * 100.0, 1);
        return new double[] { used, tot, free, pct };
    }

    public static object[][] GpusFast() {
        if (!nvmlTried) {
            nvmlTried = true;
            try {
                uint cnt = 0;
                if (nvmlInit_v2() == 0 && nvmlDeviceGetCount_v2(out cnt) == 0 && cnt > 0) {
                    for (uint idx = 0; idx < cnt; idx++) {
                        IntPtr dev;
                        if (nvmlDeviceGetHandleByIndex_v2(idx, out dev) == 0 && dev != IntPtr.Zero) {
                            var sb = new StringBuilder(96);
                            string nm = (nvmlDeviceGetName(dev, sb, 96) == 0) ? sb.ToString().Trim() : ("NVIDIA GPU " + idx);
                            gpuDevs.Add(dev);
                            gpuNames.Add(nm);
                            double maxW = 1600.0;
                            uint limMw = 0;
                            if ((nvmlDeviceGetEnforcedPowerLimit(dev, out limMw) == 0 || nvmlDeviceGetPowerManagementLimit(dev, out limMw) == 0) && limMw >= 10000 && limMw <= 1500000) {
                                maxW = Math.Min(2000.0, Math.Max((limMw / 1000.0) * 1.6, 200.0));
                            }
                            gpuMaxSaneW.Add(maxW);
                            gpuLastGoodW.Add(null);
                        }
                    }
                }
            } catch { gpuDevs.Clear(); gpuNames.Clear(); gpuMaxSaneW.Clear(); gpuLastGoodW.Clear(); }
        }
        if (gpuDevs.Count == 0) return null;
        var list = new List<object[]>();
        for (int i = 0; i < gpuDevs.Count; i++) {
            try {
                IntPtr dev = gpuDevs[i];
                NUtil u; NMem m; uint t = 0, mw = 0;
                double util = (nvmlDeviceGetUtilizationRates(dev, out u) == 0) ? (double)u.gpu : 0.0;
                int uMib = 0, tMib = 0;
                if (nvmlDeviceGetMemoryInfo(dev, out m) == 0) {
                    uMib = (int)(m.used / 1048576UL);
                    tMib = (int)(m.tot / 1048576UL);
                }
                object temp = (nvmlDeviceGetTemperature(dev, 0, out t) == 0 && t < 140) ? (object)(int)t : null;
                object watts = gpuLastGoodW[i].HasValue ? (object)gpuLastGoodW[i].Value : null;
                if (nvmlDeviceGetPowerUsage(dev, out mw) == 0) {
                    double w = Math.Round(mw / 1000.0, 1);
                    if (w >= 0.0 && w <= gpuMaxSaneW[i]) {
                        gpuLastGoodW[i] = w;
                        watts = (object)w;
                    }
                }
                list.Add(new object[] { i, gpuNames[i], util, uMib, tMib, temp, watts });
            } catch {}
        }
        return list.ToArray();
    }
}
"@

[void][CDRemote]::CpuPct()
$cpuModel = (Get-ItemProperty -Path 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0' -Name ProcessorNameString).ProcessorNameString
if ($cpuModel) { $cpuModel = ($cpuModel -replace '\s+',' ').Trim() } else { $cpuModel = $env:COMPUTERNAME }
$cores = [Environment]::ProcessorCount
$igName = $null
$vc = @(Get-CimInstance Win32_VideoController | Where-Object { $_.Name -match 'Radeon|AMD|Intel' -and $_.Name -notmatch 'NVIDIA' } | Select-Object -First 1)
if ($vc.Count -gt 0) {
  $igName = (($vc[0].Name -replace '\(TM\)|\(R\)|Graphics','').Trim() -replace '\s+',' ') + ' (APU)'
}
Start-Sleep -Milliseconds 180

$logDir = '__LOGS_DIR__'
$svcPort = __SVC_PORT__
$tickMs = __TICK_MS__
$watchProcs = @(__WATCH_PROCS__)

while ($true) {
  $cpu = [CDRemote]::CpuPct()
  $r = [CDRemote]::RamGb()

  $cpuTemp = $null
  $tz = @(Get-CimInstance Win32_PerfFormattedData_Counters_ThermalZoneInformation)
  foreach ($z in $tz) {
    if ($z.HighPrecisionTemperature -gt 2732) {
      $tc = [math]::Round(($z.HighPrecisionTemperature / 10.0) - 273.15, 1)
      if ($tc -ge 5 -and $tc -le 120 -and ($null -eq $cpuTemp -or $tc -gt $cpuTemp)) { $cpuTemp = $tc }
    } elseif ($z.Temperature -gt 273) {
      $tc = [math]::Round($z.Temperature - 273.15, 1)
      if ($tc -ge 5 -and $tc -le 120 -and ($null -eq $cpuTemp -or $tc -gt $cpuTemp)) { $cpuTemp = $tc }
    }
  }

  $cFree = $null; $cTot = $null
  try {
    $di = [System.IO.DriveInfo]::new('C')
    $cFree = [math]::Round($di.AvailableFreeSpace / 1GB, 1)
    $cTot = [math]::Round($di.TotalSize / 1GB, 1)
  } catch {}

  $gpus = @()
  $gf = [CDRemote]::GpusFast()
  if ($null -ne $gf -and $gf.Count -gt 0) {
    foreach ($g in $gf) {
      $gpus += [ordered]@{
        index = $g[0]
        name = $g[1]
        util_pct = $g[2]
        vram_used_mib = $g[3]
        vram_total_mib = $g[4]
        temp_c = $g[5]
        power_w = $g[6]
        backend = 'NVML'
      }
    }
  } else {
    $smi = @(nvidia-smi --query-gpu=index,name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw --format=csv,noheader,nounits 2>$null)
    foreach ($ln in $smi) {
      if (-not $ln.Trim()) { continue }
      $p = $ln -split ',\s*'
      if ($p.Count -ge 6) {
        $gpus += [ordered]@{
          index = [int]($p[0] -replace '[^\d]','')
          name = $p[1].Trim()
          util_pct = if ($p[2] -match '\d') { [double]($p[2] -replace '[^\d\.]','') } else { 0.0 }
          vram_used_mib = if ($p[3] -match '\d') { [int][double]($p[3] -replace '[^\d\.]','') } else { 0 }
          vram_total_mib = if ($p[4] -match '\d') { [int][double]($p[4] -replace '[^\d\.]','') } else { 0 }
          temp_c = if ($p[5] -match '\d') { [int][double]($p[5] -replace '[^\d\.]','') } else { $null }
          power_w = if ($p.Count -ge 7 -and ($p[6] -match '\d')) { $pw = [math]::Round([double]($p[6] -replace '[^\d\.]',''), 1); if ($pw -ge 0 -and $pw -le 2000) { $pw } else { $null } } else { $null }
          backend = 'NVIDIA-SMI'
        }
      }
    }
  }

  $igpu = $null
  if ($igName) {
    $igTemp = if ($null -ne $cpuTemp) { [int][math]::Round($cpuTemp) } else { $null }
    $igpu = [ordered]@{ name = $igName; temp_c = $igTemp }
  }

  $procs = @()
  foreach ($pn in $watchProcs) {
    if (-not $pn) { continue }
    $hit = @(Get-Process -Name $pn)
    if ($hit.Count -gt 0) {
      $mb = [math]::Round((($hit | Measure-Object WorkingSet64 -Sum).Sum) / 1MB, 1)
      $procs += [ordered]@{ name = $pn; count = $hit.Count; mem_mb = $mb }
    }
  }

  $svcOnline = $false
  if ($svcPort -gt 0) {
    try {
      $tc = New-Object System.Net.Sockets.TcpClient
      $ar = $tc.BeginConnect('127.0.0.1', $svcPort, $null, $null)
      if ($ar.AsyncWaitHandle.WaitOne(250, $false) -and $tc.Connected) { $svcOnline = $true }
      $tc.Close()
    } catch {}
  }

  $jobs = @()
  if ($logDir -and (Test-Path $logDir)) {
    $files = @(Get-ChildItem -LiteralPath $logDir -Filter '*.txt' -File | Sort-Object LastWriteTime -Descending | Select-Object -First 6)
    foreach ($f in $files) {
      $exitFile = $f.FullName + '.exit'
      $isDone = Test-Path $exitFile
      $exitCode = $null
      if ($isDone) {
        $ecRaw = (Get-Content -LiteralPath $exitFile -Raw).Trim()
        if ($ecRaw -match '^-?\d+$') { $exitCode = [int]$ecRaw }
      }
      $tail = @(Get-Content -LiteralPath $f.FullName -Tail 8 | ForEach-Object { "$_".Trim() } | Where-Object { $_ } | Select-Object -Last 2)
      $jobs += [ordered]@{
        name = $f.BaseName
        state = if ($isDone) { if ($exitCode -eq 0 -or $null -eq $exitCode) { 'done' } else { 'failed' } } else { 'running' }
        exit_code = $exitCode
        updated_iso = $f.LastWriteTime.ToString('o')
        tail = $tail
      }
    }
  }

  $out = [ordered]@{
    os_label = 'WINDOWS · SSH'
    cpu_model = $cpuModel
    logical_cores = $cores
    cpu_pct = $cpu
    cpu_temp_c = $cpuTemp
    ram = [ordered]@{ used_gb = $r[0]; total_gb = $r[1]; free_gb = $r[2]; pct = $r[3] }
    disk_label = 'DRIVE C:'
    disk_free_gb = $cFree
    disk_total_gb = $cTot
    gpus = $gpus
    igpu = $igpu
    processes = $procs
    service_online = $svcOnline
    jobs = $jobs
  }
  try {
    [Console]::Out.WriteLine(($out | ConvertTo-Json -Depth 6 -Compress))
    [Console]::Out.Flush()
  } catch { break }
  Start-Sleep -Milliseconds $tickMs
}
"#;

/// Zero-dependency Linux SSH streamer: works on x86_64 & ARM64 (DGX Spark/GB10 128 GB, H100/B200/RTX,
/// AMD ROCm/DRM, Ubuntu/Debian/Arch/RHEL/Raspberry Pi).
const REMOTE_STREAM_LINUX_SH: &str = r#"
LC_ALL=C
TICK_SEC=__TICK_SEC__
SVC_PORT=__SVC_PORT__
LOGS_DIR='__LOGS_DIR__'
WATCH_PROCS='__WATCH_PROCS__'

ARCH=$(uname -m 2>/dev/null || echo x86_64)
CORES=$(nproc 2>/dev/null || grep -c '^processor' /proc/cpuinfo 2>/dev/null || echo 1)
CPU_MODEL=$(awk -F: '/^(model name|Model|Hardware)[ \t]*:/ {gsub(/^[ \t]+|[ \t]+$/,"",$2); print $2; exit}' /proc/cpuinfo 2>/dev/null)
[ -z "$CPU_MODEL" ] && CPU_MODEL="Linux $ARCH ($CORES cores)"
CPU_MODEL_ESC=$(printf '%s' "$CPU_MODEL" | sed 's/\\/\\\\/g; s/"/\\"/g')

read_stat() {
  awk '/^cpu / {idle=$5+$6; tot=0; for(i=2;i<=NF;i++) tot+=$i; printf "%d %d\n", idle, tot; exit}' /proc/stat
}
PREV=$(read_stat)
PI=$(printf '%s' "$PREV" | awk '{print $1}')
PT=$(printf '%s' "$PREV" | awk '{print $2}')
sleep 0.2

while true; do
  CUR=$(read_stat)
  CI=$(printf '%s' "$CUR" | awk '{print $1}')
  CT=$(printf '%s' "$CUR" | awk '{print $2}')
  CPU_PCT=$(awk -v pi="$PI" -v pt="$PT" -v ci="$CI" -v ct="$CT" 'BEGIN{dt=ct-pt; di=ci-pi; if(dt>0) printf "%.1f", ((dt-di)/dt)*100.0; else printf "0.0"}')
  PI=$CI; PT=$CT

  RAM_JSON=$(awk '/^MemTotal:/{t=$2} /^MemAvailable:/{a=$2} /^MemFree:/{f=$2} END{
    if(a==0) a=f;
    if(t>0){
      tg=t/1048576.0; fg=a/1048576.0; ug=tg-fg; if(ug<0) ug=0; pct=(ug/tg)*100.0;
      printf "{\"used_gb\":%.1f,\"total_gb\":%.1f,\"free_gb\":%.1f,\"pct\":%.1f}", ug, tg, fg, pct;
    } else {
      printf "{\"used_gb\":0,\"total_gb\":0,\"free_gb\":0,\"pct\":0}";
    }
  }' /proc/meminfo)

  CPU_TEMP="null"
  for tf in /sys/class/hwmon/hwmon*/temp1_input /sys/class/thermal/thermal_zone*/temp; do
    [ -r "$tf" ] || continue
    v=$(cat "$tf" 2>/dev/null)
    case "$v" in ''|*[!0-9]*) continue ;; esac
    tc=$(awk -v x="$v" 'BEGIN{if(x>1000) x=x/1000.0; if(x>=5 && x<=125) printf "%.1f", x}')
    if [ -n "$tc" ]; then CPU_TEMP="$tc"; break; fi
  done

  DF_LINE=$(df -Pk / 2>/dev/null | awk 'NR==2{printf "%.1f %.1f", $4/1048576.0, $2/1048576.0}')
  DISK_FREE=$(printf '%s' "$DF_LINE" | awk '{print $1}'); [ -z "$DISK_FREE" ] && DISK_FREE="null"
  DISK_TOT=$(printf '%s' "$DF_LINE" | awk '{print $2}'); [ -z "$DISK_TOT" ] && DISK_TOT="null"

  GPUS_JSON="[]"
  if command -v nvidia-smi >/dev/null 2>&1; then
    GPUS_JSON=$(nvidia-smi --query-gpu=index,name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw --format=csv,noheader,nounits 2>/dev/null | awk -F',' '
      BEGIN{printf "["}
      NF>=6 {
        for(i=1;i<=NF;i++){gsub(/^[ \t]+|[ \t]+$/,"",$i)}
        gsub(/\\/,"\\\\",$2); gsub(/"/,"\\\"",$2);
        idx=$1+0;
        util=($3 ~ /^[0-9.]+$/) ? $3+0 : 0;
        um=($4 ~ /^[0-9.]+$/) ? int($4+0) : 0;
        tm=($5 ~ /^[0-9.]+$/) ? int($5+0) : 0;
        tc=($6 ~ /^[0-9.]+$/) ? sprintf("%d", int($6+0)) : "null";
        pw=(NF>=7 && $7 ~ /^[0-9.]+$/) ? sprintf("%.1f", $7+0) : "null";
        if(n>0) printf ",";
        printf "{\"index\":%d,\"name\":\"%s\",\"util_pct\":%.1f,\"vram_used_mib\":%d,\"vram_total_mib\":%d,\"temp_c\":%s,\"power_w\":%s,\"backend\":\"NVIDIA-SMI\"}", idx, $2, util, um, tm, tc, pw;
        n++;
      }
      END{printf "]"}')
  fi
  if [ "$GPUS_JSON" = "[]" ] || [ -z "$GPUS_JSON" ]; then
    GPUS_JSON="["
    first_g=1
    gi=0
    for cdir in /sys/class/drm/card[0-9]/device; do
      [ -r "$cdir/gpu_busy_percent" ] || continue
      u=$(cat "$cdir/gpu_busy_percent" 2>/dev/null | tr -dc '0-9')
      [ -z "$u" ] && u=0
      um=0; tm=0
      [ -r "$cdir/mem_info_vram_used" ] && um=$(awk '{printf "%d", $1/1048576}' "$cdir/mem_info_vram_used" 2>/dev/null)
      [ -r "$cdir/mem_info_vram_total" ] && tm=$(awk '{printf "%d", $1/1048576}' "$cdir/mem_info_vram_total" 2>/dev/null)
      [ "$first_g" -eq 0 ] && GPUS_JSON="${GPUS_JSON},"
      GPUS_JSON="${GPUS_JSON}{\"index\":${gi},\"name\":\"Linux DRM GPU ${gi}\",\"util_pct\":${u},\"vram_used_mib\":${um},\"vram_total_mib\":${tm},\"temp_c\":null,\"power_w\":null,\"backend\":\"DRM\"}"
      first_g=0; gi=$((gi+1))
    done
    GPUS_JSON="${GPUS_JSON}]"
  fi

  PROCS_JSON="[]"
  if [ -n "$WATCH_PROCS" ]; then
    PROCS_JSON=$(ps -eo comm=,rss= 2>/dev/null | awk -v wl="$WATCH_PROCS" '
      BEGIN{
        n=split(wl, arr, ",");
        for(i=1;i<=n;i++) if(arr[i]!="") want[tolower(arr[i])]=1;
      }
      {
        c=$1; r=$2+0; lc=tolower(c);
        if(lc in want){ cnt[lc]++; mem[lc]+=r/1024.0; orig[lc]=c; }
      }
      END{
        printf "["; f=1;
        for(k in cnt){
          if(!f) printf ",";
          nm=orig[k]; gsub(/\\/,"\\\\",nm); gsub(/"/,"\\\"",nm);
          printf "{\"name\":\"%s\",\"count\":%d,\"mem_mb\":%.1f}", nm, cnt[k], mem[k];
          f=0;
        }
        printf "]";
      }')
  fi

  SVC_ON="false"
  if [ "$SVC_PORT" -gt 0 ] 2>/dev/null; then
    if (echo >/dev/tcp/127.0.0.1/"$SVC_PORT") >/dev/null 2>&1 || (command -v nc >/dev/null 2>&1 && nc -z -w 1 127.0.0.1 "$SVC_PORT" >/dev/null 2>&1); then
      SVC_ON="true"
    fi
  fi

  printf '{"os_label":"LINUX · %s","cpu_model":"%s","logical_cores":%s,"cpu_pct":%s,"cpu_temp_c":%s,"ram":%s,"disk_label":"MOUNT /","disk_free_gb":%s,"disk_total_gb":%s,"gpus":%s,"processes":%s,"service_online":%s,"jobs":[]}\n' \
    "$(printf '%s' "$ARCH" | tr 'a-z' 'A-Z')" "$CPU_MODEL_ESC" "$CORES" "$CPU_PCT" "$CPU_TEMP" "$RAM_JSON" "$DISK_FREE" "$DISK_TOT" "$GPUS_JSON" "$PROCS_JSON" "$SVC_ON" || break
  sleep "$TICK_SEC"
done
"#;

/// Zero-dependency macOS SSH streamer: native Apple Silicon (M1-M5+ unified memory & Metal GPU via ioreg)
/// and Intel Macs, requiring ZERO sudo or remote installs.
const REMOTE_STREAM_MACOS_SH: &str = r#"
LC_ALL=C
TICK_SEC=__TICK_SEC__
SVC_PORT=__SVC_PORT__
WATCH_PROCS='__WATCH_PROCS__'

ARCH=$(uname -m 2>/dev/null || echo arm64)
CORES=$(sysctl -n hw.ncpu 2>/dev/null || echo 1)
MEM_BYTES=$(sysctl -n hw.memsize 2>/dev/null || echo 0)
CPU_MODEL=$(sysctl -n machdep.cpu.brand_string 2>/dev/null || echo "Apple Silicon")
CPU_MODEL_ESC=$(printf '%s' "$CPU_MODEL" | sed 's/\\/\\\\/g; s/"/\\"/g')
IS_APPLE="false"
case "$CPU_MODEL" in *Apple*|*apple*) IS_APPLE="true" ;; esac
[ "$ARCH" = "arm64" ] && IS_APPLE="true"

while true; do
  CPU_PCT=$(top -l 1 -n 0 -s 0 2>/dev/null | awk -F'[:,%]' '/^CPU usage:/ {
    for(i=1;i<=NF;i++){ if($i ~ /idle/){ gsub(/[^0-9.]/,"",$(i-1)); printf "%.1f", 100.0-($(i-1)+0); exit } }
  }')
  [ -z "$CPU_PCT" ] && CPU_PCT="0.0"

  RAM_JSON=$(vm_stat 2>/dev/null | awk -v totb="$MEM_BYTES" '
    BEGIN{ps=16384; act=0; wir=0; cmp=0; spc=0;}
    /page size of/{for(i=1;i<=NF;i++) if($i ~ /^[0-9]+$/ && $i>=4096){ps=$i+0; break}}
    /^Pages active:/{gsub(/\./,"",$NF); act=$NF+0}
    /^Pages wired down:/{gsub(/\./,"",$NF); wir=$NF+0}
    /^Pages occupied by compressor:/{gsub(/\./,"",$NF); cmp=$NF+0}
    /^Pages speculative:/{gsub(/\./,"",$NF); spc=$NF+0}
    END{
      gb=1073741824.0;
      if(totb>0){
        tg=totb/gb;
        ub=(act+wir+cmp+spc)*ps; if(ub>totb) ub=totb;
        ug=ub/gb; fg=tg-ug; if(fg<0) fg=0; pct=(ug/tg)*100.0;
        printf "{\"used_gb\":%.1f,\"total_gb\":%.1f,\"free_gb\":%.1f,\"pct\":%.1f}", ug, tg, fg, pct;
      } else {
        printf "{\"used_gb\":0,\"total_gb\":0,\"free_gb\":0,\"pct\":0}";
      }
    }')

  DF_LINE=$(df -Pk / 2>/dev/null | awk 'NR==2{printf "%.1f %.1f", $4/1048576.0, $2/1048576.0}')
  DISK_FREE=$(printf '%s' "$DF_LINE" | awk '{print $1}'); [ -z "$DISK_FREE" ] && DISK_FREE="null"
  DISK_TOT=$(printf '%s' "$DF_LINE" | awk '{print $2}'); [ -z "$DISK_TOT" ] && DISK_TOT="null"

  GPUS_JSON=$(ioreg -r -d 1 -w 0 -c IOAccelerator 2>/dev/null | awk -v cpu="$CPU_MODEL_ESC" -v totb="$MEM_BYTES" -v apple="$IS_APPLE" '
    /"model" =/{split($0,a,"="); gsub(/^[ \t"]+|[ \t"]+$/,"",a[2]); if(model=="") model=a[2]}
    /"gpu-core-count" =/{split($0,a,"="); gsub(/[^0-9]/,"",a[2]); if(cores=="") cores=a[2]}
    /PerformanceStatistics/{
      if(match($0, /"Device Utilization %"[ \t]*=[ \t]*[0-9]+/)){
        s=substr($0,RSTART,RLENGTH); gsub(/[^0-9]/,"",s); util=s+0;
      }
      if(match($0, /"In use system memory"[ \t]*=[ \t]*[0-9]+/)){
        s=substr($0,RSTART,RLENGTH); gsub(/[^0-9]/,"",s); inuse=s+0;
      } else if(match($0, /"Alloc system memory"[ \t]*=[ \t]*[0-9]+/)){
        s=substr($0,RSTART,RLENGTH); gsub(/[^0-9]/,"",s); if(inuse==0) inuse=s+0;
      }
    }
    END{
      if(model=="") model=cpu " GPU";
      if(cores!="" && index(model,"Core")==0) model=model " (" cores "-Core GPU)";
      gsub(/\\/,"\\\\",model); gsub(/"/,"\\\"",model);
      um=int(inuse/1048576); tm=int(totb/1048576);
      printf "[{\"index\":0,\"name\":\"%s\",\"util_pct\":%.1f,\"vram_used_mib\":%d,\"vram_total_mib\":%d,\"temp_c\":null,\"power_w\":null,\"unified_memory\":%s,\"backend\":\"APPLE METAL\"}]", model, util+0, um, tm, apple;
    }')

  PROCS_JSON="[]"
  if [ -n "$WATCH_PROCS" ]; then
    PROCS_JSON=$(ps -axo rss=,comm= 2>/dev/null | awk -v wl="$WATCH_PROCS" '
      BEGIN{
        n=split(wl, arr, ",");
        for(i=1;i<=n;i++) if(arr[i]!="") want[tolower(arr[i])]=1;
      }
      {
        r=$1+0; $1=""; sub(/^[ \t]+/,"");
        n2=split($0, parts, "/"); c=parts[n2]; lc=tolower(c);
        if(lc in want){ cnt[lc]++; mem[lc]+=r/1024.0; orig[lc]=c; }
      }
      END{
        printf "["; f=1;
        for(k in cnt){
          if(!f) printf ",";
          nm=orig[k]; gsub(/\\/,"\\\\",nm); gsub(/"/,"\\\"",nm);
          printf "{\"name\":\"%s\",\"count\":%d,\"mem_mb\":%.1f}", nm, cnt[k], mem[k];
          f=0;
        }
        printf "]";
      }')
  fi

  SVC_ON="false"
  if [ "$SVC_PORT" -gt 0 ] 2>/dev/null; then
    if nc -z -w 1 127.0.0.1 "$SVC_PORT" >/dev/null 2>&1; then SVC_ON="true"; fi
  fi

  OS_LBL="MACOS · INTEL"
  [ "$IS_APPLE" = "true" ] && OS_LBL="MACOS · APPLE SILICON"
  printf '{"os_label":"%s","is_unified_memory":%s,"cpu_model":"%s","logical_cores":%s,"cpu_pct":%s,"cpu_temp_c":null,"ram":%s,"disk_label":"MACINTOSH HD","disk_free_gb":%s,"disk_total_gb":%s,"gpus":%s,"processes":%s,"service_online":%s,"jobs":[]}\n' \
    "$OS_LBL" "$IS_APPLE" "$CPU_MODEL_ESC" "$CORES" "$CPU_PCT" "$RAM_JSON" "$DISK_FREE" "$DISK_TOT" "$GPUS_JSON" "$PROCS_JSON" "$SVC_ON" || break
  sleep "$TICK_SEC"
done
"#;

fn detect_remote_os(ssh_host: &str, configured: &str) -> String {
    let low = configured.trim().to_ascii_lowercase();
    if matches!(low.as_str(), "windows" | "linux" | "macos") {
        return low;
    }
    let probe = run_cmd(
        "ssh",
        &[
            "-o",
            "BatchMode=yes",
            "-o",
            "LogLevel=ERROR",
            "-o",
            "ConnectTimeout=5",
            ssh_host,
            "uname -s 2>/dev/null || echo WINDOWS",
        ],
        None,
        Duration::from_secs(7),
        None,
    );
    let out = probe.stdout.trim().to_ascii_lowercase();
    if out.contains("darwin") {
        "macos".to_string()
    } else if out.contains("linux") {
        "linux".to_string()
    } else {
        "windows".to_string()
    }
}

fn remote_offline_snap(
    node: &RemoteNodeConfig,
    order_index: usize,
    tz: &str,
    detected_os: &str,
    prev_last_seen: &str,
    err: String,
) -> RemoteNodeSnapshot {
    let id = node.effective_id(order_index);
    let name = if node.name.trim().is_empty() {
        node.ssh_host.trim().to_uppercase()
    } else {
        node.name.trim().to_uppercase()
    };
    RemoteNodeSnapshot {
        id,
        order_index,
        enabled: node.enabled,
        loaded: true,
        online: false,
        name,
        role_label: if node.role_label.trim().is_empty() {
            "REMOTE NODE · SSH STREAM".into()
        } else {
            node.role_label.trim().to_uppercase()
        },
        os_label: format!("{} · SSH", detected_os.to_uppercase()),
        detected_os: detected_os.to_string(),
        accent: node.accent.trim().to_ascii_lowercase(),
        ssh_host: node.ssh_host.trim().to_string(),
        logs_dir: node.logs_dir.trim().to_string(),
        error: err.chars().take(220).collect(),
        last_seen_ts: prev_last_seen.to_string(),
        service_port: node.service_port,
        service_label: if node.service_label.trim().is_empty() {
            "API".into()
        } else {
            node.service_label.trim().to_uppercase()
        },
        updated_ts: now_formatted(tz, true),
        ..Default::default()
    }
}

pub fn parse_remote_json(
    node: &RemoteNodeConfig,
    order_index: usize,
    tz: &str,
    detected_os: &str,
    prev_last_seen: &str,
    json_line: &str,
) -> RemoteNodeSnapshot {
    let Ok(val) = serde_json::from_str::<Value>(json_line) else {
        return remote_offline_snap(
            node,
            order_index,
            tz,
            detected_os,
            prev_last_seen,
            "Invalid JSON from remote SSH stream".into(),
        );
    };

    let now = now_epoch();
    let now_ts = now_formatted(tz, true);
    let cpu_model = val
        .get("cpu_model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let logical_cores = val
        .get("logical_cores")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let cpu_pct = val.get("cpu_pct").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let cpu_temp_c = val
        .get("cpu_temp_c")
        .and_then(|v| v.as_f64())
        .map(|v| ((v * 10.0).round() / 10.0) as f32);
    let ram = val
        .get("ram")
        .and_then(|v| serde_json::from_value::<RamInfo>(v.clone()).ok())
        .unwrap_or_default();

    let disk_free_gb = val
        .get("disk_free_gb")
        .or_else(|| val.get("disk_c_free_gb"))
        .and_then(|v| v.as_f64())
        .map(|v| v as f32);
    let disk_total_gb = val
        .get("disk_total_gb")
        .or_else(|| val.get("disk_c_total_gb"))
        .and_then(|v| v.as_f64())
        .map(|v| v as f32);
    let disk_label = val
        .get("disk_label")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(if detected_os == "windows" {
            "DRIVE C:"
        } else if detected_os == "macos" {
            "MACINTOSH HD"
        } else {
            "MOUNT /"
        })
        .to_string();

    let parse_gpu_obj = |g: &Value, fallback_idx: usize| -> Option<GpuCard> {
        if g.is_null() {
            return None;
        }
        let idx = g
            .get("index")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .unwrap_or(fallback_idx);
        let name = g
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("GPU")
            .to_string();
        let used_mib = g
            .get("vram_used_mib")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let tot_mib = g
            .get("vram_total_mib")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let util = g
            .get("util_pct")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let explicit_unified = g
            .get("unified_memory")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let unified = explicit_unified || tot_mib <= 0.0 || platform::is_unified_gpu_name(&name);
        let (vram_used_gb, vram_total_gb, vram_pct) = if tot_mib > 0.0 {
            (
                ((used_mib / 1024.0) * 100.0).round() / 100.0,
                ((tot_mib / 1024.0) * 10.0).round() / 10.0,
                ((used_mib / tot_mib * 100.0) * 10.0).round() / 10.0,
            )
        } else if ram.total_gb > 0.0 {
            let u = if used_mib > 0.0 {
                ((used_mib / 1024.0) * 100.0).round() / 100.0
            } else {
                ram.used_gb
            };
            (u, ram.total_gb, ((u / ram.total_gb * 100.0) * 10.0).round() / 10.0)
        } else {
            (0.0, 0.0, 0.0)
        };
        let backend = g
            .get("backend")
            .and_then(|v| v.as_str())
            .unwrap_or("GPU")
            .to_string();
        Some(GpuCard {
            index: idx,
            short_name: platform::shorten_gpu_name(&name),
            name,
            util_pct: util.clamp(0.0, 100.0),
            vram_used_gb,
            vram_total_gb,
            vram_pct: vram_pct.clamp(0.0, 100.0),
            temp_c: g.get("temp_c").and_then(|v| v.as_i64()).map(|v| v as i32),
            power_w: g
                .get("power_w")
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite() && (0.0..=2000.0).contains(v))
                .map(|v| v as f32),
            state: if util >= 30.0 { "BUSY".into() } else { "FREE".into() },
            claimed_by_pid: 0,
            compute_apps: Vec::new(),
            unified_memory: unified,
            backend,
            memory_label: if unified { "UNIFIED".into() } else { "VRAM".into() },
        })
    };

    let mut gpus = Vec::new();
    if let Some(arr_v) = val.get("gpus") {
        for (i, item) in ensure_json_array(arr_v.clone()).iter().enumerate() {
            if let Some(card) = parse_gpu_obj(item, i) {
                gpus.push(card);
            }
        }
    } else if let Some(single_g) = val.get("gpu") {
        if let Some(card) = parse_gpu_obj(single_g, 0) {
            gpus.push(card);
        }
    }

    let igpu = val.get("igpu").and_then(|g| {
        if g.is_null() {
            return None;
        }
        let name = g.get("name").and_then(|v| v.as_str()).unwrap_or("iGPU").to_string();
        Some(GpuCard {
            index: gpus.len(),
            short_name: name.clone(),
            name,
            temp_c: g.get("temp_c").and_then(|v| v.as_i64()).map(|v| v as i32),
            state: "SHARED APU".into(),
            unified_memory: true,
            backend: "APU".into(),
            memory_label: "UNIFIED".into(),
            ..Default::default()
        })
    });

    let mut processes = Vec::new();
    if let Some(p_val) = val.get("processes") {
        for item in ensure_json_array(p_val.clone()) {
            if let Ok(pg) = serde_json::from_value::<ProcGroup>(item) {
                processes.push(pg);
            }
        }
    }

    let mut jobs = Vec::new();
    if let Some(j_val) = val.get("jobs") {
        for item in ensure_json_array(j_val.clone()) {
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let state = item.get("state").and_then(|v| v.as_str()).unwrap_or("?").to_lowercase();
            let exit_code = item.get("exit_code").and_then(|v| v.as_i64()).map(|v| v as i32);
            let upd_ep = item
                .get("updated_iso")
                .and_then(|v| v.as_str())
                .and_then(parse_to_epoch)
                .unwrap_or(0);
            let tail_last = match item.get("tail") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(arr)) => arr.last().and_then(|v| v.as_str()).unwrap_or("").to_string(),
                _ => String::new(),
            };
            jobs.push(RemoteJob {
                name,
                state,
                exit_code,
                age: age_text(upd_ep, now),
                tail_last,
            });
        }
    }

    let is_unified_memory = val
        .get("is_unified_memory")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || gpus.iter().any(|g| g.unified_memory)
        || cpu_model.to_ascii_lowercase().contains("apple");
    let memory_label = if is_unified_memory {
        "UNIFIED MEMORY POOL".to_string()
    } else {
        "REMOTE MEMORY".to_string()
    };

    let os_label = val
        .get("os_label")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{} · SSH", detected_os.to_uppercase()));

    let auto_role = if !node.role_label.trim().is_empty() {
        node.role_label.trim().to_uppercase()
    } else if is_unified_memory && cpu_model.to_ascii_lowercase().contains("apple") {
        format!("APPLE SILICON · {} UNIFIED", format_gb(ram.total_gb))
    } else if is_unified_memory && ram.total_gb >= 64.0 {
        format!("UNIFIED AI NODE · {}", format_gb(ram.total_gb))
    } else if gpus.len() >= 2 {
        format!("{}-GPU CLUSTER NODE · SSH", gpus.len())
    } else {
        format!("{} NODE · SSH", detected_os.to_uppercase())
    };

    RemoteNodeSnapshot {
        id: node.effective_id(order_index),
        order_index,
        enabled: true,
        loaded: true,
        online: true,
        name: if node.name.trim().is_empty() {
            node.ssh_host.trim().to_uppercase()
        } else {
            node.name.trim().to_uppercase()
        },
        role_label: auto_role,
        os_label,
        detected_os: detected_os.to_string(),
        accent: node.accent.trim().to_ascii_lowercase(),
        cpu_model,
        logical_cores,
        ssh_host: node.ssh_host.trim().to_string(),
        logs_dir: node.logs_dir.trim().to_string(),
        error: String::new(),
        last_seen_ts: now_ts.clone(),
        cpu_pct,
        cpu_temp_c,
        ram,
        is_unified_memory,
        memory_label,
        disk_label,
        disk_free_gb,
        disk_total_gb,
        gpus,
        igpu,
        processes,
        service_online: val.get("service_online").and_then(|v| v.as_bool()).unwrap_or(false),
        service_port: node.service_port,
        service_label: if node.service_label.trim().is_empty() {
            "API".into()
        } else {
            node.service_label.trim().to_uppercase()
        },
        jobs,
        updated_ts: now_ts,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run_remote_stream_session<F>(
    node: &RemoteNodeConfig,
    order_index: usize,
    tz: &str,
    remote_sec: u64,
    prev_last_seen: &mut String,
    ssh_pids: &Arc<Mutex<HashMap<String, u32>>>,
    manual_trigger: &AtomicBool,
    cfg_gen: &AtomicU64,
    start_gen: u64,
    mut on_snapshot: F,
) where
    F: FnMut(RemoteNodeSnapshot),
{
    let host = node.ssh_host.trim().to_string();
    let node_id = node.effective_id(order_index);
    if !node.enabled || host.is_empty() {
        return;
    }

    let detected_os = detect_remote_os(&host, &node.os_kind);
    let tick_sec = remote_sec.clamp(2, 30);

    let (remote_shell, script) = match detected_os.as_str() {
        "linux" => {
            let watch_csv: String = node
                .heavy_processes
                .iter()
                .map(|p| {
                    p.trim()
                        .trim_end_matches(".exe")
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                        .collect::<String>()
                })
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(",");
            let sc = REMOTE_STREAM_LINUX_SH
                .replace("__TICK_SEC__", &tick_sec.to_string())
                .replace("__SVC_PORT__", &node.service_port.to_string())
                .replace("__LOGS_DIR__", &node.logs_dir.replace('\'', ""))
                .replace("__WATCH_PROCS__", &watch_csv);
            ("/bin/sh -s", sc)
        }
        "macos" => {
            let watch_csv: String = node
                .heavy_processes
                .iter()
                .map(|p| {
                    p.trim()
                        .trim_end_matches(".exe")
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                        .collect::<String>()
                })
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(",");
            let sc = REMOTE_STREAM_MACOS_SH
                .replace("__TICK_SEC__", &tick_sec.to_string())
                .replace("__SVC_PORT__", &node.service_port.to_string())
                .replace("__WATCH_PROCS__", &watch_csv);
            ("/bin/sh -s", sc)
        }
        _ => {
            let watch_ps: String = node
                .heavy_processes
                .iter()
                .map(|p| {
                    let clean: String = p
                        .trim()
                        .trim_end_matches(".exe")
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                        .collect();
                    format!("'{clean}'")
                })
                .collect::<Vec<_>>()
                .join(",");
            let sc = REMOTE_STREAM_WINDOWS_PS
                .replace("__SVC_PORT__", &node.service_port.to_string())
                .replace("__LOGS_DIR__", &node.logs_dir.replace('\'', "''"))
                .replace("__TICK_MS__", &(tick_sec * 1000).to_string())
                .replace("__WATCH_PROCS__", &watch_ps);
            ("powershell -NoProfile -NoLogo -Command -", sc)
        }
    };

    let mut cmd = Command::new("ssh");
    cmd.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "LogLevel=ERROR",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "ServerAliveInterval=10",
        "-o",
        "ServerAliveCountMax=2",
        &host,
        remote_shell,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            on_snapshot(remote_offline_snap(
                node,
                order_index,
                tz,
                &detected_os,
                prev_last_seen,
                e.to_string(),
            ));
            return;
        }
    };

    let pid = child.id();
    if let Ok(mut g) = ssh_pids.lock() {
        g.insert(node_id.clone(), pid);
    }

    if let Some(mut sin) = child.stdin.take() {
        let _ = sin.write_all(script.as_bytes());
        let _ = sin.write_all(b"\n");
    }

    let mut err_pipe = child.stderr.take();
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = err_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).trim().to_string()
    });

    if let Some(stdout) = child.stdout.take() {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            if cfg_gen.load(Ordering::Relaxed) != start_gen {
                break;
            }
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    let trimmed = line.trim();
                    if !trimmed.starts_with('{') {
                        continue;
                    }
                    let snap = parse_remote_json(
                        node,
                        order_index,
                        tz,
                        &detected_os,
                        prev_last_seen,
                        trimmed,
                    );
                    if snap.online {
                        *prev_last_seen = snap.last_seen_ts.clone();
                    }
                    on_snapshot(snap);
                    let _ = manual_trigger.swap(false, Ordering::Relaxed);
                }
                Err(_) => break,
            }
        }
    }

    kill_tree(pid);
    let _ = child.kill();
    let _ = child.wait();
    if let Ok(mut g) = ssh_pids.lock() {
        if g.get(&node_id) == Some(&pid) {
            g.remove(&node_id);
        }
    }

    if cfg_gen.load(Ordering::Relaxed) == start_gen {
        let err_txt = err_handle.join().unwrap_or_default();
        let msg = if err_txt.is_empty() {
            "SSH stream disconnected".into()
        } else {
            err_txt
        };
        on_snapshot(remote_offline_snap(
            node,
            order_index,
            tz,
            &detected_os,
            prev_last_seen,
            msg,
        ));
    }
}

pub fn is_safe_job_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

pub fn fetch_remote_job_log(
    ssh_host: &str,
    logs_dir: &str,
    detected_os: &str,
    name: &str,
    tail: usize,
) -> Result<(String, String), String> {
    if !is_safe_job_name(name) {
        return Err("Invalid log job name.".into());
    }
    let host = ssh_host.trim();
    if host.is_empty() {
        return Err("Remote SSH host is not configured.".into());
    }
    let tail = tail.clamp(20, 400);
    let (shell, script) = if detected_os == "windows" {
        let dir = logs_dir.replace('\'', "''");
        let ps = format!(
            "$lp = '{dir}\\{name}.txt'; \
             $ex = $lp + '.exit'; \
             $st = if (Test-Path $ex) {{ 'DONE (exit ' + ((Get-Content -LiteralPath $ex -Raw).Trim()) + ')' }} else {{ 'RUNNING' }}; \
             Write-Output ('__STATE__:' + $st); \
             if (Test-Path $lp) {{ Get-Content -LiteralPath $lp -Tail {tail} }} else {{ Write-Output '(Log file not found)' }}\n"
        );
        ("powershell -NoProfile -Command -", ps)
    } else {
        let dir = logs_dir.replace('\'', "");
        let sh = format!(
            "lp='{dir}/{name}.txt'; ex=\"$lp.exit\"; \
             if [ -f \"$ex\" ]; then echo \"__STATE__:DONE (exit $(cat \"$ex\"))\"; else echo \"__STATE__:RUNNING\"; fi; \
             if [ -f \"$lp\" ]; then tail -n {tail} \"$lp\"; else echo '(Log file not found)'; fi\n"
        );
        ("/bin/sh -s", sh)
    };

    let res = run_cmd(
        "ssh",
        &[
            "-o",
            "BatchMode=yes",
            "-o",
            "LogLevel=ERROR",
            "-o",
            "ConnectTimeout=5",
            host,
            shell,
        ],
        None,
        Duration::from_secs(12),
        Some(&script),
    );
    if res.code != 0 && res.stdout.trim().is_empty() {
        return Err(if res.stderr.trim().is_empty() {
            format!("SSH exit {}", res.code)
        } else {
            res.stderr.trim().to_string()
        });
    }
    let mut state = "UNKNOWN".to_string();
    let mut body = Vec::new();
    for ln in res.stdout.lines() {
        if let Some(st) = ln.strip_prefix("__STATE__:") {
            state = st.trim().to_string();
        } else {
            body.push(ln);
        }
    }
    Ok((state, body.join("\n")))
}

// ============================================================================
// 3. LOCAL GIT REPOS & WORKTREES COLLECTOR (MTIME-GUARDED)
// ============================================================================

fn safe_canon_key(p: &Path) -> String {
    fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .to_lowercase()
}

pub fn parse_porcelain_worktrees(stdout: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for block in stdout.split("\0\0") {
        for item in block.split('\0') {
            if let Some(rest) = item.strip_prefix("worktree ") {
                let pb = PathBuf::from(rest.trim());
                if !rest.trim().is_empty() {
                    out.push(pb);
                }
            }
        }
    }
    out
}

fn hash_path_meta(h: &mut DefaultHasher, p: &Path) {
    if let Ok(m) = fs::metadata(p) {
        let secs = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| (d.as_secs(), d.subsec_nanos()))
            .unwrap_or((0, 0));
        secs.hash(h);
        m.len().hash(h);
    } else {
        0u8.hash(h);
    }
}

pub fn ai_fleet_fingerprint(cfg: &Config) -> u64 {
    let mut h = DefaultHasher::new();
    if !cfg.ai_fleet.sessions_file.trim().is_empty() {
        hash_path_meta(&mut h, Path::new(cfg.ai_fleet.sessions_file.trim()));
    }
    if !cfg.ai_fleet.activity_log_md.trim().is_empty() {
        hash_path_meta(&mut h, Path::new(cfg.ai_fleet.activity_log_md.trim()));
    }
    if cfg.ai_fleet.detect_codex_sessions {
        if let Some(home) = home_dir() {
            hash_path_meta(&mut h, &home.join(".codex").join("session_index.jsonl"));
        }
    }
    h.finish()
}

pub fn git_local_fingerprint(cfg: &Config, tracked_paths: &[String]) -> u64 {
    let mut h = DefaultHasher::new();
    for r in &cfg.projects_dirs {
        if !r.trim().is_empty() {
            hash_path_meta(&mut h, Path::new(r.trim()));
        }
    }
    for r in &cfg.worktree_dirs {
        if !r.trim().is_empty() {
            hash_path_meta(&mut h, Path::new(r.trim()));
        }
    }
    for raw in tracked_paths {
        let p = Path::new(raw);
        let dot_git = p.join(".git");
        if dot_git.is_dir() {
            hash_path_meta(&mut h, &dot_git.join("HEAD"));
            hash_path_meta(&mut h, &dot_git.join("index"));
            hash_path_meta(&mut h, &dot_git.join("refs").join("heads"));
        } else if dot_git.is_file() {
            hash_path_meta(&mut h, &dot_git);
            if let Some(txt) = read_text_utf8_bom(&dot_git) {
                if let Some(rest) = txt.trim().strip_prefix("gitdir:") {
                    let gd = PathBuf::from(rest.trim());
                    let gd = if gd.is_absolute() { gd } else { p.join(gd) };
                    hash_path_meta(&mut h, &gd.join("HEAD"));
                    hash_path_meta(&mut h, &gd.join("index"));
                }
            }
        }
    }
    h.finish()
}

fn inspect_checkout(
    folder: &Path,
    repo_name: &str,
    repo_slug: &str,
    default_branch: &str,
    is_worktree: bool,
) -> WorktreeInfo {
    let f_str = folder.to_string_lossy().to_string();
    let folder_name = folder
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&f_str)
        .to_string();

    let st_res = run_cmd(
        "git",
        &["-C", &f_str, "status", "--porcelain=v2", "--branch"],
        None,
        Duration::from_secs(8),
        None,
    );
    let mut branch = String::new();
    let mut sha = String::new();
    let mut has_upstream = false;
    let mut unpushed_count = 0usize;
    let mut dirty_count = 0usize;

    if st_res.code == 0 {
        for ln in st_res.stdout.lines() {
            if let Some(rest) = ln.strip_prefix("# branch.oid ") {
                if rest.trim() != "(initial)" {
                    sha = rest.trim().to_string();
                }
            } else if let Some(rest) = ln.strip_prefix("# branch.head ") {
                let h = rest.trim();
                if h != "(detached)" {
                    branch = h.to_string();
                }
            } else if let Some(rest) = ln.strip_prefix("# branch.upstream ") {
                has_upstream = !rest.trim().is_empty();
            } else if let Some(rest) = ln.strip_prefix("# branch.ab ") {
                for tok in rest.split_whitespace() {
                    if let Some(ahead_s) = tok.strip_prefix('+') {
                        unpushed_count = ahead_s.parse::<usize>().unwrap_or(0);
                    }
                }
            } else if !ln.starts_with('#') && !ln.trim().is_empty() {
                dirty_count += 1;
            }
        }
    }
    let short_sha: String = sha.chars().take(8).collect();
    if branch.is_empty() && !short_sha.is_empty() {
        branch = format!("detached@{short_sha}");
    }

    let mut ahead_main = 0usize;
    let mut behind_main = 0usize;
    for candidate in [
        format!("origin/{default_branch}"),
        "origin/main".into(),
        "origin/master".into(),
    ] {
        let lr = run_cmd(
            "git",
            &[
                "-C",
                &f_str,
                "rev-list",
                "--left-right",
                "--count",
                &format!("{candidate}...HEAD"),
            ],
            None,
            Duration::from_secs(5),
            None,
        );
        if lr.code == 0 {
            let parts: Vec<&str> = lr.stdout.split_whitespace().collect();
            if parts.len() == 2 {
                behind_main = parts[0].parse::<usize>().unwrap_or(0);
                ahead_main = parts[1].parse::<usize>().unwrap_or(0);
                break;
            }
        }
    }

    let log_res = run_cmd(
        "git",
        &["-C", &f_str, "log", "-1", "--format=%ct%x00%s"],
        None,
        Duration::from_secs(5),
        None,
    );
    let mut last_commit_epoch = 0i64;
    let mut last_commit_subject = String::new();
    if log_res.code == 0 {
        if let Some((ts_s, subj)) = log_res
            .stdout
            .trim_end_matches(&['\r', '\n'][..])
            .split_once('\0')
        {
            last_commit_epoch = ts_s.trim().parse::<i64>().unwrap_or(0);
            last_commit_subject = subj.to_string();
        }
    }
    let now = now_epoch();

    WorktreeInfo {
        repo_name: repo_name.to_string(),
        repo_slug: repo_slug.to_string(),
        folder_name,
        path: f_str,
        is_worktree,
        branch,
        default_branch: default_branch.to_string(),
        short_sha,
        dirty_count,
        has_upstream,
        unpushed_count,
        ahead_main,
        behind_main,
        last_commit_epoch,
        last_commit_age: age_text(last_commit_epoch, now),
        last_commit_subject,
        sync_status: String::new(),
        pr: None,
    }
}

pub fn collect_git_local(cfg: &Config) -> GitLocalSnapshot {
    if !cfg.show_code_deck {
        return GitLocalSnapshot::default();
    }
    let mut base_repos: Vec<RepoSpec> = Vec::new();
    let mut seen_base: HashSet<String> = HashSet::new();

    let mut try_add_base =
        |path: PathBuf, name_opt: Option<String>, slug_opt: Option<String>, def_br: String| {
            if !path.is_dir() || !path.join(".git").exists() {
                return;
            }
            let key = safe_canon_key(&path);
            if !seen_base.insert(key) {
                return;
            }
            let p_str = path.to_string_lossy().to_string();
            let slug = slug_opt.filter(|s| !s.is_empty()).unwrap_or_else(|| {
                let r = run_cmd(
                    "git",
                    &["-C", &p_str, "remote", "get-url", "origin"],
                    None,
                    Duration::from_secs(4),
                    None,
                );
                if r.code == 0 {
                    parse_github_slug(r.stdout.trim()).unwrap_or_default()
                } else {
                    String::new()
                }
            });
            let name = name_opt.filter(|s| !s.is_empty()).unwrap_or_else(|| {
                path.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Repo")
                    .to_string()
            });
            base_repos.push(RepoSpec {
                name,
                slug,
                path: p_str,
                default_branch: if def_br.is_empty() {
                    "main".into()
                } else {
                    def_br
                },
            });
        };

    for r in &cfg.repos {
        if !r.path.trim().is_empty() {
            try_add_base(
                PathBuf::from(r.path.trim()),
                Some(r.name.clone()),
                Some(r.slug.clone()),
                r.default_branch.clone(),
            );
        }
    }

    if cfg.auto_discover_projects {
        for root_raw in &cfg.projects_dirs {
            let trimmed = root_raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let root = Path::new(trimmed);
            if root.join(".git").exists() {
                try_add_base(root.to_path_buf(), None, None, "main".into());
                continue;
            }
            if let Ok(entries) = fs::read_dir(root) {
                let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
                dirs.sort();
                for child in dirs {
                    if let Some(nm) = child.file_name().and_then(|s| s.to_str()) {
                        if nm.starts_with('.') {
                            continue;
                        }
                    }
                    try_add_base(child, None, None, "main".into());
                }
            }
        }
    }

    let mut targets: Vec<(PathBuf, String, String, String, bool)> = Vec::new();
    let mut seen_targets: HashSet<String> = HashSet::new();

    for repo in &base_repos {
        let bp = PathBuf::from(&repo.path);
        let bkey = safe_canon_key(&bp);
        if seen_targets.insert(bkey) {
            targets.push((
                bp.clone(),
                repo.name.clone(),
                repo.slug.clone(),
                repo.default_branch.clone(),
                false,
            ));
        }
        let wt_res = run_cmd(
            "git",
            &["-C", &repo.path, "worktree", "list", "--porcelain", "-z"],
            None,
            Duration::from_secs(6),
            None,
        );
        if wt_res.code == 0 {
            for wpath in parse_porcelain_worktrees(&wt_res.stdout) {
                if wpath.is_dir() {
                    let wkey = safe_canon_key(&wpath);
                    if seen_targets.insert(wkey) {
                        targets.push((
                            wpath,
                            repo.name.clone(),
                            repo.slug.clone(),
                            repo.default_branch.clone(),
                            true,
                        ));
                    }
                }
            }
        }
    }

    for root_raw in &cfg.worktree_dirs {
        let root = Path::new(root_raw.trim());
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if !p.is_dir() || !p.join(".git").exists() {
                continue;
            }
            let key = safe_canon_key(&p);
            if seen_targets.insert(key) {
                let p_str = p.to_string_lossy().to_string();
                let slug = {
                    let r = run_cmd(
                        "git",
                        &["-C", &p_str, "remote", "get-url", "origin"],
                        None,
                        Duration::from_secs(4),
                        None,
                    );
                    if r.code == 0 {
                        parse_github_slug(r.stdout.trim()).unwrap_or_default()
                    } else {
                        String::new()
                    }
                };
                let rname = slug
                    .split('/')
                    .nth(1)
                    .map(str::to_string)
                    .unwrap_or_else(|| "Worktree".into());
                targets.push((p, rname, slug, "main".into(), true));
            }
        }
    }

    let mut inspected = Vec::with_capacity(targets.len());
    for chunk in targets.chunks(6) {
        let chunk_res: Vec<WorktreeInfo> = thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(p, rn, rs, db, is_wt)| {
                    s.spawn(move || inspect_checkout(p, rn, rs, db, *is_wt))
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        inspected.extend(chunk_res);
    }

    let repos: Vec<WorktreeInfo> = inspected.iter().filter(|x| !x.is_worktree).cloned().collect();
    inspected.sort_by(|a, b| {
        (b.dirty_count > 0)
            .cmp(&(a.dirty_count > 0))
            .then_with(|| (b.unpushed_count > 0).cmp(&(a.unpushed_count > 0)))
            .then_with(|| b.is_worktree.cmp(&a.is_worktree))
            .then_with(|| b.last_commit_epoch.cmp(&a.last_commit_epoch))
    });

    let mut discovered_slugs = Vec::new();
    let mut seen_slugs = HashSet::new();
    for r in &base_repos {
        if !r.slug.is_empty() && seen_slugs.insert(r.slug.to_lowercase()) {
            discovered_slugs.push(r.clone());
        }
    }

    GitLocalSnapshot {
        repos,
        worktrees: inspected,
        discovered_slugs,
    }
}

// ============================================================================
// 4. PARALLEL MULTI-REPO GITHUB COLLECTOR (via `gh` CLI)
// ============================================================================

pub fn summarize_ci_rollup(rollup: Option<&Value>) -> (String, String, Vec<String>) {
    let Some(Value::Array(items)) = rollup else {
        return ("none".into(), "No checks".into(), Vec::new());
    };
    if items.is_empty() {
        return ("none".into(), "No checks".into(), Vec::new());
    }
    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut pending = 0usize;
    let mut failing_names = Vec::new();

    for item in items {
        let name = item
            .get("name")
            .or_else(|| item.get("context"))
            .and_then(|v| v.as_str())
            .unwrap_or("check")
            .trim()
            .to_string();
        let raw = item
            .get("conclusion")
            .filter(|v| !v.is_null() && v.as_str() != Some(""))
            .or_else(|| item.get("state"))
            .or_else(|| item.get("status"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_uppercase();

        if ["FAIL", "ERROR", "CANCEL", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE"]
            .iter()
            .any(|t| raw.contains(t))
        {
            failed += 1;
            failing_names.push(name);
        } else if ["PEND", "QUEUE", "PROGRESS", "EXPECTED", "WAIT", "REQUESTED"]
            .iter()
            .any(|t| raw.contains(t))
        {
            pending += 1;
        } else if ["SUCCESS", "PASS", "NEUTRAL", "SKIP"]
            .iter()
            .any(|t| raw.contains(t))
        {
            passed += 1;
        } else {
            pending += 1;
        }
    }

    let total = passed + failed + pending;
    if failed > 0 {
        ("fail".into(), format!("{failed}/{total} failed"), failing_names)
    } else if pending > 0 {
        ("pending".into(), format!("{pending}/{total} running"), failing_names)
    } else {
        ("pass".into(), format!("{passed}/{total} passed"), failing_names)
    }
}

fn gh_json(args: &[&str], timeout_sec: u64) -> Result<Value, String> {
    let res = run_cmd("gh", args, None, Duration::from_secs(timeout_sec), None);
    if res.code == 127 {
        return Err("GH_MISSING".into());
    }
    if res.code != 0 {
        let msg = if !res.stderr.trim().is_empty() {
            res.stderr.trim()
        } else {
            res.stdout.trim()
        };
        return Err(msg.chars().take(200).collect());
    }
    let trimmed = res.stdout.trim();
    if trimmed.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    serde_json::from_str(trimmed).map_err(|e| format!("gh JSON error: {e}"))
}

struct RepoGhChunk {
    ok: bool,
    gh_missing: bool,
    err: Option<String>,
    summary: Option<RepoSummary>,
    open_prs: Vec<PullRequest>,
    recent_prs: Vec<PullRequest>,
    workflow_runs: Vec<WorkflowRun>,
    recent_commits: Vec<CommitInfo>,
}

fn fetch_single_repo_gh(t: &RepoSpec, tz: &str, stale_pr_hours: f64, now: i64) -> RepoGhChunk {
    let slug = &t.slug;
    let mut chunk = RepoGhChunk {
        ok: false,
        gh_missing: false,
        err: None,
        summary: None,
        open_prs: Vec::new(),
        recent_prs: Vec::new(),
        workflow_runs: Vec::new(),
        recent_commits: Vec::new(),
    };
    let open_res = gh_json(
        &[
            "pr",
            "list",
            "-R",
            slug,
            "--state",
            "open",
            "--limit",
            "100",
            "--json",
            "number,title,headRefName,isDraft,mergeable,author,url,updatedAt,statusCheckRollup",
        ],
        20,
    );
    let Ok(Value::Array(open_arr)) = open_res else {
        if let Err(e) = open_res {
            if e == "GH_MISSING" {
                chunk.gh_missing = true;
            } else {
                chunk.err = Some(format!("{slug}: {e}"));
            }
        }
        return chunk;
    };
    chunk.ok = true;
    let mut repo_open_cnt = 0usize;
    let mut repo_stale_cnt = 0usize;

    for item in &open_arr {
        let num = item.get("number").and_then(|v| v.as_u64()).unwrap_or(0);
        let upd_ep = item
            .get("updatedAt")
            .and_then(|v| v.as_str())
            .and_then(parse_to_epoch)
            .unwrap_or(0);
        let stale = hours_since(upd_ep, now)
            .map(|h| h >= stale_pr_hours)
            .unwrap_or(false);
        let (ci_status, ci_summary, ci_failing_names) =
            summarize_ci_rollup(item.get("statusCheckRollup"));
        repo_open_cnt += 1;
        if stale {
            repo_stale_cnt += 1;
        }
        chunk.open_prs.push(PullRequest {
            repo: slug.clone(),
            repo_name: t.name.clone(),
            number: num,
            title: item
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            branch: item
                .get("headRefName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            state: "OPEN".into(),
            is_draft: item.get("isDraft").and_then(|v| v.as_bool()).unwrap_or(false),
            mergeable: item
                .get("mergeable")
                .and_then(|v| v.as_str())
                .unwrap_or("UNKNOWN")
                .to_uppercase(),
            author: item
                .get("author")
                .and_then(|a| a.get("login"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            url: item
                .get("url")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://github.com/{slug}/pull/{num}")),
            updated_epoch: upd_ep,
            updated_ts: format_epoch(upd_ep, tz, false),
            age: age_text(upd_ep, now),
            stale,
            ci_status,
            ci_summary,
            ci_failing_names,
            worktree: None,
        });
    }

    chunk.summary = Some(RepoSummary {
        name: t.name.clone(),
        slug: slug.clone(),
        open_count: repo_open_cnt,
        stale_count: repo_stale_cnt,
    });

    if let Ok(Value::Array(all_arr)) = gh_json(
        &[
            "pr",
            "list",
            "-R",
            slug,
            "--state",
            "all",
            "--limit",
            "35",
            "--json",
            "number,title,headRefName,state,updatedAt,mergedAt,url",
        ],
        15,
    ) {
        for item in &all_arr {
            let num = item.get("number").and_then(|v| v.as_u64()).unwrap_or(0);
            let ep = item
                .get("mergedAt")
                .filter(|v| !v.is_null() && v.as_str() != Some(""))
                .or_else(|| item.get("updatedAt"))
                .and_then(|v| v.as_str())
                .and_then(parse_to_epoch)
                .unwrap_or(0);
            chunk.recent_prs.push(PullRequest {
                repo: slug.clone(),
                repo_name: t.name.clone(),
                number: num,
                title: item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                branch: item
                    .get("headRefName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                state: item
                    .get("state")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?")
                    .to_uppercase(),
                url: item
                    .get("url")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("https://github.com/{slug}/pull/{num}")),
                updated_epoch: ep,
                updated_ts: format_epoch(ep, tz, false),
                age: age_text(ep, now),
                ..Default::default()
            });
        }
    }

    if let Ok(Value::Array(run_arr)) = gh_json(
        &[
            "run",
            "list",
            "-R",
            slug,
            "--limit",
            "5",
            "--json",
            "displayTitle,workflowName,headBranch,status,conclusion,updatedAt,url",
        ],
        14,
    ) {
        for item in &run_arr {
            let status = item
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let concl = item
                .get("conclusion")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let result =
                if matches!(status.as_str(), "queued" | "in_progress" | "waiting" | "pending") {
                    "PENDING"
                } else if matches!(concl.as_str(), "success" | "neutral" | "skipped") {
                    "PASS"
                } else if !concl.is_empty() {
                    "FAIL"
                } else {
                    "UNKNOWN"
                };
            let ep = item
                .get("updatedAt")
                .and_then(|v| v.as_str())
                .and_then(parse_to_epoch)
                .unwrap_or(0);
            chunk.workflow_runs.push(WorkflowRun {
                repo: slug.clone(),
                repo_name: t.name.clone(),
                title: item
                    .get("displayTitle")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                workflow: item
                    .get("workflowName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                branch: item
                    .get("headBranch")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                result: result.into(),
                url: item
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                updated_epoch: ep,
                age: age_text(ep, now),
            });
        }
    }

    if let Ok(Value::Array(c_arr)) = gh_json(
        &[
            "api",
            &format!("repos/{slug}/commits?sha={}&per_page=5", t.default_branch),
        ],
        12,
    ) {
        for c in c_arr.iter().take(5) {
            let sha: String = c
                .get("sha")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(8)
                .collect();
            let commit_obj = c.get("commit");
            let msg = commit_obj
                .and_then(|o| o.get("message"))
                .and_then(|v| v.as_str())
                .and_then(|s| s.lines().next())
                .unwrap_or("")
                .to_string();
            let ep = commit_obj
                .and_then(|o| o.get("author"))
                .and_then(|a| a.get("date"))
                .and_then(|v| v.as_str())
                .and_then(parse_to_epoch)
                .unwrap_or(0);
            let author = c
                .get("author")
                .and_then(|a| a.get("login"))
                .and_then(|v| v.as_str())
                .or_else(|| {
                    commit_obj
                        .and_then(|o| o.get("author"))
                        .and_then(|a| a.get("name"))
                        .and_then(|v| v.as_str())
                })
                .unwrap_or("")
                .to_string();
            chunk.recent_commits.push(CommitInfo {
                repo: slug.clone(),
                repo_name: t.name.clone(),
                sha,
                message: msg,
                author,
                url: c
                    .get("html_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                date_epoch: ep,
                date_ts: format_epoch(ep, tz, false),
                age: age_text(ep, now),
            });
        }
    }

    chunk
}

pub fn collect_github(cfg: &Config, discovered: &[RepoSpec], cache_path: &Path) -> GithubSnapshot {
    if !cfg.show_code_deck {
        return GithubSnapshot {
            ok: true,
            gh_available: true,
            updated_ts: now_formatted(&cfg.timezone, true),
            ..Default::default()
        };
    }
    let mut targets: Vec<RepoSpec> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for r in cfg.repos.iter().chain(discovered.iter()) {
        if !r.slug.trim().is_empty() && seen.insert(r.slug.trim().to_lowercase()) {
            targets.push(r.clone());
        }
    }
    if targets.is_empty() {
        return GithubSnapshot {
            ok: true,
            gh_available: true,
            updated_ts: now_formatted(&cfg.timezone, true),
            ..Default::default()
        };
    }

    let now = now_epoch();
    let stale_h = cfg.stale_pr_hours;
    let tz = cfg.timezone.as_str();
    let chunks: Vec<RepoGhChunk> = thread::scope(|s| {
        let handles: Vec<_> = targets
            .iter()
            .map(|t| s.spawn(move || fetch_single_repo_gh(t, tz, stale_h, now)))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });

    let mut open_prs = Vec::new();
    let mut recent_prs = Vec::new();
    let mut workflow_runs = Vec::new();
    let mut recent_commits = Vec::new();
    let mut repos = Vec::new();
    let mut errors = Vec::new();
    let mut any_ok = false;
    let mut any_gh_missing = false;

    for ch in chunks {
        if ch.ok {
            any_ok = true;
        }
        if ch.gh_missing {
            any_gh_missing = true;
        }
        if let Some(e) = ch.err {
            errors.push(e);
        }
        if let Some(sum) = ch.summary {
            repos.push(sum);
        }
        open_prs.extend(ch.open_prs);
        recent_prs.extend(ch.recent_prs);
        workflow_runs.extend(ch.workflow_runs);
        recent_commits.extend(ch.recent_commits);
    }

    if any_ok {
        open_prs.sort_by(|a, b| {
            b.stale.cmp(&a.stale).then_with(|| {
                if a.stale && b.stale {
                    a.updated_epoch.cmp(&b.updated_epoch)
                } else {
                    (b.ci_status == "fail")
                        .cmp(&(a.ci_status == "fail"))
                        .then_with(|| b.updated_epoch.cmp(&a.updated_epoch))
                }
            })
        });
        recent_prs.sort_by_key(|a| std::cmp::Reverse(a.updated_epoch));
        workflow_runs.sort_by_key(|a| std::cmp::Reverse(a.updated_epoch));
        recent_commits.sort_by_key(|a| std::cmp::Reverse(a.date_epoch));
        workflow_runs.truncate(10);
        recent_commits.truncate(10);

        let snap = GithubSnapshot {
            ok: true,
            cached: false,
            gh_available: true,
            errors,
            repos,
            open_prs,
            recent_prs,
            workflow_runs,
            recent_commits,
            updated_ts: now_formatted(&cfg.timezone, true),
        };
        if let Some(parent) = cache_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec(&snap) {
            let _ = fs::write(cache_path, bytes);
        }
        return snap;
    }

    if let Some(mut cached) = load_cached_github(cache_path) {
        cached.gh_available = !any_gh_missing;
        cached.errors = errors;
        return cached;
    }

    GithubSnapshot {
        ok: false,
        cached: true,
        gh_available: !any_gh_missing,
        errors,
        updated_ts: now_formatted(&cfg.timezone, true),
        ..Default::default()
    }
}

pub fn load_cached_github(cache_path: &Path) -> Option<GithubSnapshot> {
    let txt = read_text_utf8_bom(cache_path)?;
    let mut snap = serde_json::from_str::<GithubSnapshot>(&txt).ok()?;
    snap.cached = true;
    Some(snap)
}

// ============================================================================
// 5. AI AGENTS & ACTIVITY LOG COLLECTOR (OPEN JSON SCHEMA + CODEX DETECTION)
// ============================================================================

pub fn collect_ai_fleet(cfg: &Config) -> AiFleetSnapshot {
    if !cfg.ai_fleet.enabled {
        return AiFleetSnapshot::default();
    }
    let now = now_epoch();
    let tz = &cfg.timezone;
    let mut sessions: Vec<AgentSession> = Vec::new();
    let mut hidden_done_count = 0usize;

    let sess_path_raw = cfg.ai_fleet.sessions_file.trim();
    if !sess_path_raw.is_empty() {
        if let Some(val) = read_json_value(Path::new(sess_path_raw)) {
            let mut rows = ensure_json_array(val);
            rows.sort_by_key(|r| {
                let ep = r
                    .get("updated")
                    .or_else(|| r.get("started"))
                    .and_then(|v| v.as_str())
                    .and_then(parse_to_epoch)
                    .unwrap_or(0);
                std::cmp::Reverse(ep)
            });
            for r in rows {
                let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                let tool_raw = r
                    .get("tool")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let tool = if !tool_raw.is_empty() {
                    tool_raw
                } else {
                    "agent".into()
                };
                let tag = match tool.as_str() {
                    "claude" => "CLAUDE".into(),
                    "codex" => "CODEX".into(),
                    other => other.to_uppercase(),
                };
                let title = redact_secrets(
                    r.get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or(id)
                        .trim(),
                );
                let note = redact_secrets(
                    r.get("note")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim(),
                );
                let mut st = r
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?")
                    .to_uppercase();
                let ep = r
                    .get("updated")
                    .or_else(|| r.get("started"))
                    .and_then(|v| v.as_str())
                    .and_then(parse_to_epoch)
                    .unwrap_or(0);

                if let Some(hrs) = hours_since(ep, now) {
                    if matches!(st.as_str(), "DONE" | "FINISH" | "FINISHED" | "MERGED" | "CLOSED")
                        && hrs > 12.0
                    {
                        hidden_done_count += 1;
                        continue;
                    }
                    if (st.contains("WORK") || st.contains("RUN")) && (hrs * 60.0) > 45.0 {
                        st = "QUIET".into();
                    }
                    if st == "WAITING" && hrs > 24.0 {
                        st = "STALE".into();
                    }
                }
                let pr = r.get("pr").and_then(|v| {
                    v.as_u64().or_else(|| {
                        v.as_str()
                            .and_then(|s| s.trim_start_matches('#').parse::<u64>().ok())
                    })
                });

                sessions.push(AgentSession {
                    tool,
                    tag,
                    title,
                    status: st,
                    note,
                    pr,
                    pr_url: String::new(),
                    updated_epoch: ep,
                    updated_ts: format_epoch(ep, tz, false),
                    age: age_text(ep, now),
                });
            }
        }
    }

    if cfg.ai_fleet.detect_codex_sessions {
        if let Some(home) = home_dir() {
            let idx_path = home.join(".codex").join("session_index.jsonl");
            if let Some(txt) = read_text_utf8_bom(&idx_path) {
                let codex_running = platform::list_running_processes().iter().any(|(nm, _, _)| {
                    let s = nm.trim_end_matches(".exe").trim_end_matches(".EXE");
                    s.eq_ignore_ascii_case("codex")
                });
                let mut rows: Vec<(String, i64)> = Vec::new();
                for ln in txt.lines() {
                    let Ok(v) = serde_json::from_str::<Value>(ln.trim()) else {
                        continue;
                    };
                    let title = v
                        .get("thread_name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if title.is_empty() {
                        continue;
                    }
                    let ep = v
                        .get("updated_at")
                        .and_then(|x| x.as_str())
                        .and_then(parse_to_epoch)
                        .unwrap_or(0);
                    rows.push((redact_secrets(&title), ep));
                }
                rows.sort_by_key(|a| std::cmp::Reverse(a.1));
                for (title, ep) in rows.into_iter().take(6) {
                    let st = if codex_running
                        && hours_since(ep, now)
                            .map(|h| h * 60.0 < 20.0)
                            .unwrap_or(false)
                    {
                        "RUNNING"
                    } else {
                        "DONE"
                    };
                    sessions.push(AgentSession {
                        tool: "codex".into(),
                        tag: "CODEX".into(),
                        title,
                        status: st.into(),
                        note: "Local Codex session".into(),
                        pr: None,
                        pr_url: String::new(),
                        updated_epoch: ep,
                        updated_ts: format_epoch(ep, tz, false),
                        age: age_text(ep, now),
                    });
                }
            }
        }
    }

    sessions.sort_by(|a, b| {
        let rank = |st: &str| match st {
            "WORKING" | "RUNNING" => 0,
            "WAITING" => 1,
            "PAUSED" | "QUIET" | "STALE" => 2,
            _ => 3,
        };
        rank(&a.status)
            .cmp(&rank(&b.status))
            .then_with(|| b.updated_epoch.cmp(&a.updated_epoch))
    });

    let activity = if !cfg.ai_fleet.activity_log_md.trim().is_empty() {
        read_activity_tail(Path::new(cfg.ai_fleet.activity_log_md.trim()), 8)
    } else {
        Vec::new()
    };

    AiFleetSnapshot {
        sessions,
        hidden_done_count,
        activity,
    }
}

fn read_activity_tail(path: &Path, limit: usize) -> Vec<ActivityEntry> {
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len > 65536 {
        let _ = f.seek(SeekFrom::Start(len - 65536));
    }
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    parse_activity_md(&String::from_utf8_lossy(&buf), limit)
}

pub fn parse_activity_md(raw: &str, limit: usize) -> Vec<ActivityEntry> {
    let mut entries = Vec::new();
    for chunk in raw.split("\n## ") {
        let trimmed = chunk.trim().trim_start_matches("## ").trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut lines = trimmed.lines();
        let header = lines.next().unwrap_or("").trim();
        let (ts, tool) = header
            .split_once(" — ")
            .or_else(|| header.split_once(" - "))
            .unwrap_or((header, ""));
        let mut repo = String::new();
        let mut summary = String::new();
        for ln in lines {
            let s = ln.trim();
            let low = s.to_ascii_lowercase();
            if repo.is_empty() && (low.starts_with("- repo:") || low.starts_with("- repo/branch:")) {
                repo = s
                    .split_once(':')
                    .map(|x| x.1)
                    .unwrap_or("")
                    .trim()
                    .to_string();
            } else if summary.is_empty()
                && (low.starts_with("- what changed:") || low.starts_with("- summary:"))
            {
                summary = redact_secrets(s.split_once(':').map(|x| x.1).unwrap_or("").trim());
            } else if summary.is_empty() && s.starts_with("- ") {
                summary = redact_secrets(s.trim_start_matches("- ").trim());
            }
        }
        if !summary.is_empty() || !repo.is_empty() {
            entries.push(ActivityEntry {
                ts: ts.trim().to_string(),
                tool: tool.trim().to_string(),
                repo,
                summary,
            });
        }
    }
    entries.into_iter().rev().take(limit).collect()
}
