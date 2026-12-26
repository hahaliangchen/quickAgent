<p align="center">
  <img src="docs/assets/quickagent-cover.svg" alt="QuickAgent — Think. Code. Do." width="100%">
</p>

<p align="center">
  <img src="desktop-iced/assets/icons/icon.png" alt="QuickAgent Logo" width="72" height="72">
</p>

<h1 align="center">QuickAgent</h1>

<p align="center">
  <strong>100% Rust AI-Native Desktop Workspace — Zero Electron, Zero Python.</strong><br/>
  Resumable Rust JS-VM · Executable Blueprint Knowledge Graph · Pure-CPU Causal Memory · Dual-Brain Observer · Native GPU Path-Traced 3D &amp; Studio Ecosystem
</p>

<p align="center">
  <a href="README.md"><strong>English</strong></a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="https://github.com/quickagent-lab/quickagent/releases">Releases</a> ·
  <a href="docs/architecture-v2.md">Architecture v2</a> ·
  <a href="docs/desktop-packaging.md">Desktop Packaging</a>
</p>

<p align="center">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-610k%2B%20LOC-orange?logo=rust">
  <img alt="Desktop" src="https://img.shields.io/badge/Desktop-iced%200.14%20%C2%B7%20Zero%20Electron-0ea5b7">
  <img alt="Runtime" src="https://img.shields.io/badge/Runtime-Resumable%20Rust%20JS--VM-10b981">
  <img alt="3D Engine" src="https://img.shields.io/badge/3D%20Studio-WGSL%20GPU%20Path%20Tracer-6366f1">
  <img alt="Memory" src="https://img.shields.io/badge/Memory-Blueprint%20KG%20%2B%20HermitCrab-f59e0b">
  <img alt="License" src="https://img.shields.io/badge/License-AGPL--3.0%20%7C%20Commercial-dc2626">
</p>

<h3 align="center">🎬 60-Second Launch Trailer — Think. Code. Model. Paint. Play</h3>

https://github.com/user-attachments/assets/84df99ef-478b-4878-b971-283a52ba0b6a

<p align="center">
  <img src="docs/assets/showcase/hero-overview.png" alt="QuickAgent Native Rust Desktop Overview — Dual-Brain Observer, Task Plan & Atomic Diffs" width="100%">
</p>

---

## What Makes QuickAgent Different?

Most AI coding tools are still **chat wrappers** that trade one JSON tool call per turn, dump noisy shell logs into context, and save dead Markdown notes as "memory."

**QuickAgent** is a **pure-Rust, AI-native desktop operating environment** built around five tightly integrated breakthroughs:

1. **Beyond `/goal` — Dual-Brain Autonomous Loop & External-Brain Bridge** — Single-agent `/goal` loops supervise themselves inside one noisy context and easily fall into tunnel vision or hung commands. QuickAgent upgrades this to a **true dual-brain loop**: a detached, read-only Observer daemon runs inside the Rust kernel (persisted in SQLite, surviving UI switches), reads live in-flight terminal tails and the full `user_instructions` timeline (newer overrides always beat stale turn-1 rules), catches silent stalls via a zero-token watchdog, triggers `stop_and_continue` course corrections, and compiles outcomes into executable Blueprint knowledge with undo snapshots. It also provides an **External-Brain MCP Bridge**, allowing external agents (such as Antigravity) to mount directly into QuickAgent's sidebar at zero main-LLM quota while sharing the JS-VM, Blueprint Archivist, and Observer loop.
2. **HermitCrab Code Vector Base ⇄ Executable Blueprint CodeKG** — Instead of dead `MEMORY.md` notes or heavy external vector databases, QuickAgent pairs a **full-coverage local vector base** underneath a **high-purity executable knowledge graph**:
   - **Bottom Layer — HermitCrab (`qa-hermitcrab`)**: an in-process, pure-CPU, zero-Python geometric memory & vector engine on SQLite WAL. It directly vectorizes **100% of workspace code symbols** (Rust / TypeScript / Go / Python with live `file:Lstart-Lend` coordinates) plus SQLite work/architecture/chat memories using online-evolving 64D vectors, non-diluted sparse `ReLU²` multi-hop causal recall, **active polarity/contradiction screening**, and an optional **self-asking local Teacher loop** (e.g., local Qwen4 / DeepSeek) that learns missing semantic bridges asynchronously with 0-forgetting rollback.
   - **Top Layer — Blueprint CodeKG**: stores architecture boundaries, cross-module contracts, and playbooks as **executable JavaScript classes** (`.quickagent/blueprint/modules/**/*.js`), parsed by SWC AST into a **UE-style interactive node canvas** and mounted as `bp.<namespace>.<Class>` SDKs. Blueprint nodes bind bidirectionally onto HermitCrab's code vectors — **top-down** hits auto-hydrate exact live source line numbers (`resolved_anchors`), while **bottom-up** code hits traverse into Blueprint rules and automatically report unindexed `blueprint_blind_spots` for self-healing.
