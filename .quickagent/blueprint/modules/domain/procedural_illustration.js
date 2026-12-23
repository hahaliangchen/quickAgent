export class ReferenceMeasuredPortrait {
  static tags = ["iris-sunshower-v2", "portrait", "reference-measurement", "procedural-painting", "qdesign"];
  static kind = "illustration-workflow";
  static anchors = ["iris-sunshower-v2/measure.py", "iris-sunshower-v2/draw.py", "iris-sunshower-v2/pack.js", "iris-sunshower-v2/README.md"];
  static rules = ["V2 文件独立存放在 iris-sunshower-v2/，不覆盖旧版 iris-sunshower/；只用本地程序化绘制，不调用外部 AI 生图或图生图 API。", "先测量构图和五官比例，再分别绘制眼唇、刘海、花团、金饰与斑驳日照。对照图上方放参考、下方放绘制结果，逐轮复核局部。", "分别保留起形、线稿与冷暖光影、半厚涂定稿，在工程中设置三个步骤书签并绑定绘图源码。", "区分 2400×1440 的 03-final.png 和严格 16:9 的 03-final-16x9.png；交付 16:9 时选后者。"];
  static summary = "《花间骤晴》V2 从参考图量取构图坐标、色彩和明暗分布，用约 74 万次多尺度笔触在本地重绘，经两轮对照精修后交付绑定源码的三阶段 .qdesign 工程。";
  static provenance = [{"task_id":"task_a92582bd092d4bfb8b028f375004660a","turn":1,"seq":1186,"note":"V2 独立保留测量、绘制和打包脚本，提供三阶段工程及两种画幅。","updated_at":""}];
}
