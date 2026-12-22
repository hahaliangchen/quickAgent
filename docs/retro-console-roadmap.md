# 复古游戏机下一阶段开发计划（2P 桌面联机 + 街机三核扩展）

本文档记录 QuickAgent 内置「复古游戏机」（当前已完成纯 Rust **FC + GBA 双核**、**真 4× xBRZ + 保边卡通色彩过渡**、**只读 6502 内存状态机绝招**、**全按键可视化自定义改键**与**影院模式**）的下一阶段落地计划，便于换机后直接按步骤实施。

---

## 阶段一：安全隔离的 2P 局域网 / OpenVPN 联机（桌面端 ↔ 桌面端 & 浏览器）

### 背景与网络实测
- 当前内置内核 [src/embedded.rs](../src/embedded.rs) 出于安全默认仅监听 `127.0.0.1`，外部设备无法直连。
- 已实测 OpenVPN（TAP 虚拟网卡 `10.10.10.0/24`）至网关往返延迟仅 **6~10 ms（平均 7 ms，0% 丢包）**，端到端双人延迟约 **14 ms（< 1 帧）**，完全满足 FC / 街机实时双打。

### 核心设计原则（安全隔离）
- **严禁**把主 QuickAgent 服务（AI 对话、文件读写、终端执行、MCP 工具）暴露到 `0.0.0.0`。
- 点击「开启联机房间」时，由 `qa-plugin-nes` **按需起一个独立监听端口**（绑定 `0.0.0.0:0` 或指定端口），**仅挂载纯游戏路由**：
  - `GET /pad`：手机/电脑网页 2P 手柄页（补充电脑键盘 2P 控制，不仅限触屏）
  - `GET /ws`：低延迟 WebSocket（双向：客户端上行 2P 按键掩码；房主下行原始帧 + 音频帧 + 状态摘要）
  - 可选 4~6 位一次性房间 PIN 码校验，防止同网段误连。
- 点击「关闭房间」或退出程序时立即 `abort` 监听任务并释放端口。

### 桌面端 ↔ 桌面端直连体验（1P 开房 / 2P 加入）
1. **1P（房主）**：
   - 在复古游戏机右侧「联机房间」卡片点击 **「开启 2P 联机」**；
   - 后端枚举本机所有活跃 IPv4 网卡（区分 **OpenVPN / 虚拟网段 IP** 如 `10.10.10.x` 与 **局域网 IP** 如 `192.168.x.x`，跨 Windows / Linux / macOS 均通过纯 Rust 网卡枚举实现，不依赖 `ipconfig`/`ifconfig`）；
   - 一键复制房间地址（如 `10.10.10.110:49321`）与网页 2P 链接。
2. **2P（同事的 `quickagent-iced` 桌面端）**：
   - 在复古游戏机顶部/右侧点 **「加入联机」**，输入房主地址 `IP:端口`；
   - 建立 WebSocket 长连接后进入 **2P 客户端模式**：
     - **输入**：直接使用同事自己的 **P1 键位 / 自定义改键（WASD / J / K 等）**，自动映射为房主的 **2P 按键掩码** 实时发送（0 轮询延迟）；
     - **画面**：房主仅下发轻量原始帧（FC `256×240` 压缩帧，带宽约 2~5 Mbps），**2P 桌面端本机独立应用 xBRZ 4× 卡通滤镜与影院模式**，画质与房主完全一致且不浪费带宽；
     - **音频**：同步下发低延迟 PCM/压缩音频块，2P 端可选静音/开启声音。
   - 断线重连与一键退出房间恢复单机模式。

### 验收清单
- [ ] `qa-plugin-nes` 新增独立 `netplay.rs` 隔离监听器 + 单元测试（验证仅暴露游戏路由、关闭即释放端口）。
- [ ] `desktop-iced` 新增 1P 开房 / 2P 加入 UI 与客户端渲染路径，遵守单文件 `< 2000` 行守护。
- [ ] 在两台机器间（OpenVPN `10.10.10.x` 或局域网）实测《双截龙2》《松鼠大作战2》《魂斗罗》双打 60 FPS 无明显延迟。
- [ ] 同步验证网页端 2P 键盘控制可用。

---

