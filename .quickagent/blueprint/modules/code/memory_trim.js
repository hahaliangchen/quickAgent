export class TurnMemory {
  static kind = "code-component";
  static tags = ["rust", "concurrency", "cache-lifecycle"];
  static anchors = ["src/memory_trim.rs", "src/tools/workspace_changes.rs"];
  static rules = ["提前失效是缓存性能问题；已由 ShellSnapshot 持有的撤销前快照不随共享缓存清除而丢失。", "只有最后一个活跃 turn 退出时才清除共享工作区快照缓存。", "新 turn 的启动与最后一个 turn 的清缓存由同一把锁协调；仅以计数归零作为清理条件会留下新 turn 进入的竞态窗口。", "每个 turn 退出时仍执行内存回收，无需等待活跃计数归零。"];
  static summary = "TurnMemory 在最后一个活跃 turn 退出时清除共享工作区快照缓存；新 turn 启动与清缓存由同一把锁协调。每个 turn 退出时仍执行内存回收。";
  static provenance = [{"task_id":"task_e6e1e381d670f900dd8fa280e620de7c","turn":1,"seq":978,"note":"移除 3 个失效锚点，保留有效文件定位。","updated_at":""}];
}

export class MimallocThpVersionGuard {
  static kind = "compatibility-rule";
  static tags = ["linux", "mimalloc", "thp", "dependency-drift"];
  static anchors = ["src/memory_trim.rs"];
  static rules = ["升级 libmimalloc-sys 时，核对实际 mi_version() 及 THP 选项映射；当前证据只说明有版本漂移风险，不说明当前 THP 配置已失效。", "Linux 防漂移单测用生产代码的映射检查实际链接的 mimalloc 版本；未识别的版本会使测试明确失败。"];
  static summary = "Linux 上 mi_option_allow_thp 的精确版本分支匹配 20_302 和 30_302，与 libmimalloc-sys 0.1.49 打包的 v2/v3 头文件一致；未知版本静默跳过该选项，其他分配器设置仍执行。 Linux 单测使用生产映射检查实际链接的 mimalloc 版本。";
  static provenance = [{"task_id":"task_e6e1e381d670f900dd8fa280e620de7c","turn":1,"seq":978,"note":"移除 2 个失效锚点，保留有效文件定位。","updated_at":""}];
}
