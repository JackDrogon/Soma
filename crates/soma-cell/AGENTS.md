# soma-cell

屏幕上的格子：位置与尺寸、内容与属性、超链接身份、样式与边框线型（上游 `grid_cell`、`attributes.c`、`style.c`）。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `geometry.rs` | 位置、尺寸与矩形 |
| `cell.rs`、`attributes.rs`、`link.rs` | 未打包的 cell、属性名、超链接编号 |
| `style.rs`、`style_line.rs` | 样式解析与对齐、mouse 区间；绘制产出的样式行 |
| `border.rs` | pane、菜单与 popup 的边框线型 |
| `test_fixtures.rs` | 本 crate 私有的测试夹具 |