3. **Context-as-Code v2 (Resumable Rust JS-VM)** — Agents orchestrate parallel file reads, filtering, atomic batch edits, structured verification, and visual inspection in clean modern JavaScript (`Promise.all`, `async/await`, `@virtual` isolated sub-frames). When hitting I/O or approval gates, the VM snapshots heap & stack to SQLite and resumes without replaying side effects — achieving **99.6%+ KV-Cache hit rates** in real multi-hour builds.
4. **Built-in Pure-Rust 3D Studio (AI-Native Blender Alternative + GPU Path Tracer)** — Not a wrapper around Blender or Three.js. `qa-3d-core` + `qa-3d-renderer` (~28k+ LOC Rust + WGSL) delivers a native real-time PBR viewport, progressive/offline **WGSL GPU Path Tracer + Denoiser**, HDRI/MIS lighting, SSAO, bloom, booleans, bevel, Catmull-Clark subdivision, deformers, node graphs, timeline, skeletal rig, physics, and GLB/OBJ I/O. Built specifically for AI co-modeling with **13 semantic element selectors** (`top`, `bottom`, `sides`, `outer_rim`, `sharp_edges`, `largest_face`, etc. — no raw index guessing) and a **whole-scene deterministic geometry linter & BVH assembly contact graph** (`studio3d__lint_scene` catching non-watertight shells, floating parts, floor sinking, and interpenetration in milliseconds).
5. **Zero-Electron Native Desktop & 10-in-1 Studio Ecosystem** — Built natively on `iced 0.14` (`desktop-iced`), bundling a native code editor (`qa-editor-core`), LSP (`qa-lsp`), terminal (`qa-terminal`), DB-to-code lineage diagnosis, zero-dependency Office suite (Word/Excel/PPT/PDF), Design Studio, Medical DICOM Studio, and even a **60fps pure-Rust tri-core retro console (FC/NES + GBA + FBNeo arcade with xBRZ 4× & 1P–4P netplay)**.

---

## Native Workbenches & Studio Ecosystem

QuickAgent treats every domain as a **first-class native Studio** that both humans and AI agents can manipulate side by side:

| Category | Built-in Studios & Workbenches | Highlights |
| --- | --- | --- |
| **3D & Creative** | **3D Studio** (`qa-3d-core`, `qa-3d-renderer`)<br/>**Design Studio** (`qa-plugin-design`) | Pure-Rust modeling (boolean, bevel, lathe, bend/taper, Catmull-Clark, **13 semantic face/edge selectors**), **BVH scene lint & contact graph**, node graphs, skeletal rig, physics, timeline, WGSL GPU path tracer & denoiser; interactive vector & illustration studio. |
| **Memory & Architecture** | **HermitCrab Vector Base** (`qa-hermitcrab`)<br/>**Blueprint CodeKG** (`blueprint`)<br/>**Observer Daemon** (`observer_daemon`) | Bottom-layer pure-CPU code symbol vectors (live `file:Lstart-Lend`) + SQLite work/chat memories + local Teacher LLM self-asking; top-layer UE-style interactive knowledge graph canvas + executable JS classes + bidirectional bindings & blind-spot detection; dual-brain autonomous supervision. |
| **Engineering & Infra** | **Code Editor + LSP + Terminal**<br/>**Git Workbench** · **Database Studio** · **SSH Workbench** | 4-language symbol & call-flow index (Rust/TS/Go/Python); commit graph & staging UI; **DB-to-code schema lineage & dirty-data diagnosis graph** (pinpointing drift, zombie columns & exact source lines); live SSH terminal ring-buffer + SFTP + idle-timeout guard. |
| **Office & Documents** | **Word** · **Excel** · **PowerPoint** · **PDF** · **Markdown** | **100% self-built Office suite (Zero LibreOffice / Zero MS Office)** — native viewing, structured editing, and live AI co-authoring without external office dependencies or broken markdown dumps. |
| **Vertical & Native Host Proof** | **Medical Studio** (`qa-plugin-medical`)<br/>**Tri-Core Retro Console** (`qa-plugin-nes`)<br/>**Open Plugin & JS-VM Ecosystem** | Proving the native Rust host's headroom: 16-bit HU DICOM medical imaging studio, a **60fps pure-Rust tri-core retro console (FC/NES + GBA + FBNeo arcade · xBRZ 4× · 1P–4P netplay & mobile web gamepad)**, plus an open plugin/MCP SDK and reusable Rust JS-VM (`qa-agent-vm`) adopted by real-world community projects such as [**Maiyulao CAD (`maiyulao-cad`)**](https://github.com/daugf2527/maiyulao-cad). |

