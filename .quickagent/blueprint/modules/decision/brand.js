export class QLeafIconProposal {
  static tags = ["quickagent", "brand", "icon", "q-leaf", "desktop-iced", "app-icon", "adopted", "breeze-balanced"];
  static kind = "design-decision";
  static anchors = [ "README.md", "design/quickagent-q-leaf/breeze-balanced.svg"];
  static rules = ["用圆环构成 Q 的主体，表示思考、编排、执行、验证的闭环；让单片叶子直接构成 Q 的尾笔，表达智能与创造，不另叠装饰。", "以深翡翠绿为主色，薄荷绿和嫩芽绿为辅，追求轻盈、精确、自然的桌面工具气质。", "评估轮廓时，检查能否脱离文字认出 Q，并减少四叶风车可能引发的环保、健康或园艺类联想。", "「风起」原稿的叶片在切口处偏下。平衡稿将叶片起点上移至更靠近圆心的位置，调整两侧贝塞尔曲线，使叶片与圆环之间的留白基本均衡。", "「风起」的圆环切口两端以 45° 对角线为轴镜像对称；叶尖自然向右舒展，不强求叶片本身对称。", "以 design/quickagent-q-leaf/breeze-balanced.svg 为定稿，保留对称切口、双色叶片与翡翠绿渐变背景。同目录的 breeze-comparison.png 左为原稿，右为定稿。", "桌面端的 icon.png、Windows icon.ico 的 7 种尺寸和应用内品牌标志均应与平衡版定稿一致。"];
  static summary = "QuickAgent 桌面端正式采用「一叶 Q」的「风起」平衡版，取代「乘风」B1。桌面应用图标、任务栏图标与应用内品牌标志已统一。";
  static provenance = [{"task_id":"task_f6601a00f53cb8c11f73b561648948a4","turn":1,"seq":1377,"note":"移除图谱标记失效的 APP_ICON_ICO 和 APP_ICON_PNG 锚点。","updated_at":""}];
}

export class FourLeafPinwheelMeaning {
  static tags = ["quickagent", "brand", "icon", "four-leaf-pinwheel"];
  static kind = "brand-intent";
  static anchors = ["README.md"];
  static rules = ["解读图标时区分单片叶子与整体风车：前者传达轻松惬意，后者传达自由。", "评估改版时，分别检查叶片和风车的寓意能否保留；融入字母 Q 并非用户要求。"];
  static summary = "用户明确了 QuickAgent 原图标的寓意：叶子代表轻松、惬意，四片叶子组成的风车代表自由。";
  static provenance = [{"task_id":"task_ba9849ac0e1d33fd6abac9ba99d5e659","turn":2,"seq":562,"note":"用户说明原图标中叶片与四叶风车的寓意。","updated_at":""}];
}

export class BreezeIconProposal {
  static tags = ["quickagent", "brand", "icon", "four-leaf-pinwheel", "breeze", "whirl", "glide", "app-icon", "jade", "mint", "desktop-iced", "b1", "glide-jade", "superseded"];
  static kind = "design-decision";
  static anchors = ["frontend/src/components/BrandMark.tsx::BrandMark", "desktop-iced/build.rs::main"];
  static rules = ["四片叶尖同向偏转，叶脉弯曲，轮廓向外舒展；中心留白，不加转轴，让静态图标也有随风旋转的趋势。", "动效建议：空闲时静止，思考时缓缓起转，执行时稳定旋转，完成时减速并靠惯性自然归位。", "「回风」与「乘风」借鉴香港紫荆花的旋转构图。评审时远看应像风车，近看能辨认绿叶，静止时也能感到风；不靠文字、字母、机器人或科技符号传意。", "A「回风」（whirl.svg）：叶片圆润饱满，末端回卷，叶脉衔接中心留白，四叶围成旋涡；轮廓更像盛开的花，气质温和安静。", "B「乘风」（glide.svg）：叶尖向外舒展，四片叶子各自独立但同向弯曲，轮廓更轻盈，风车的旋转感更强。", "「微风」初稿：桌面图标用近白薄荷色底板和四种深浅的绿色表现受光差异，避免黑底、金属质感、玻璃拟态和强光效。", "「乘风」两版均保留四叶风车，底板采用连续圆角和柔和渐变。对比图为 design/quickagent-wind/glide-backgrounds.png，同目录有两版的 1024 × 1024 PNG 和 SVG。", "B2「薄荷青」（glide-mint）：浅薄荷色渐变底保留四片绿叶的色彩层次，更贴近轻松、惬意、自由的原意。", "B1「翡翠绿」定稿采用绿色渐变底板、白色四叶风车和透明圆角，缩小后仍易辨认。原稿保留在 design/quickagent-wind/glide-jade.svg。", "桌面窗口及 macOS/Linux 打包使用 desktop-iced/assets/icons/icon.png；Windows 使用同目录的 icon.ico，含 16–256 px 共 7 种尺寸。"];
  static summary = "「乘风」B1「翡翠绿」四叶风车曾用于 QuickAgent 桌面端，现已由「一叶 Q」取代。当时未替换网页标志与 favicon。";
  static provenance = [{"task_id":"task_f6601a00f53cb8c11f73b561648948a4","turn":1,"seq":1377,"note":"移除图谱标记失效的 APP_ICON_ICO 和 APP_ICON_PNG 锚点。","updated_at":""}];
}
