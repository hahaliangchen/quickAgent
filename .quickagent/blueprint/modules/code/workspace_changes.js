export class SnapshotCache {
  static kind = "cache";
  static tags = ["rust", "workspace-changes", "shell-snapshot", "cache-generation"];
  static anchors = [ "src/tools/workspace_changes.rs", "src/memory_trim.rs"];
  static rules = ["区分可失效的共享缓存和已由 ShellSnapshot 持有的撤销快照；不能用缓存失效推断撤销数据丢失。", "由 TurnMemory 退出触发的共享缓存清理仅发生在最后一个活跃 turn 退出时。"];
  static summary = "SNAPSHOT_CACHE 是共享的工作区快照缓存；清除会递增缓存代数，影响后续命中及进行中的扫描写回，但不影响 ShellSnapshot 自己持有的撤销前快照。";
  static provenance = [{"task_id":"task_e6e1e381d670f900dd8fa280e620de7c","turn":1,"seq":978,"note":"移除 1 个失效锚点，保留有效文件定位。","updated_at":""}];
}