### Visual Tour

| 3D Studio (Pure-Rust WGSL PBR & GPU Path Tracer) | Blueprint CodeKG (UE-Style Interactive Canvas) |
| :---: | :---: |
| ![3D Studio](docs/assets/showcase/studio-3d.png) | ![Blueprint Workbench](docs/assets/showcase/workbench-blueprint.png) |
| **DB-to-Code Lineage & Dirty-Data Diagnosis Graph** | **10-in-1 Native Studio Ecosystem** |
| ![DB Diagnosis Graph](docs/assets/showcase/studio-db-diagnosis.png) | ![Studio Ecosystem](docs/assets/showcase/studio-office.png) |
| **Git Workbench & Commit Graph** | **AI SSH Workbench & SFTP Browser** |
| ![Git Workbench](docs/assets/showcase/workbench-dev.png) | ![SSH Workbench](docs/assets/showcase/workbench-ssh.png) |
| **Design Studio (Vector & Illustration)** | **Native Host Proof: 60fps Tri-Core Retro Console (FC/GBA/FBNeo)** |
| ![Design Studio](docs/assets/showcase/studio-design.png) | ![Retro Console Studio](docs/assets/showcase/studio-nes.png) |

---

## QuickAgent vs. Traditional AI Tools — Where Every Pillar Wins

| Capability | Traditional AI Agents & Toolchains | QuickAgent (100% Rust AI-Native Workspace) |
| --- | --- | --- |
| **Autonomous Loop** | **Single-agent `/goal` loops**: same agent judges itself inside a polluted context; falls into tunnel vision, waits blindly on hung commands, or clings to stale turn-1 rules | **Beyond `/goal` — Dual-Brain Kernel Observer**: independent read-only Rust daemon (SQLite-persisted); inspects `in_flight_tools` live terminal tails & full `user_instructions` timeline; zero-token stall watchdog + auto `stop_and_continue` course correction |
| **Long-Term Memory & Knowledge** | **Dead `MEMORY.md` or external Python/Vector-DB RAG**: static text chunks, heavy DB/embedding setup, softmax dilution, blindly injects contradictory old & new rules together | **HermitCrab Code Vector Base ⇄ Executable Blueprint CodeKG**: in-process pure-CPU vector base covers **100% of code symbols (`file:Lstart-Lend`) + SQLite memories** with sparse `ReLU²` multi-hop recall, **active contradiction detection**, and optional local Teacher LLM; top-layer **executable JS classes** (`bp.<ns>.<Class>`) bind bidirectionally to vectors with automatic blind-spot reporting |
| **Tool Orchestration & Cost** | **One JSON call per turn**: fragmented round-trips, dumps whole files & 500-line shell noise into context, breaks KV-Cache, high token bills | **Context-as-Code v2 (Resumable Rust JS-VM)**: writes modern JS (`Promise.all`, `@virtual` isolated sub-frames), snapshots heap/stack to SQLite across I/O/approvals, lazy `ResourceHandle` slicing, append-only prefix → **99.6%+ real KV-Cache hit rate** |
| **Desktop & UI Runtime** | **Heavy Electron / browser wrappers**: high memory overhead, slow startup, disconnected web tabs for chat vs. editors vs. tools | **Zero-Electron Native Desktop (`iced 0.14`)**: single native Rust workspace integrating chat, code editor (`qa-editor-core`), LSP (`qa-lsp`), terminal (`qa-terminal`), and all domain Studios in one responsive UI |
| **3D Modeling & Rendering** | **Brittle `bpy` scripts on ~1 GB Blender or headless-only CLI tools**: no native interactive viewport, GPU path tracing, rig, or physics in the same workspace | **Built-in Pure-Rust 3D Studio (Zero Blender)**: native PBR viewport + **WGSL GPU Path Tracer & Denoiser**, **13 semantic face/edge selectors** (`select_semantic`), **BVH whole-scene lint & assembly contact graph** (`lint_scene`), booleans/bevel/Catmull-Clark/deformers, node graphs, timeline, skeletal rig & physics — human- and AI-editable side by side |
| **Office & Documents** | **Depends on LibreOffice / MS Office / Python scripts**, or outputs broken Markdown with zero visual fidelity | **100% Self-Built Native Office Suite (Zero LibreOffice / Zero MS Office)**: native structured reading, editing, and live visual co-authoring for **Word, Excel, PowerPoint, PDF & Markdown** |
| **Safety, Ops & Extensibility** | **Unconstrained raw shell + thin plugins**: fragile bash/SSH hangs, no transactional undo, plugins limited to basic text tools | **69 Typed Host Tools + High-Headroom Native SDK**: atomic cross-file `apply_edits` with per-turn undo, `bwrap` sandbox, **DB-to-code lineage diagnosis**, SSH live ring-buffer + `idle_timeout_secs` guard, Medical DICOM Studio, **60fps tri-core retro console (FC/GBA/FBNeo)**, and External-Brain MCP bridge |

