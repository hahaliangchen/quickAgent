---
name: soulsmod
description: Pure-Rust FromSoftware / Elden Ring Mod Studio — native regulation.bin decryption & 3-way PARAM merge, 50k-line c0000.hks memory-slot/SpEffect/Ride-guard auditing, BND4/DCX container unpack/repack, and ModEngine2 pack generation.
---

# SoulsMod Studio（魂游 Mod AI 工坊）

面向艾尔登法环 / 只狼等 FromSoftware 游戏的纯 Rust 原生 Mod 合并与资产注册流水线，无需同时打开 Smithbox / WitchyBND / DSAS / 文本对比工具即可由 AI 直接编排。

## 标准流水线
1. **配置目录与自动探测工具链**：调用 `soulsmod__configure_project` 设置 `mod_a_dir`（主包，如法魂/Convergence）、`mod_b_dir`（功能包，如 DMN 只狼弹刀）、可选 `vanilla_dir` 与 `output_dir`，自动发现本机 `oo2core_6_win64.dll`、`libzstd.dll`、`Paramdex`、`WitchyBND` 与 `ModEngine2`。
2. **全量资产与信号注册表扫描**：调用 `soulsmod__scan_registry`，一次性生成：
   - 资产/材质/音效冲突雷达（`regulation.bin`、`.hks`、`.behbnd.dcx`、`.anibnd.dcx`、`.tpf`/`.matbin`、`sd/`、`sfx/`）
   - `regulation.bin` 参数表 3-way 冲突预览
   - `c0000.hks` 5 万行函数级冲突 + **Havok 内存槽位（`SetVariable`）撞值 + `SpEffect` 断链 + 骑马/下马 `Fire(...)` 红线体检**
3. **参数表合并与 ID 重排**：用 `soulsmod__inspect_regulation` 查具体行字段，用 `soulsmod__param_diff_merge` 传入 `id_remaps` 解决碰撞 ID 并写回合法加密 `regulation.bin`。
4. **HKS 函数级精准合并**：对每处冲突函数调 `soulsmod__hks_audit(inspect_function=...)` 读取 Mod A / Mod B 源码，确认内存槽位与骑马/下马 `Fire()` 信号无冲突后，用 `soulsmod__hks_merge_function` 通过 Lua 块平衡校验后落盘。
5. **自动生成弹刀武器表**：合并 Convergence（法魂）+ VIZZO 弹刀时，直接调 `soulsmod__generate_weapon_list_lua` 从合并后的 `regulation.bin` 50ms 自动生成全量 `WeaponIDList.lua`。
6. **一键产出 ModEngine2 整合包**：调 `soulsmod__build_pack` 生成可直接启动测试的 `mod/` 与自动去重 `external_dlls` 的 `config_eldenring.toml`。
