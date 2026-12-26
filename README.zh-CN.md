<p align="center">
  <img src="docs/assets/quickagent-cover.svg" alt="QuickAgent — Think. Code. Do." width="100%">
</p>

<p align="center">
  <img src="desktop-iced/assets/icons/icon.png" alt="QuickAgent Logo" width="72" height="72">
</p>

<h1 align="center">QuickAgent</h1>

<p align="center">
  <strong>100% Rust 打造的 AI-Native 桌面工作台 —— 零 Electron、零 Python。</strong><br/>
  可挂起 Rust JS 虚拟机 · 可执行蓝图知识图谱 · 寄居蟹纯 CPU 因果记忆 · 双脑常驻观察者 · 内置 GPU 路径追踪 3D 与原生 Studio 生态
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md"><strong>简体中文</strong></a> ·
  <a href="https://github.com/quickagent-lab/quickagent/releases">下载安装包</a> ·
  <a href="docs/architecture-v2.md">架构设计文档 v2</a> ·
  <a href="docs/desktop-packaging.md">桌面端打包说明</a>
</p>

<p align="center">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-610k%2B%20LOC-orange?logo=rust">
  <img alt="Desktop" src="https://img.shields.io/badge/Desktop-iced%200.14%20%C2%B7%20Zero%20Electron-0ea5b7">
  <img alt="Runtime" src="https://img.shields.io/badge/Runtime-Resumable%20Rust%20JS--VM-10b981">
  <img alt="3D Engine" src="https://img.shields.io/badge/3D%20Studio-WGSL%20GPU%20Path%20Tracer-6366f1">
  <img alt="Memory" src="https://img.shields.io/badge/Memory-Blueprint%20KG%20%2B%20HermitCrab-f59e0b">
  <img alt="License" src="https://img.shields.io/badge/License-AGPL--3.0%20%7C%20Commercial-dc2626">
</p>

<h3 align="center">🎬 60 秒官方演示片 — 思考 · 编程 · 3D 建模 · 绘画 · 复古街机（100% Rust）</h3>

https://github.com/user-attachments/assets/84df99ef-478b-4878-b971-283a52ba0b6a

<p align="center">
  <img src="docs/assets/showcase/hero-overview.png" alt="QuickAgent 纯 Rust 原生桌面工作台 — 双脑观察者、任务计划与原子级 Diff" width="100%">
</p>

---

## QuickAgent 有何不同？

大多数 AI Coding 工具至今仍是**聊天套壳**：读一个文件调一次模型、把几百行终端噪音直接塞进上下文、用静态 Markdown 当“记忆”。

**QuickAgent** 是一套 **100% 纯 Rust 构建的 AI 原生桌面操作系统级工作台**，由五大深度耦合的核心能力驱动：

