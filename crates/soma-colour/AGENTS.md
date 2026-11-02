# soma-colour

颜色值与 tmux 编码、调色板与转换（上游 `colour.c`），以及终端报告的 theme。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `colour.rs` | `Colour` 与解析、打印、转义事实 |
| `colour_palette.rs`、`palette_conversions.rs` | 每个 pane 的调色板覆盖；xterm 最近色等转换 |
| `x11_colours.rs` | X11 颜色名表（私有） |
| `theme.rs` | 终端报告的颜色分量与明暗偏好 |
| `test_fixtures.rs` | 本 crate 私有的测试夹具 |
