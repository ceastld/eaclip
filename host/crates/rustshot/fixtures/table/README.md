# 表格识别合成夹具

本目录的 16 张 PNG 均为本项目生成。覆盖浅色／深色有线表、斑马纹、粗线、横线表、无线表、空单元格、合并行列、密集列与两倍像素尺寸。

两张中文办公用品表共用相同内容和布局，备注列只有前两行有字，编号保留前导零。`wired-zh-faint-edge.png` 的 1 像素浅灰外框紧贴图像边缘，`wireless-zh-sparse.png` 没有边框。两张图均以 22 像素微软雅黑绘制，文字框取自无线图各格内灰度低于 170 的像素范围。

`ground-truth.json` 包含完整单元格文字和跨度，以及生成文字时的真实轴对齐范围。默认测试 `cargo test --lib table_` 把这些范围作为合成 OCR 输入，验证网格和字素分配，并逐字节比对 TSV，保留大小写、空格和换行差异。测试不会运行 OCR、下载模型或打开窗口。

以下两项评测均对 PNG 做真实 OCR，缺少本机 Tiny OCR 缓存时直接报错。

- `cargo test --lib table_eval_real_ocr -- --ignored --nocapture` 离线比较规则识别与旧矩阵算法，打印单元格 F1、文本 F1、TEDS-lite、CER、耗时和按标签汇总。
- `cargo test --lib table_eval_structure -- --ignored --nocapture` 运行截图和贴图的显式表格识别流程，首次使用可能下载 SLANet_plus 结构模型。逐图打印最终来源、行列数、单元格 F1、文本 F1、警告及 TSV 差异。两项 F1 均以全部图片为分母取平均，无结果计零分，另统计 TSV 完全匹配的图片数。

这些指标只反映合成夹具的表现。实际效果仍需用真实截图验证。
