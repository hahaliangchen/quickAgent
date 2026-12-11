# QuickAgent 编译、打包、验证与发布交接指南（AI / 开发者操作手册）

> **适用仓库**：`codex-workspace-mcp`（当前活跃分支：`feat/context-as-code-v2`，**严禁触碰 `master`**）  
> **默认桌面客户端**：`desktop-iced/`（`quickagent-iced`）；除非用户明确要求，**禁止擅自修改 `frontend/`**。  
> **用途**：供接手编译、打包、跨平台发布、自检验证与 Git 提交的 AI 或开发者直接按单执行，避免重复踩历史坑。

---

## 1. 仓库编译拓扑（三套独立 Cargo Workspace）

本项目包含 3 个彼此独立、**不共享 `target/` 目录**的 Cargo 工程，修改对应模块后必须确认对应产物都已重新编译并打进包里：

| 目录 / Manifest | 核心产物 | 说明 |
| :--- | :--- | :--- |
| 根 [`Cargo.toml`](../Cargo.toml) + [`quickagent-bridge/Cargo.toml`](../quickagent-bridge/Cargo.toml) | `codex-workspace-mcp` 库、`quickagent-bridge` | Agent 内核与进程内桥接层，被 `desktop-iced` 直接内嵌编译 |
| [`desktop-iced/Cargo.toml`](../desktop-iced/Cargo.toml) | `quickagent-iced` / `quickagent-iced.exe` | 桌面主程序（内置内核 + 原生 Iced 0.14 UI），使用 `desktop-iced/target/` |
| [`office/Cargo.toml`](../office/Cargo.toml) | `db-server`、`excel-server`、`word-server`、`pdf-server`、`ppt-font-server` | 5 个内置 Office 插件本地服务二进制，打包时自动拷贝到 `bundled_plugins/*/bin/`，使用 `office/target/` |

> **关键提示**：`office/crates/db-server` 的 Cargo 包名是 **`db-studio-engine`**（二进制名是 `db-server`），跑单测时不要写 `-p db-server`。

---

## 2. 编译前必守铁律（踩坑前置检查）

1. **先查磁盘空间，低于 20 GB 立即停止**
   - 每次编译前必须执行 `df -h /`（或在工具中调用 `sys.disk_space({})`）。
   - 可用空间 `< 20 GB` 时先停下来向用户说明情况，不要等编译中途写满磁盘失败。
2. **优先使用 `--release`，严禁随意制造新的 `debug` 缓存**
   - 一份完整的 debug 构建缓存（`target/debug` + `desktop-iced/target/debug` + `office/target/debug`）很容易吃掉 10–20 GB。
   - 打包、验证与单测优先走 `--release` 复用现有发布构建缓存；**不要**用全局 `cargo clean` 清理缓存，也**不要**删除 `target/investigations/` 下的历史调查目录。
3. **绝对禁止启动真实 GUI 窗口做 UI 验收**
   - 验证 `desktop-iced/` 改动时，**禁止**拉起桌面窗口或调用 OS 桌面截图；一律使用内置无头协议 `headless_ui.*` 或 `--headless` / `--headless-repl`（见 `.agents/skills/self-verify-iced/SKILL.md`）。
4. **单文件行数上限（`< 2000` 行）**
   - `desktop-iced/src/` 下任意单个 `.rs` 文件必须严格小于 `2000` 行（建议 `<= 1500` 行），提交前务必跑架构守卫单测 `no_desktop_iced_source_exceeds_2000_lines`。
5. **零匹配不算单测通过**
   - 运行 `cargo test` 过滤测试名时必须确认 `N passed` 且 `N > 0`，绝不把 `0 passed; 0 failed` 当作验证通过。

---

## 3. 核心开关：`internal-daily-report`（工作日报千万别编丢）

### 3.1 机制与踩坑原因
- 根 [`Cargo.toml`](../Cargo.toml) 将内部工作日报插件放在**非默认 feature** `internal-daily-report = ["dep:aes", "dep:rand", "dep:rsa"]` 下（`default = []`）。
- 该 feature 已通过以下链路逐级透传：
  `desktop-iced/Cargo.toml` (`internal-daily-report`) → `quickagent-bridge/Cargo.toml` (`internal-daily-report`) → `codex-workspace-mcp` (`internal-daily-report`)。