1. **超越 `/goal` 的双脑自主循环与外部大脑桥接（`Observer` + `External-Brain`）** — 单 Agent `/goal` 循环在越来越长的上下文里“自己监督自己”，极易陷入思维隧道、死等卡死命令或被旧轮规则误导。QuickAgent 将其升级为**真正的双脑自治**：独立只读观察者常驻 Rust 后端内核（SQLite 持久化，关窗/切端不丢状态），直接穿透读取运行中工具的实时终端尾部与完整 `user_instructions` 时间线（最新授权自动覆盖旧约束），配合零 Token 静默看门狗抓死等并触发 `stop_and_continue` 自动纠偏，轮末确定性归档蓝图（附 Undo 快照）。同时提供 **External-Brain 双向 MCP 桥接**，支持把 Antigravity 等外部大脑零主模型配额直接挂载进 QuickAgent 侧边栏，共享 JS 虚拟机、蓝图归档与观察者闭环。
2. **寄居蟹代码向量底座 ⇄ 可执行蓝图知识图谱（HermitCrab × Blueprint CodeKG）** — 告别“死文本笔记”和笨重的外置向量数据库，采用**底层全量向量库 + 顶层高纯度可执行图谱**的双向架构：
   - **底层 · 寄居蟹向量底座（`qa-hermitcrab`）**：进程内纯 Rust、纯 CPU、零 Python 的增量几何记忆与向量引擎（SQLite WAL）。直接向量化**全仓 100% 源码符号**（Rust / TypeScript / Go / Python，自带精确 `file:Lstart-Lend` 实时行号）以及 SQLite 工作/架构/碎聊天记忆，支持无 Softmax 稀释的稀疏 `ReLU²` 多跳因果召回、**主动极性冲突拦截**，并支持配置本地开源小模型作为**自问自答老师**（如内网 Qwen4 / DeepSeek），低置信时异步补课、零遗忘本地自验后入库。
   - **顶层 · 蓝图代码知识图谱（Blueprint CodeKG）**：用**合法的可执行 JavaScript 类**表达模块边界、跨模块契约与演进决策（`.quickagent/blueprint/modules/**/*.js`），经 SWC AST 解析为 **UE 风格可交互蓝图画布**并自动挂载为 `bp.<namespace>.<Class>` SDK。蓝图节点与底层寄居蟹代码向量**双向绑定**：**自顶向下**命中蓝图自动实时注水精确源码行号（`resolved_anchors`），**自底向上**命中代码向量直接回溯所属蓝图约束，并自动上报尚未入图的 `blueprint_blind_spots` 驱动图谱自愈。
3. **Context-as-Code v2（可挂起快照 Rust JS 虚拟机）** — AI 直接编写现代 JavaScript（`Promise.all` 真并发、`async/await`、`@virtual` 隔离并发子帧）在自研 Rust JS-VM 中一口气编排并发读写、过滤、原子编辑与结构化测试；遇到宿主 I/O 或审批自动快照堆与栈帧到 SQLite，恢复时不重放副作用，实测长会话 **KV-Cache 命中率高达 99.6%+**。
4. **内置纯 Rust 3D Studio（AI 原生建模工厂 + WGSL GPU 路径追踪）** — 不是 Blender 或 Three.js 的套壳。`qa-3d-core` + `qa-3d-renderer`（2.8 万+ 行 Rust + WGSL）提供原生实时 PBR 视口、**WGSL GPU 路径追踪与去噪器**、HDRI/MIS 光照、SSAO、泛光、布尔/倒角/Catmull-Clark/变形器、节点图、时间轴、骨骼绑定、物理模拟及 GLB/OBJ 导入导出；专为 AI 协同建模内置 **13 种语义选面/选边选择器**（`select_semantic`：`top`/`bottom`/`sides`/`outer_rim`/`sharp_edges`/`largest_face` 等，告别猜面/边整数编号）与**整场确定性几何体检及 BVH 装配接触图**（`studio3d__lint_scene`，毫秒级抓出非水密、悬空孤件、穿地与穿模）。
5. **零 Electron 原生桌面与 10 合 1 原生 Studio 生态** — 基于 `iced 0.14` 原生构建（`desktop-iced`），内置原生代码编辑器（`qa-editor-core`）、LSP（`qa-lsp`）、终端（`qa-terminal`）、库-码联合诊治图、零外部依赖 Office 全家桶、绘图设计台、医疗 DICOM 工作台，乃至 **60fps 纯 Rust 三核复古游戏机（FC 红白机 + GBA 掌机 + FBNeo 街机 · xBRZ 4× · 1P~4P 联机）**。

---

## 内置工作台与原生 Studio 矩阵

在 QuickAgent 里，每个专业领域都是一个**人类与 AI 可同屏实时协作的原生 Studio**：

