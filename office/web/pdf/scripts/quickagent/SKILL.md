---
name: pdf
description: 本地 PDF 阅读、批注、按页编辑与视觉精读。适用于 PDF 元数据、关键词、合并拆分和扫描件截图。
---

# PDF 阅读与批注

- 先用 `pdf__inspect` 确认页数、尺寸、朝向和目录。大文档沿 `next_page` 分页；大型目录可沿 `next_outline_offset` 获取带深度的有序条目。
- 用 `pdf__read_pages` 精读指定页，或用 `pdf__search` 获取命中与上下文。用 `next_page` 和 `next_char_offset` 继续，不要丢掉同一页剩余文本。扫描页没有文本层时使用 `pdf__render_pages`，把返回的 PNG 路径交给 `view_image`；渲染需要本机 Poppler（pdfinfo 和 pdftoppm）。
- 单个输入默认上限 512 MiB，可通过 `PDF_MAX_BYTES` 调整（64 MiB 至 2 GiB）。这是输入限制，不是大文件编辑的内存保证。
- 所有输入、输出都在工作区内。输出默认不覆盖；除非用户明确要求，否则使用新文件名。用 `pdf__merge` 合并、`pdf__split` 提取、`pdf__modify_pages` 删除、旋转或重排。页码从 1 开始；旋转是增量，页操作的列表顺序就是输出顺序。
- `pdf__add_annotations` 使用未旋转的 PDF 用户坐标。矩形是 `[x,y,w,h]`；PNG 矩阵是 `[a,b,c,d,e,f]`，将单位图片映射到页面。`text` 类型直接支持 ASCII 与中文/Unicode 文本批注。编辑完成后重新 inspect，必要时渲染复核。