- 前端界面通过 `app.daily_report_available()` 动态检测后端是否注册了 `daily-report` 插件以及 `/api/daily-report/status` 路由：
  - **如果编译时忘记带 `internal-daily-report` feature，前端会自动把“工作日报”入口全部隐藏！**
  - 日报插件运行时还依赖资源目录 `src/server/builtin_plugins/daily_report/{plugin.json,SKILL.md,tools.json}`。

### 3.2 内部版 vs 对外客户版区分（严格遵守 [`PLAN_DAILY_REPORT_PLUGIN.md`](./PLAN_DAILY_REPORT_PLUGIN.md)）
- **团队内部日常使用 / 本机及同事自用包**：**必须**传内部日报开关：
  - Linux：`bash scripts/package-linux-iced.sh --internal-daily-report`（或 `INTERNAL_DAILY_REPORT=1`）
  - Windows：`...package-windows-iced.ps1 -InternalDailyReport`
- **对外客户正式发布包**：**严禁**传该开关。未传开关时，双端打包脚本会自动：
  1. 关闭 `internal-daily-report` Cargo feature；
  2. 从打包产物中自动剔除 `src/server/builtin_plugins/daily_report/` 资源目录，确保零泄漏。

### 3.3 编完后快速核验日报是否编入
```bash
# 1. 确认二进制包含日报路由与工具符号
strings dist/QuickAgent-0.2.1-Linux-x86_64/quickagent-iced \
  | grep -E "daily_report__submit|/api/daily-report/status" | head -n 5

# 2. 确认运行时资源目录已打包
ls -la dist/QuickAgent-0.2.1-Linux-x86_64/src/server/builtin_plugins/daily_report/
```

---

## 4. Linux 标准编译与打包流程

### 4.1 一键构建安装包与绿色便携包
```bash
# 1. 先检查剩余空间（必须 >= 20 GB）
df -h /

# 2. 内部版（含工作日报）
bash scripts/package-linux-iced.sh --internal-daily-report

# （若需打对外客户版，去掉 --internal-daily-report 即可）
# bash scripts/package-linux-iced.sh
```

脚本 [`scripts/package-linux-iced.sh`](../scripts/package-linux-iced.sh) 会依次完成：
1. `cargo build --release --manifest-path desktop-iced/Cargo.toml --bin quickagent-iced [--features internal-daily-report]`
2. `cargo build --release --manifest-path office/Cargo.toml --bin db-server --bin excel-server --bin word-server --bin pdf-server --bin ppt-font-server`
3. 收集运行时 `src/server/builtin_plugins/**/*.{json,md,sql}`（不泄露 `.rs` 源码）、`bundled_plugins/` 与可选 Smart Search 引擎。
4. 在 `dist/` 下产出：
   - `dist/QuickAgent-0.2.1-Linux-x86_64-portable.tar.gz`（绿色免安装包）
   - `dist/quickagent_0.2.1_amd64.deb`（Debian/Ubuntu 安装包）

### 4.2 务必刷新本机解压即用目录（高频漏步！）
> **注意**：`package-linux-iced.sh` 只更新 `.tar.gz` 和 `.deb`，**不会自动覆盖** `dist/QuickAgent-0.2.1-Linux-x86_64/`！  
> 用户日常经常直接运行 `dist/QuickAgent-0.2.1-Linux-x86_64/run-quickagent.sh`，编完后必须执行解包覆盖：

```bash
rm -rf dist/QuickAgent-0.2.1-Linux-x86_64 && \
  tar -C dist -xzf dist/QuickAgent-0.2.1-Linux-x86_64-portable.tar.gz && \
  ls -lh dist/QuickAgent-0.2.1-Linux-x86_64/quickagent-iced
```

---

## 5. Windows（Win11 / Win10）同步与打包流程

### 5.1 在 Linux 宿主机同步干净源码到 Win11 共享目录
```bash
# 推荐：同步到 /home/goodtime/win11_data/shared/quickagent-win-src
rsync -a --delete \
  --exclude='target' \
  --exclude='desktop-iced/target' \
  --exclude='office/target' \
  --exclude='node_modules' \
  --exclude='.git' \
  --exclude='dist' \
  --exclude='.vite' \
  --exclude='scratch' \
  --exclude='frontend/node_modules' \
  --exclude='.quickagent/blueprint' \
  /home/goodtime/Documents/project/codex-workspace-mcp/ \
  /home/goodtime/win11_data/shared/quickagent-win-src/
```
（也可调用 [`scripts/sync-to-win11-shared.sh`](../scripts/sync-to-win11-shared.sh)，注意避免把本地运行态 `.quickagent/blueprint/` 同步过去。）