---

## Deep Dive: How Context-as-Code v2 Works

Instead of bouncing back and forth one JSON call at a time, QuickAgent writes concise JavaScript that executes inside its resumable Rust JS-VM:

```js
// Parallel reads, lazy handles (zero full-file context flooding), and structured verification in one turn
await plan.set({ steps: [
  { id: "inspect", title: "Inspect module wiring", status: "in_progress" },
  { id: "verify",  title: "Run structured checks", status: "pending" },
]});

const [a, b] = await Promise.all([
  io.promises.read({ path: "src/tools/tool_registry.rs" }),
  io.promises.read({ path: "src/runtime/single_agent.rs" }),
]);
a.grep(/ToolSpec/); // Lazy ResourceHandle — slices on demand instead of dumping thousands of lines

const check = await verify.check({ include_tests: true });
({ ok: check.ok, errors: check.diagnostics });
```

### Designed for KV-Cache Economics (99.6%+ Cache Hit Rate)
- **Immutable Prefix + Single-Step `EPHEMERAL_PEEK`**: Historical steps remain byte-for-byte append-only; detailed file views appear only in the trailing ephemeral window.
- **Idle-TTL Soft Folding**: Old turns are folded only after provider-side short-term cache naturally expires, never invalidating a hot cache mid-session.
- **Native Dual-Protocol Gateway**: First-class support for OpenAI Responses API (encrypted reasoning replay) and Anthropic Messages API (sliding 4-breakpoint `cache_control`, real-time USD/CNY cost tracking).
- **69 Strongly Typed Host Tools**: `io.*` (atomic cross-file `apply_edits` with rollback), `verify.*` (argv-only structured diagnostics for Rust/TS/Go/Python), `browser.*` + `vision.*` (CDP visual QA), `git.*`, `plan.*`, `code_index.*`, and `blueprint.*`.
- **Battle-Tested Beyond QuickAgent**: QuickAgent's embedded Rust JS-VM (`qa-agent-vm`) is also adopted in the wild by [**Maiyulao CAD (`maiyulao-cad`)**](https://github.com/daugf2527/maiyulao-cad) to power AI-driven pure-Rust CAD workflows.

---

## Real-World Self-Hosting Benchmarks

All runs below are real engineering sessions of **QuickAgent refactoring, developing, and verifying its own codebase** (not synthetic benchmarks):