## 阶段二：跨平台街机三核扩展（Rust `libretro` 宿主 + FBNeo 核心 + 一键必杀）

### 目标游戏与基板覆盖
接入标准开源 **FBNeo（FinalBurn Neo）** `libretro` 核心，在现有 **FC + GBA** 基础上扩展为 **FC + GBA + 街机三核**：
- **SNK Neo Geo（MVS）**：《拳皇 97 / 98 / 2002》《合金弹头》系列（需 `neogeo.zip` BIOS）
- **IGS PGM**：《三国战纪》《风云再起》《西游释厄传》（需 `pgm.zip` BIOS）
- **Capcom CPS1 / CPS2 / CPS3**：《三国志（吞食天地2）》《恐龙快打》《名将》《圆桌骑士》《街头霸王》系列

### 跨平台架构设计（Windows / Linux / macOS）
1. **纯 Rust `libretro` 宿主（`crates/qa-plugin-nes/src/libretro.rs`）**：
   - 使用 `libloading` 动态加载标准 `libretro` C ABI 动态库（约 400~500 行 Rust，零 C 编译依赖，不影响常规 `cargo build` 速度）。
   - 三端按平台自动解析核心文件名：
     - Windows：`fbneo_libretro.dll`
     - Linux：`fbneo_libretro.so`
     - macOS：`fbneo_libretro.dylib`
   - 核心查找优先级：
     1. 环境变量 `QUICKAGENT_LIBRETRO_CORE`
     2. 可执行文件同级 `cores/` 目录（随免安装版 / Linux AppImage & `.deb` / macOS `.dmg` 附带）
     3. `~/.quickagent/cores/`（兼容 Windows `USERPROFILE` 与 Unix `HOME`）
   - **优雅降级**：未安装街机核心时，纯 Rust FC + GBA 照常零依赖运行；点开街机 ROM 时给出清晰的放置指引。
2. **统一管线零重复开发**：
   - 画面回调（`XRGB8888` / `RGB565` → 统一转 RGBA8888）直接进入现有动态分辨率渲染与 **xBRZ 4× 保边卡通滤镜 + 双分片同步直传**；
   - 音频回调重采样至 44.1 kHz 复用现有 `NesAudioSink`；
   - `retro_serialize` / `retro_unserialize` 直接接入现有 **4 槽位本地持久化即时存档（F5 / F8）**；
   - 卡带库 `library.json` 增加 `arcade_dir`，左侧筛选标签升级为 **`全部 | FC | GBA | 街机`**（自动跳过 `neogeo.zip` / `pgm.zip` 等 BIOS 文件不混入游戏列表）。

### 街机「一键必杀宏」与只读 68000 内存自动朝向
- 复用并泛化我们在《双截龙2》中验证成功的 **帧级输入队列 + 只读 RAM 状态监测**（通过 `retro_get_memory_data(RETRO_MEMORY_SYSTEM_RAM)` 只读街机主内存，**零修改 ROM / 零写内存**）：
  - **自动镜像朝向**：读取 P1 与 P2 实时 X 坐标，无论跳背换边都能自动镜像左右指令，绝不搓反；
  - **内置预设（可自由用现有「改键」界面重绑任意键）**：
    - 《拳皇 97/98》：一键八稚女 / 大蛇薙 / 葵花三段 / `ABC` 爆气 / `AB` 闪避 / 投币（Coin）
    - 《三国战纪》：一键 `A+B` 保险爆气 / `→→A` 跑攻 / 快捷切道具
    - 通用街机键位：支持 6 键布局（`A/B/C/D` 或轻中重拳脚）+ **投币（Coin，默认 `C` 或 `RightShift`）** + **开始（Start）**。

### 验收清单
- [ ] `libretro.rs` 在 Windows 与 Linux 下均能动态加载 `fbneo_libretro` 并完成 `load_game` / `run` / `serialize` / `unserialize`。
- [ ] 实测《拳皇 97/98》《三国战纪》《恐龙快打》加载、音效、即时存档、xBRZ 4× 滤镜、投币与一键必杀。
- [ ] 实测阶段一的 **OpenVPN 2P 桌面端联机** 同样支持街机双打。
- [ ] 通过 `cargo test -p qa-plugin-nes` 与 `no_desktop_iced_source_exceeds_2000_lines` 守护。