### 5.2 在 Win11 虚拟机 PowerShell 执行打包
脚本 [`scripts/package-windows-iced.ps1`](../scripts/package-windows-iced.ps1) 检测到源目录位于共享盘 `Z:\quickagent-win-src` 时，会自动用 `robocopy /MIR` 镜像到本地高速 NTFS（`C:\build-quickagent\src`）再编译，并将产物输出到 `Z:\quickagent-win-out\`（`QuickAgent-Windows-x64-portable.zip` 与 `QuickAgent-Setup-0.2.1-x64.exe`）。

- **内部版（带工作日报）**：
  ```powershell
  powershell -ExecutionPolicy Bypass -File Z:\quickagent-win-src\scripts\package-windows-iced.ps1 -InternalDailyReport
  ```
- **对外客户版（不含工作日报）**：
  ```powershell
  powershell -ExecutionPolicy Bypass -File Z:\quickagent-win-src\scripts\package-windows-iced.ps1
  ```
- 常用可选参数：
  - `-InstallDeps`：新机器首次通过 `winget` 安装 Rustup / VS 2022 C++ Build Tools / Inno Setup 6。
  - `-SkipInstaller`：只打绿色 `.zip`，跳过 Inno Setup `.exe` 安装包。

---

## 6. 跨平台与历史高频坑清单（改代码/排查必读）

| 问题类别 | 现象 / 根因 | 已有机制 / 开发红线 |
| :--- | :--- | :--- |
| **Win10 启动纯白 `(未响应)`** | `iced_wgpu` 默认优先探 Vulkan，在部分 Win10 显卡驱动上初始化永久阻塞 | 已由 [`desktop-iced/src/gpu_guard.rs`](../desktop-iced/src/gpu_guard.rs) 兜底：Windows 未显式指定后端时默认 `WGPU_BACKEND=dx12`，并配 7 秒首帧看门狗，卡死后自动写入 `%APPDATA%\com.grow.agent\gpu-probe.state` 并以 `ICED_BACKEND=tiny-skia` 自动重启。崩溃日志位于 `%APPDATA%\com.grow.agent\iced-crash.log`。手动应急：`$env:ICED_BACKEND="tiny-skia"; Start-Process .\quickagent-iced.exe` |
| **Linux 专属依赖污染 Windows** | 把 `rfd`（`xdg-portal`）放进公共 `[dependencies]` 会拖累或破坏 Windows 编译 | 平台专属依赖必须严格放进 `[target.'cfg(target_os = "linux")'.dependencies]` / `[target.'cfg(windows)'.dependencies]` |
| **Windows `\\?\` 长路径前缀与盘符大小写** | `std::fs::canonicalize` 在 Windows 返回 `\\?\C:\...`，直接做 `strip_prefix`、比对或传给外部命令会失败 | 统一用 `crate::tools::file_edit::strip_verbatim_prefix` / `display_path` 剥离前缀；相对路径统一归一化为 POSIX `/`；路径比较兼容大小写盘符 |
| **Windows 子进程闪黑框 / 杀软拦截** | `Command::new` 启动后台进程在 Windows 弹出控制台黑框，或用可疑 `pwsh` 命令行被火绒拦截 | 所有后台子进程在 `#[cfg(windows)]` 必须加 `creation_flags(0x08000000)`（`CREATE_NO_WINDOW`）；尽量用原生 Rust 库与静态 argv，不依赖单平台 shell 命令（`df`/`ss`/`ps`/`xdg-open` 等） |
| **中文 Windows `os error 10054`** | 远端强制断开长连接，中文错误文本未命中英文重试匹配导致直接报错终止 | [`src/model/model_transport.rs`](../src/model/model_transport.rs) 与 [`src/runtime/single_agent/model_call.rs`](../src/runtime/single_agent/model_call.rs) 已通过 `std::io::ErrorKind` + `10054/10053/10060` 识别重试，并配置 30s TCP keepalive |
| **Agent 用 `db__query` 查自身 `codex_state.db` 报错 `path is outside workspace`** | 宿主状态库位于项目工作区外，`db-server` 原本硬限制只允许工作区内路径 | 已在 `db-server` 新增 `SqliteAccessPolicy` 并由宿主 [`command.rs`](../src/server/skill_packages/command.rs) / [`plugin_io.rs`](../src/server/plugin_io.rs) 自动透传：自身 `codex_state.db` 任何模式下都**只读放行、硬性禁写**；`FullAccess` 模式及已批准外部目录也可访问工作区外 SQLite |
| **Windows 跨编译 API 签名漂移** | Linux 上未编译 `#[cfg(windows)]` 分支，可能出现 `strip_verbatim_prefix(&str)` 传参类型不匹配直到 Win11 编译才报错 | 修改涉及 `#[cfg(windows)]` 或路径工具的代码时，务必仔细核对所有 `#[cfg(windows)]` 分支的函数签名与导入 |

