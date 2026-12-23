export class LinuxPortablePackageDelivery {
  static tags = ["linux", "portable-package", "免安装包", "delivery", "restart-test", "release-verification", "post-restart-verification", "live-evidence-card", "interrupted-archival", "run-record-separation"];
  static kind = "ops-behavior";
  static anchors = [".quickagent/blueprint/modules/ops/release_delivery.js", "scripts/package-linux-iced.sh"];
  static rules = ["用户要求免安装包并解压时，编译后打包到独立目录，核对解压内容与启动入口；不要覆盖正在运行的程序。", "重启验证先核对实际可执行文件路径和启动时间，再运行对应功能检查。测试结果和本机临时路径只保留在交付记录中。", "验证自动归档要等主轮结束，分别核对后台任务、证据卡、蓝图写入及关系；若重启时已有部分写入，先核对内容再决定是否补齐。"
  ];
  static summary = "Linux 免安装包交付、解压及重启后的功能验证。";
  static provenance = [{"task_id":"task_9fa7a292cca0248695110733ac4c5792","turn":10,"seq":null,"note":"核对工程实现，替换过期规则并移出单次运行数据","updated_at":"2026-12-23T07:39:03.847Z"}];
}