| 分类 | 内置工作台与 Studio | 核心能力 |
| --- | --- | --- |
| **3D 与创意设计** | **3D Studio**（`qa-3d-core`, `qa-3d-renderer`）<br/>**Design Studio**（`qa-plugin-design`） | 纯 Rust 建模（布尔、倒角、旋转成形、弯曲/锥化、Catmull-Clark、**13 种语义选面/选边选择器**）、**BVH 整场体检与装配接触图**、节点图、骨骼、物理、时间轴、WGSL GPU 路径追踪与去噪；交互式矢量与插画设计工作台。 |
| **记忆与自主架构** | **寄居蟹向量底座**（`qa-hermitcrab`）<br/>**蓝图知识图谱**（`blueprint`）<br/>**内核观察者**（`observer_daemon`） | 底层纯 CPU 全仓代码符号向量（实时 `file:Lstart-Lend` 行号）+ SQLite 工作/碎聊天记忆 + 本地老师模型异步补课；顶层 UE 风格交互式蓝图画布 + 可执行 JS 知识类 + 双向向量绑定与盲区自愈；双脑自主监工。 |
| **研发与基础设施** | **原生编辑器 + LSP + 终端**<br/>**Git 工作台** · **数据库工作台** · **SSH 工作台** | Rust/TS/Go/Python 四语言符号与调用流索引；提交图谱与暂存管理；**库-码联合血缘与脏数据诊治图**（自动定位漂移表、僵尸列与源码精确行号）；带实时环形缓冲、SFTP 与静默超时兜底的 SSH 运维。 |
| **Office 与文档套件** | **Word** · **Excel** · **PowerPoint** · **PDF** · **Markdown** | **100% 自研原生 Office 套件（零 LibreOffice / 零 MS Office 依赖）**——免装任何第三方办公软件，支持文档/表格/演示文稿/PDF 的结构化读写与实时可视化协作预览。 |
| **垂直领域与宿主性能实证** | **医疗影像工作台**（`qa-plugin-medical`）<br/>**三核复古游戏机**（`qa-plugin-nes`）<br/>**开放插件与 JS-VM 生态** | 证明纯 Rust 原生插件宿主的性能上限：16-bit HU 专业医疗 DICOM 影像工作台、内置 **60fps 纯 Rust 三核复古游戏机（FC 红白机 + GBA 掌机 + FBNeo 街机 · xBRZ 4× · 1P~4P 联机与手机网页手柄）**，以及开放插件/MCP 与可复用 Rust JS-VM（`qa-agent-vm`）生态——已被社区热门项目 [**卖鱼佬 CAD（`maiyulao-cad`）**](https://github.com/daugf2527/maiyulao-cad) 采用。 |

### 界面实拍预览

| 3D Studio（纯 Rust WGSL PBR 与 GPU 路径追踪） | 蓝图知识图谱（UE 风格交互式画布） |
| :---: | :---: |
| ![3D Studio](docs/assets/showcase/studio-3d.png) | ![蓝图工作台](docs/assets/showcase/workbench-blueprint.png) |
| **库-码联合体检与脏数据诊治图** | **10 合 1 原生创作台矩阵** |
| ![库码诊治图](docs/assets/showcase/studio-db-diagnosis.png) | ![创作台矩阵](docs/assets/showcase/studio-office.png) |
| **Git 研发工作台与提交图谱** | **AI SSH 远程终端与 SFTP 浏览器** |
| ![Git 工作台](docs/assets/showcase/workbench-dev.png) | ![SSH 工作台](docs/assets/showcase/workbench-ssh.png) |
| **Design Studio（矢量与插画设计台）** | **原生宿主实证：60fps 纯 Rust 三核复古游戏机** |
| ![Design Studio](docs/assets/showcase/studio-design.png) | ![复古游戏机](docs/assets/showcase/studio-nes.png) |

---

## 全面对比：QuickAgent 每一项核心能力胜在哪里？

| 核心维度 | 传统 AI Agent 与工具链 | QuickAgent（100% Rust AI 原生桌面工作台） |
| --- | --- | --- |
| **自主任务循环** | **常规 `/goal` 单 Agent 循环**：在被污染的长上下文里“自己审自己”，易陷思维隧道、干等卡死命令或拿旧轮约束误判 | **超越 `/goal` 的双脑内核观察者**：独立只读观察者常驻 Rust 内核（SQLite 持久化）；穿透查看 `in_flight_tools` 实时终端尾部与完整 `user_instructions` 时间线；零 Token 静默看门狗 + 自动 `stop_and_continue` 纠偏续跑 |
| **长期记忆与知识** | **死文本 `MEMORY.md` 或外挂 Python/向量库 RAG**：仅存死片段、部署笨重、Softmax 平均稀释，且会把矛盾的新旧规则一起喂给模型 | **寄居蟹代码向量底座 ⇄ 可执行蓝图 CodeKG**：进程内纯 CPU 向量底座全覆盖 **100% 源码符号（实时行号）+ SQLite 工作/碎聊天记忆**，稀疏 `ReLU²` 多跳召回 + **主动极性冲突拦截** + 本地老师模型异步补课；顶层**可执行 JS 类**（`bp.<ns>.<Class>`）与底层向量双向绑定并自动上报蓝图盲区 |
| **工具编排与成本** | **一来一回 JSON 调工具**：步数碎、整文件与 500 行构建噪音直塞上下文、反复击穿 KV-Cache、Token 账单暴涨 | **Context-as-Code v2（可挂起 Rust JS-VM）**：用现代 JS（`Promise.all`、`@virtual` 隔离并发帧）一口气编排，I/O 与审批断点快照到 SQLite 不重放，懒加载 `ResourceHandle` + 不可变前缀 → **实测 99.6%+ KV-Cache 命中率** |
| **桌面架构与性能** | **臃肿的 Electron / 网页套壳**：内存占用高、启动慢，聊天、编辑器、终端与各业务工具割裂在不同页面 | **零 Electron 纯 Rust 原生桌面（`iced 0.14`）**：单一原生工作台无缝融合对话、原生代码编辑器（`qa-editor-core`）、LSP（`qa-lsp`）、终端（`qa-terminal`）与全套专业 Studio |
| **3D 建模与渲染** | **写脆弱 `bpy` 脚本调 ~1 GB Blender，或纯无头 CLI**：缺少同屏实时视口、GPU 路径追踪、骨骼与物理协同编辑 | **内置纯 Rust 3D Studio（零 Blender 依赖）**：原生实时 PBR 视口 + **WGSL GPU 路径追踪与去噪**、**13 种语义选面/选边选择器**（`select_semantic`）、**BVH 整场几何体检与装配接触图**（`lint_scene`）、布尔/倒角/细分/变形器、节点图、时间轴、骨骼与物理，人与 AI 同屏实时共创 |
| **Office 与文档** | **依赖 LibreOffice / MS Office / Python 脚本**，或只吐残缺 Markdown，排版全毁 | **100% 自研原生 Office 套件（零 LibreOffice / 零 MS Office）**：免装任何外部办公软件，直接结构化读写并实时可视化预览 **Word / Excel / PPT / PDF / Markdown** |
| **运维安全与扩展上限** | **裸 Shell 拼命令 + 弱文本插件**：SSH 容易静默死等、缺原子撤销，插件只能做简单文本工具 | **69 个强类型宿主工具 + 高性能原生插件宿主**：跨文件原子 `apply_edits` 与按轮撤销、`bwrap` 沙箱、**库-码联合诊治图**、SSH 实时环形缓冲与 `idle_timeout_secs` 兜底、医疗影像、**60fps 三核复古游戏机（FC/GBA/FBNeo）**与 External-Brain 外部大脑桥接 |

---

## 核心原理解析：Context-as-Code v2

在这里，AI 不再被几十个碎片化 JSON 工具调用绑住手脚，而是在可挂起 Rust JS 虚拟机里直接写出干净的现代 JavaScript 编排整段工作流：

```js
// 一段代码并发读多文件、懒加载切片、结构化校验，零碎片往返
await plan.set({ steps: [
  { id: "inspect", title: "排查模块引用", status: "in_progress" },
  { id: "verify",  title: "运行结构化校验", status: "pending" },
]});

const [a, b] = await Promise.all([
  io.promises.read({ path: "src/tools/tool_registry.rs" }),
  io.promises.read({ path: "src/runtime/single_agent.rs" }),
]);
a.grep(/ToolSpec/); // 懒加载 ResourceHandle，按需切片绝不把整文件糊进上下文

const check = await verify.check({ include_tests: true });
({ ok: check.ok, errors: check.diagnostics });
```

### 为 KV-Cache 经济性而生（实测 99.6%+ 缓存命中）
- **不可变前缀 + 单步临时观察区（`EPHEMERAL_PEEK`）**：历史步骤严格 Append-Only，细看内容只出现在末尾单步窗口，多轮迭代前缀字节级稳定。
- **空闲 TTL 经济软折**：仅在服务端短时缓存自然过期后才折叠旧轮次，绝不在热缓存期破坏前缀。
- **双协议原生网关**：同时支持 OpenAI Responses API（加密 reasoning 跨步回放）与 Anthropic Messages API（滑动 4 断点 `cache_control` 与人民币/美元实时计费）。
- **69 个强类型宿主工具**：`io.*`（支持跨文件原子预检与回滚的 `apply_edits`）、`verify.*`（Rust/TS/Go/Python 纯 `argv` 结构化诊断）、`browser.*` + `vision.*`（CDP 视觉闭环）、`git.*`、`plan.*`、`code_index.*` 与 `blueprint.*`。
- **真实外部项目实战验证**：QuickAgent 自研的纯 Rust JS 虚拟机（`qa-agent-vm`）也已被社区开源项目 [**卖鱼佬 CAD（`maiyulao-cad`）**](https://github.com/daugf2527/maiyulao-cad) 采用，用于驱动 AI 化纯 Rust CAD 工作流。

---

## 真实自举工程实战记录

以下均为 QuickAgent **自己开发、重构并验收自己代码库**的真实运行数据（非合成基准）：

| 实战任务 | 使用模型 | 规模与耗时 | 缓存与实付成本 | 结果 |
| --- | --- | --- | --- | --- |
| **10.9 万行 Rust 三阶段自重构**<br/>（`ToolRegistry` + 四大门面 + 7 域归位） | `gpt-6.2-sol` | 3 轮 · 34.7 分钟 · 93 步 · 968 次工具调用 | **94.6%–95.3%** 命中<br/>总计 **\$3.10 USD** | 根目录 75 → 1 文件、**1,124/1,124** 单测全绿、**0 告警** |
| **多阶段工具库全栈建设**<br/>（`browser` + `verify` + `plan` + `git` + `apply_edits`） | `gpt-6.2-sol` | 37.0 分钟 · 121 步 · 450 次工具调用 | **94.0%** 命中<br/>总计 **\$3.95 USD** | 净增 2,665 行前后端代码、1,117 单测全绿、亮/暗双主题 Chrome 视觉验收通过 |
| **全栈功能开发 + 死代码清理 + UI 打磨**<br/>（附件链路、`vision.register_image`、清理 1,429 行死代码） | `deepseek-flash` | 2 小时连续实战 · 363 次请求 · 4,962 万 tokens | 稳态 **99.58%–99.83%** 命中<br/>总计 **¥2.12 CNY** | 前后端单测全绿、编译器告警 58 → 0、2 轮视觉自审收敛 |

> *说明：上表中的模型名称（如 `gpt-6.2-sol`、`deepseek-flash`）为对应实战期间本地 QuickAgent 网关中实际配置的模型路由别名。*

---

## 支持的模型提供商（云端 & 本地推理）

QuickAgent 开箱即支持云端 API 与本地私有化模型，并在 **「设置 → 专用模型」** 中支持为 **主会话、子代理、蓝图归档、观察者、寄居蟹老师模型** 分别指定独立路由：
- **云端协议**：原生支持 OpenAI Responses / Chat Completions 协议、Anthropic Messages 协议（含滑动 4 断点 Prompt Caching）、DeepSeek 以及任意 OpenAI 兼容网关。
- **本地私有部署**：兼容 Ollama、vLLM、LM Studio、llama.cpp 或内网推理服务（例如自部署 Qwen4 / DeepSeek 等，支持免 API Key 的 HTTP 内网服务）。
- **外部大脑桥接**：支持将 Antigravity 等外部 MCP 智能体以零主模型配额直接挂载至 QuickAgent 侧边栏（`qa_ext_*`），共享 JS-VM、蓝图归档与观察者。

---

## 快速开始

### 方式一：直接下载预编译安装包（推荐）

前往 [GitHub Releases](https://github.com/quickagent-lab/quickagent/releases) 下载对应平台安装包：Windows（`.exe` / `.zip`）、macOS（`.dmg`）、Linux（`.deb` / `.tar.gz`）。

### 方式二：从源码运行纯 Rust 原生桌面端（`desktop-iced`）

需要 Rust 工具链（`edition 2024`）及至少 20 GiB 可用磁盘空间。

```bash
# 运行原生 iced 桌面应用
cargo run --manifest-path desktop-iced/Cargo.toml --bin quickagent-iced --release

# 可选：开启实验性「寄居蟹」纯 CPU 几何记忆引擎
cargo run --manifest-path desktop-iced/Cargo.toml --bin quickagent-iced --release --features experimental-smart-search
```

### 方式三：构建三平台安装包

详细依赖见 [docs/desktop-packaging.md](docs/desktop-packaging.md)（如需打包 Office 插件资源，先运行 `scripts/bundle-all-plugins.*`）：

```bash
# macOS (.dmg) / Linux (.tar.gz + .deb)
./package.sh                 # 加 --smart-search 启用寄居蟹记忆引擎

# Windows (Inno Setup .exe + 便携 .zip)
.\package.cmd                # 加 -IncludeSmartSearch 启用寄居蟹记忆引擎
```

### 方式四：运行服务端 + Web 工作台

```bash
npm --prefix frontend ci
npm --prefix frontend run build
cargo run --release --bin codex-workspace-mcp
```

浏览器打开 **http://127.0.0.1:41201/agent**，在右上角设置页配置模型提供商与 API Key 即可开始使用。

<details>
<summary><strong>常用环境变量与测试命令</strong></summary>

| 环境变量 | 默认值 | 说明 |
| --- | --- | --- |
| `WORKSPACE_ROOT` | 当前启动目录 | 默认任务工作区根目录 |
| `AGENT_BIND` | `127.0.0.1:41201` | Web 工作台与 Agent HTTP/SSE 监听地址 |
| `MCP_BIND` | `127.0.0.1:41200` | MCP 服务监听地址（路径 `/mcp`） |
| `GROW_CONFIG_DIR` | `~/.config/grow` | 本地模型路由、密钥与生成参数配置目录 |
| `AGENT_WEB_DIR` | `frontend/dist` | 前端静态产物目录 |

```bash
# 后端单测
cargo check --bin codex-workspace-mcp --tests
cargo test --lib -- --test-threads=2

# 原生桌面端编译检查
cargo check --manifest-path desktop-iced/Cargo.toml --tests
```

</details>

---

## 代码仓库全景（约 61.1 万行 Rust）

```text
quickAgent/
├── desktop-iced/           # 纯 Rust 原生桌面端（iced 0.14，~35.5 万行）+ 原生编辑器/LSP/终端/Office 子 crate
├── src/                    # Agent 核心后端（~15.2 万行）：runtime / context / tools(69) / model / media / server
├── crates/
│   ├── qa-agent-vm/        # 可挂起、可快照 Rust JS 虚拟机（~3.0 万行，SWC 解析前端）
│   ├── qa-3d-core/         # 纯 Rust 3D 建模、节点图、骨骼、物理、动画内核（~2.26 万行）
│   ├── qa-3d-renderer/     # 实时 PBR + WGSL GPU 路径追踪、去噪器、SSAO（~0.5 万行）
│   ├── qa-plugin-design/   # 原生绘图与设计 Studio（~1.27 万行）
│   ├── qa-code-index/      # Rust / TS / Go / Python 四语言符号与调用流索引（~1.12 万行）
│   ├── qa-plugin-nes/      # 纯 Rust 60fps 三核复古游戏机 Studio（FC/GBA/FBNeo · ~0.95 万行）
│   ├── qa-plugin-medical/  # 医疗影像 Studio（~0.56 万行）
│   ├── qa-hermitcrab/      # 寄居蟹：进程内纯 CPU 代码向量底座与因果记忆引擎（~0.49 万行）
│   └── qa-plugin-ssh/      # 带实时环形缓冲与静默超时兜底的 SSH 工作台（~0.33 万行）
├── bundled_plugins/        # Word / Excel / PPT / PDF / Markdown / DB 工作台插件包
└── quickagent-bridge/      # 原生桌面端与核心运行时桥接层
```

---

## 权限边界与安全说明

QuickAgent 提供五档细粒度权限控制（`ReadOnly` / `WorkspaceWrite` / `Ask` / `AutoReview` / `FullAccess`）：
- **托管文件保护与无损撤销**：所有原生写、重命名、原子批量编辑与删除操作均记录至 `workspace_changes`，支持按轮次一键撤销，并禁止越界触碰工作区外路径及 `.git` 内部。
- **命令沙箱**：Linux `WorkspaceWrite` 通过 **bubblewrap（`bwrap`）** 隔离工作区外写入；Windows 建议优先使用受控内置宿主库（`io` / `verify` / `git` / `browser`）并配合 `Ask` 审批模式。

---

## 文档导航

- [**架构设计文档 v2**](docs/architecture-v2.md) — Context-as-Code v2、7 大领域分层、四大门面类与 `ToolRegistry`
- [流程语言手册](docs/agent-program.md) — JS-VM 语法范围、`@virtual` / `@module` 与宿主库契约
- [Agent 设计指南](docs/agent-design-guide.md) — 完整设计原则与演进细则
- [桌面端打包说明](docs/desktop-packaging.md) — Windows / macOS / Linux 三平台安装包构建
- [技能插件包接口](docs/skill_packages.md) — 外部 Studio 与自定义宿主库扩展方式
- [麒麟 ARM64 工具环境](docs/kylin-arm64-environment.md) — 国产化 ARM64 Docker 工具链与部署说明

---

## 演进路线与参与贡献

- **近期重点**：支持各垂直工作台（AI 3D 建模工厂、蓝图 × 寄居蟹记忆引擎）模块化独立打包分发、深化 3D 雕刻与 UV 流程，以及多端/云端工作区协同。
- **参与贡献**：欢迎提交 Issue、创意插件建议与 PR！提交代码前请跑通对应 `cargo test` 并确保 `desktop-iced/src/` 下单文件严格小于 2,000 行。如果 QuickAgent 对你有帮助，欢迎点一颗 ⭐ 支持！

---

## 致谢

QuickAgent 的架构演进、测试体系与界面打磨在 **Google Gemini（Antigravity）**、**DeepSeek**、**OpenAI Codex** 与 **Claude** 的协同辅助下完成，完整演进脉络均保存在 Git 提交记录中。

---

## 版权与许可协议（Dual License）

**Copyright © 2026 [hahaliangchen](https://github.com/hahaliangchen). All rights reserved.**

本项目采用 **「GNU AGPL-3.0 + 商业授权」双协议**：
- **开源使用**：遵循 [LICENSE](LICENSE)（GNU AGPL-3.0）与 [NOTICE](NOTICE)；任何基于本项目修改并对外/对内提供网络或服务端部署的版本，均须按 AGPL-3.0 公开对应源码并保留原始版权声明。
- **企业闭源 / 商业授权**：如需闭源二次开发、白标更名或免除 AGPL-3.0 开源义务用于企业内部平台，请参阅 [COMMERCIAL-LICENSE.md](COMMERCIAL-LICENSE.md) 并联系版权人获取书面商业授权。