| Real-World Task | Model | Scale & Duration | Cache Hit & Actual Cost | Outcome |
| --- | --- | --- | --- | --- |
| **109k LOC Rust 3-Phase Self-Refactor**<br/>(`ToolRegistry` + 4 Facades + 7 Domains) | `gpt-6.2-sol` | 3 turns · 34.7 min · 93 steps · 968 tool calls | **94.6%–95.3%** hit<br/>Total **\$3.10 USD** | Root files 75 → 1, **1,124/1,124** tests green, **0 warnings** |
| **Full-Stack Tooling Suite Build**<br/>(`browser` + `verify` + `plan` + `git` + `apply_edits`) | `gpt-6.2-sol` | 37.0 min · 121 steps · 450 tool calls | **94.0%** hit<br/>Total **\$3.95 USD** | +2,665 LOC net, 1,117 tests green, light/dark Chrome visual QA passed |
| **Feature Dev + Dead-Code Cleanup + UI Polish**<br/>(Attachments, `vision.register_image`, -1,429 dead LOC) | `deepseek-flash` | 2h continuous · 363 requests · 49.6M tokens | **99.58%–99.83%** hit<br/>Total **¥2.12 CNY** | All tests green, warnings 58 → 0, converged in 2 visual self-review passes |

> *Note: Model names in the table (`gpt-6.2-sol`, `deepseek-flash`) are the exact provider route aliases configured in the local QuickAgent gateway during those sessions.*

---

## Supported Model Providers (Cloud & Local)

QuickAgent works out of the box with both cloud APIs and self-hosted local inference — configure separate dedicated routes for **Main Agent**, **Sub-Agent**, **Blueprint Archivist**, **Observer**, and **HermitCrab Teacher** right inside **Settings → Dedicated Models**:
- **Cloud Protocols**: OpenAI Responses & Chat Completions API, Anthropic Messages API (with sliding 4-breakpoint prompt caching), DeepSeek, and any OpenAI-compatible gateway.
- **Local / Self-Hosted**: Ollama, vLLM, LM Studio, llama.cpp, or internal LAN endpoints (e.g., local Qwen4 / DeepSeek models — keyless HTTP supported).
- **External-Brain MCP Mode**: Connect Antigravity or external MCP agents directly to QuickAgent's live workspace (`qa_ext_*`) with zero QuickAgent main-LLM token usage.

---

## Quick Start

### Option 1: Prebuilt Desktop Releases (Recommended)