---

## 7. 常用定向测试与回归验证命令

```bash
# 1. desktop-iced 架构红线（<2000 行）+ Win10 GPU 守卫单测（复用 release 缓存）
cargo test --release --manifest-path desktop-iced/Cargo.toml --features internal-daily-report \
  -- no_desktop_iced_source_exceeds_2000_lines gpu_guard

# 2. db-server SQLite 跨平台路径策略单测 + 引擎集成测试
cargo test --release --manifest-path office/Cargo.toml -p db-studio-engine --lib -- workspace::tests
cargo test --release --manifest-path office/Cargo.toml -p db-studio-engine --test db_engine

# 3. 核验 db-server 实际二进制能否只读查询本机 codex_state.db 并拒绝写入
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"db__query","workspace_root":"/home/goodtime/Documents/project/codex-workspace-mcp","sqlite_access":{"readonly_files":["/home/goodtime/.local/share/com.grow.agent/workspace/.codex-workspace-mcp/codex_state.db"],"extra_roots":[],"allow_outside_workspace":false},"arguments":{"sqlite_path":"/home/goodtime/.local/share/com.grow.agent/workspace/.codex-workspace-mcp/codex_state.db","sql":"SELECT id, status FROM agent_tasks ORDER BY updated_at DESC LIMIT 1","limit":1}}}' \
  | dist/QuickAgent-0.2.1-Linux-x86_64/bundled_plugins/db/bin/db-server --tool db__query
```

---

## 8. Git 提交与推送规范

1. **严禁使用无脑 `git add .`**：
   - 本地运行 QuickAgent 会产生未跟踪的运行态目录 `.quickagent/blueprint/`，**绝对不要提交**（`.quickagent/` 下仅跟踪 `.quickagent/headless-ui.json`）。
   - 同样不要提交 `dist/`、`.codex-workspace-mcp/`、`scratch/`、`target/`。
2. **推荐提交流程**：
   ```bash
   git status -s
   git diff --stat
   # 仅暂存已跟踪改动 + 明确的新增源码文件
   git add -u
   # 如有新文件：git add <具体源码路径>
   git commit -m "<type>(<scope>): <简明英文或中英双语摘要>"
   git push origin feat/context-as-code-v2
   ```
3. **提交前安全自检**：
   - 确认 diff 中不含真实内网 IP、公司 OA 域名、API Key、密码或个人 Token（文档和测试用例一律使用 RFC 5737 / RFC 2606 占位符，如 `oa.example.invalid`、`192.0.2.x`）。

---

## 9. 给接手 AI 的「一条龙标准动作清单」

当用户说 **「重编一版」** 时，标准动作如下：
1. `git status -s && df -h /`（确认变动范围与磁盘剩余 `>= 20 GB`）。
2. `bash scripts/package-linux-iced.sh --internal-daily-report`（默认带内部日报，除非用户明确说打“对外/客户版”）。
3. 解包刷新 `dist/QuickAgent-0.2.1-Linux-x86_64/` 并确认 `quickagent-iced` 时间戳已更新。
4. `rsync` 同步干净源码到 `/home/goodtime/win11_data/shared/quickagent-win-src/`（排除 `target/`、`dist/`、`.git/`、`.quickagent/blueprint/` 等）。
5. 向用户回报：Linux 产物路径 + Win11 PowerShell 打包命令（带 `-InternalDailyReport`）。

当用户说 **「提交代码 / 推到远程」** 时，标准动作如下：
1. `git status -s && git diff --stat`，排查 `.quickagent/blueprint/` 等运行态文件与敏感信息。
2. 视改动范围运行对应 `--release` 定向单测（至少确保改动 crate 编译通过且 `no_desktop_iced_source_exceeds_2000_lines` 通过）。
3. `git add -u`（以及显式新增源码文件）→ `git commit` → `git push origin feat/context-as-code-v2`。
