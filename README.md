# CoreDeck

**CoreDeck** is a fast, native, cross-platform Rust telemetry HUD built for modern hardware, AI workstations, and developer setups.

It adapts cleanly to **any setup**—from a single desktop, laptop, or **Apple Silicon (M1–M5+)** Mac to **128 GB+ unified-memory NVIDIA AI rigs (GB10 / DGX Spark / Grace)**, **multi-GPU Linux servers**, or a **mixed-OS multi-node SSH cluster**—all inside a single lightweight binary (~4 MB, `<1%` CPU, zero Electron bloat).

---

## Highlights

- **Universal Hardware & Unified Memory Support**
  - **Windows:** Native Win32 telemetry + direct in-process `nvml.dll` FFI (`<4 ms` per poll, zero `nvidia-smi.exe` spawns), MSI Afterburner shared-memory CPU thermals when running, plus `nvidia-smi` / `rocm-smi` fallback.
  - **macOS (Apple Silicon M1–M5+ & Intel):** Native `sysctl` + `vm_stat` unified memory pool accounting (16 GB to 512 GB+) and `ioreg -c IOAccelerator` Apple Metal GPU utilization & allocated unified memory with **zero `sudo` required**.
  - **Linux (x86_64 & ARM64):** Direct `/proc/stat`, `/proc/meminfo`, `/proc/cpuinfo`, `/sys/class/hwmon` & thermal zones, `nvidia-smi` (with automatic **unified memory pool detection** for NVIDIA GB10 / DGX Spark 128 GB / Jetson where VRAM reports `[N/A]`), AMD `rocm-smi`, and Linux DRM sysfs.
  - **Scales cleanly to massive rigs:** Adaptive multi-GPU grids (1, 2, 4, 8+ GPUs) and automatic `GB` / `TB` formatting for 128 GB–2 TB+ systems.

- **Single Machine OR 0..N Mixed-OS SSH Clusters**
  - Out of the box, CoreDeck runs as a clean single-machine HUD with zero SSH boilerplate.
  - Open **`⚙ SETTINGS`** to link **any number of remote Windows, macOS, or Linux nodes** over SSH (`os_kind: "auto"` auto-detects the remote OS).
  - Each remote node uses **one persistent zero-dependency SSH stream** (no daemon or agent installation needed on remote machines) and gets its own distinct color rail (Cryo-Cyan local, Violet / Emerald / Amber / Sky / Rose remote).

- **Modular All-in-One Decks (Toggle Any Deck On/Off)**
  - **Deck 01 — Compute & Cluster:** CPU, RAM / Unified Memory Pool, 0..N GPUs, storage drives/mounts, active watched processes, 60-minute rolling sparklines, and optional remote job log tailing.
  - **Deck 02 — Codebase & CI Matrix *(optional)*:** Auto-discovers local Git repositories & worktrees (mtime-guarded for `<0.5 ms` idle checks) and pulls live GitHub PRs, Actions pipelines, and mainline commits via the `gh` CLI.
  - **Deck 03 — AI Agent Fleet *(optional)*:** Auto-detects local Codex sessions (`~/.codex/session_index.jsonl`) and reads an open JSON feed (`sessions_file`) plus optional Markdown activity logs (`activity_log_md`).
  - Disable Deck 02 and Deck 03 in **`⚙ SETTINGS`** at any time for a pure hardware & cluster HUD.

- **Designed for Everyday Usability**
  - Static, zero-jitter top status bar with fixed-width hardware readouts and clickable attention counters.
  - Crisp `75%–145%` UI zoom (`Ctrl +` / `Ctrl -` / `Ctrl 0`, `Cmd` on macOS, or top-bar buttons).
  - Live **`⚙ SETTINGS`** editor that saves straight to `config.json` and hot-reloads collectors immediately.
  - Secret redaction on AI session titles, notes, and logs (`sk-*`, `ghp_*`, `github_pat_*`, `AKIA*`, etc.).

---

## Quick Start

### Option 1: Download a Pre-Built Binary
Grab the latest archive for **Windows (`x86_64`)**, **macOS (`Apple Silicon arm64`)**, or **Linux (`x86_64`)** from the [Releases](https://github.com/Unc-Interactive/coredeck/releases) page, extract it, and run `coredeck`.

### Option 2: Build from Source (Rust 1.78+)
```bash
git clone https://github.com/Unc-Interactive/coredeck.git
cd coredeck
cargo build --release
```

On Linux, install the standard `eframe` GUI build headers first (Ubuntu/Debian):
```bash
sudo apt-get install -y libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev libgtk-3-dev
```

Run a quick CLI telemetry self-check without opening a window:
```bash
./target/release/coredeck --check-once
```

---

## Configuration

CoreDeck works with **zero configuration** on first launch. Click **`⚙ SETTINGS`** in the top bar to customize everything visually—your changes save to `config.json` next to the binary and apply live.

Ready-to-use presets are included in [`examples/`](examples/):
- [`config.example.json`](config.example.json) — Default single-machine all-in-one setup
- [`examples/config.hardware-only.json`](examples/config.hardware-only.json) — Pure hardware & cluster monitor (Code & AI decks hidden)
- [`examples/config.mixed-ai-cluster.json`](examples/config.mixed-ai-cluster.json) — Mixed-OS cluster (Local + Apple M5 Studio + Linux NVIDIA 128 GB AI node + Windows build node)

### Setting Up Remote SSH Nodes
CoreDeck uses standard OpenSSH (`ssh -o BatchMode=yes`) with key-based authentication (`~/.ssh/config` aliases or `user@host`). Make sure `ssh your-node-alias "echo ok"` succeeds without prompting for a password, then add the host in **`⚙ SETTINGS` → `+ ADD REMOTE NODE`**.

### Optional AI Agent Sessions Feed
Point `ai_fleet.sessions_file` to any JSON array of session objects (helper scripts included in [`examples/report-session.ps1`](examples/report-session.ps1) and [`examples/report-session.sh`](examples/report-session.sh)):
```json
[
  {
    "id": "agent-1",
    "tool": "claude",
    "title": "Optimize inference pipeline",
    "status": "WORKING",
    "note": "Benchmarking batch size 32",
    "pr": 42,
    "started": "2026-12-08T17:00:00Z",
    "updated": "2026-12-08T17:15:00Z"
  }
]
```

---

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `F5` | Refresh all telemetry decks immediately |
| `Ctrl/Cmd +` / `Ctrl/Cmd -` | Zoom UI up / down (`75%–145%`) |
| `Ctrl/Cmd + 0` | Reset UI zoom to `100%` |
| `Esc` | Close Settings modal or Remote Log drawer |

---

## License

[MIT](LICENSE) — Copyright (c) 2026 Unc-Interactive.