Download prebuilt installers for **Windows (`.exe` / `.zip`)**, **macOS (`.dmg`)**, or **Linux (`.deb` / `.tar.gz`)** from [GitHub Releases](https://github.com/quickagent-lab/quickagent/releases).

### Option 2: Run Native Rust Desktop from Source (`desktop-iced`)

Requires Rust (`edition 2024` toolchain) and at least 20 GiB free disk space for full release builds.

```bash
# Run the native iced desktop app
cargo run --manifest-path desktop-iced/Cargo.toml --bin quickagent-iced --release

# Optional: enable the experimental HermitCrab pure-CPU geometric memory engine
cargo run --manifest-path desktop-iced/Cargo.toml --bin quickagent-iced --release --features experimental-smart-search
```

### Option 3: Build Cross-Platform Installers

See [docs/desktop-packaging.md](docs/desktop-packaging.md) for full prerequisites (and optional `scripts/bundle-all-plugins.*` for bundled Office webviews):

```bash
# macOS (.dmg) / Linux (.tar.gz + .deb)
./package.sh                 # add --smart-search to include HermitCrab

# Windows (Inno Setup .exe + portable .zip)
.\package.cmd                # add -IncludeSmartSearch to include HermitCrab
```

### Option 4: Headless Server + Web Workbench

```bash
npm --prefix frontend ci
npm --prefix frontend run build
cargo run --release --bin codex-workspace-mcp
```

Open **http://127.0.0.1:41201/agent** and configure your model provider & API key in Settings.

<details>
<summary><strong>Environment Variables &amp; Test Commands</strong></summary>

| Variable | Default | Description |
| --- | --- | --- |
| `WORKSPACE_ROOT` | Current directory | Default task workspace root |
| `AGENT_BIND` | `127.0.0.1:41201` | HTTP/SSE Agent & Web Workbench bind address |
| `MCP_BIND` | `127.0.0.1:41200` | MCP server bind address (`/mcp`) |
| `GROW_CONFIG_DIR` | `~/.config/grow` | Local model routing, credentials, and parameter config |
| `AGENT_WEB_DIR` | `frontend/dist` | Static web frontend bundle directory |

```bash
# Core backend tests
cargo check --bin codex-workspace-mcp --tests
cargo test --lib -- --test-threads=2

# Native iced desktop check & headless UI verification
cargo check --manifest-path desktop-iced/Cargo.toml --tests
```

</details>

---

## Workspace Architecture (~611k LOC Rust)

```text
quickAgent/
├── desktop-iced/           # Native Rust Desktop UI (iced 0.14, ~355k LOC) + editor/LSP/terminal/office crates
├── src/                    # Core Agent Backend (~152k LOC): runtime, context, tools (69), model, media, server
├── crates/
│   ├── qa-agent-vm/        # Resumable, snapshottable Rust JS-VM (~30k LOC, SWC frontend)
│   ├── qa-3d-core/         # Pure-Rust 3D modeling, nodes, rig, physics, animation (~22.6k LOC)
│   ├── qa-3d-renderer/     # Real-time PBR + WGSL GPU Path Tracer, Denoiser, SSAO (~5k LOC)
│   ├── qa-plugin-design/   # Native Design & Drawing Studio (~12.7k LOC)
│   ├── qa-code-index/      # Rust / TypeScript / Go / Python symbol & call-flow index (~11.2k LOC)
│   ├── qa-plugin-nes/      # Pure-Rust 60fps Tri-Core Retro Console (FC/GBA/FBNeo · ~9.5k LOC)
│   ├── qa-plugin-medical/  # Medical Imaging Studio (~5.6k LOC)
│   ├── qa-hermitcrab/      # In-process pure-CPU code vector base & causal memory engine (~4.9k LOC)
│   └── qa-plugin-ssh/      # Managed SSH Workbench with live ring-buffer & idle guard (~3.3k LOC)
├── bundled_plugins/        # Word, Excel, PowerPoint, PDF, Markdown, DB studio bundles
└── quickagent-bridge/      # Shared native bridge between desktop-iced and core runtime
```

---

## Security & Permission Boundaries

QuickAgent enforces 5 permission levels (`ReadOnly` / `WorkspaceWrite` / `Ask` / `AutoReview` / `FullAccess`):
- **Transactional Undo & Workspace Guard**: Native file writes, renames, atomic multi-file edits, and deletions are logged in `workspace_changes` for one-click per-turn undo, blocking escapes outside the workspace root or into `.git`.
- **Process Sandboxing**: Linux `WorkspaceWrite` runs child commands inside **bubblewrap (`bwrap`)**; on Windows, use built-in typed host tools (`io` / `verify` / `git` / `browser`) with `Ask` approval mode.

---

## Documentation

- [Architecture Design v2](docs/architecture-v2.md) — Context-as-Code v2, 7 domains, 4 runtime facades, `ToolRegistry`
- [Agent Program Language Guide](docs/agent-program.md) — JS-VM syntax, `@virtual` / `@module`, host library contracts
- [Agent Design Guide](docs/agent-design-guide.md) — Full design principles and invariants
- [Desktop Packaging Guide](docs/desktop-packaging.md) — Windows / macOS / Linux installer builds
- [Skill & Plugin Packages](docs/skill_packages.md) — Building external studios and custom host tools
- [Kylin ARM64 Environment](docs/kylin-arm64-environment.md) — ARM64 Docker toolchain & deployment notes

---

## Roadmap & Contributing

- **Near-Term Focus**: Standalone modular packaging for vertical studios (AI 3D Studio, Blueprint + HermitCrab Memory Server), richer 3D sculpting & UV workflows, and multi-workspace cloud sync.
- **Contributing**: Issues, bug reports, studio plugin ideas, and PRs are welcome! Please run `cargo test` and keep every `desktop-iced/src/` file under 2,000 lines before opening a PR. If QuickAgent helps your workflow, consider giving the repo a ⭐!

---

## Acknowledgments

QuickAgent's architecture, testing, and UI refinement were co-built with **Google Gemini (Antigravity)**, **DeepSeek**, **OpenAI Codex**, and **Claude**, with the full evolution preserved in Git history.

---

## License (Dual License)

**Copyright © 2026 [hahaliangchen](https://github.com/hahaliangchen). All rights reserved.**

This repository is dual-licensed under **GNU AGPL-3.0 + Commercial License**:
- **Open Source**: Licensed under [LICENSE](LICENSE) (GNU AGPL-3.0) and [NOTICE](NOTICE). Any modified version deployed over a network or as a service must release its corresponding source code under AGPL-3.0 and preserve copyright notices.
- **Commercial / Closed-Source**: For proprietary integration, white-labeling, or enterprise deployments exempt from AGPL-3.0 obligations, see [COMMERCIAL-LICENSE.md](COMMERCIAL-LICENSE.md).
