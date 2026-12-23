export class StagedCodePortrait {
  static tags = ["code-drawing", "portrait", "svg", "bezier", "layered-stages", "iris-sunshower", "line-art", "visual-reference", "overlay-proof", "qdesign", "svg-tracing-lineart"];
  static kind = "illustration-workflow";
  static anchors = ["iris-sunshower/draw.mjs", "iris-sunshower/print.py", "iris-sunshower/03-sunshower.svg", "svg-tracing-lineart/gen_lineart.mjs", "svg-tracing-lineart/proof.py", "svg-tracing-lineart/花间少女_硫酸纸SVG线稿.svg", "svg-tracing-lineart/花间少女_硫酸纸SVG线稿.qdesign"];
  static rules = ["从空白画布开始，用轮廓和贝塞尔曲线起形、细化线稿，再叠加颜色、光影和材质。", "将三个阶段分别保存为可切换的图层，连同绘图脚本、渲染脚本和 SVG 一起提供，便于复核。", "仅凭阶段截图无法判断作品是正向绘制、套用预设、从成品反推，还是调用生图模型生成。", "《花间少女》纯线稿：参考图仅供目测和 proof.py 叠图自检。gen_lineart.mjs 按脸型颈肩、五官、长发、繁花头饰、金饰服装分区编写路径，不用像素自动追踪，不将参考图嵌入 SVG 或工程。", "《花间少女》纯线稿：本例用 1600×900 白色画板，路径一律 fill=\"none\"、描边 #141418，不另铺底色。主轮廓 2.6–3.4 px，结构线 1.5–2.2 px，发丝、睫毛及纹理 0.7–1.3 px。", "《花间少女》纯线稿：将线稿与同尺寸参考图半透明叠合，先看全图，再放大五官、花簇和颈肩，修正下颌、眼睑、唇形及花瓣、发束和饰物的遮挡关系。", "《花间少女》纯线稿：本例在工程中保留三个阶段书签并绑定生成脚本。复核时分开检查脚本是否自动追踪、成稿路径是否可编辑且无填充、工程是否含位图层。"];
  static summary = "《花间骤晴》示例用 draw.mjs 编写矢量人物插画，用 print.py 渲染，分别保留结构起形、细化线稿和彩色完成稿。 《花间少女》用手写三次贝塞尔曲线勾线，经过三轮半透明叠图纠偏。定稿含 1,106 条可编辑路径、2,904 个锚点，位图图层为 0。";
  static provenance = [{"task_id":"task_9e70acd5756a6e1cbe2063689923a5e9","turn":1,"seq":1418,"note":"《花间少女》保留三轮叠图纠偏记录和无填充矢量线稿。","updated_at":""}];
}
