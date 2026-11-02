# soma-grid

grid 存储、历史、reflow 与文本截取（上游 `grid.c`、`grid-reader.c`），以及 cell 指向的 OSC 8 超链接仓库（上游 `hyperlinks.c`）。
屏幕、写屏与输入解析在 `soma-emulator`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `grid.rs` | `Grid`：存储、历史、reflow、视图坐标与截取 |
| `line.rs`、`packed_cell.rs` | 每行的 cell 存储与 OSC 133 标记；packed cell 与扩展 cell 的引用 |
| `grid_reader.rs` | copy mode 用的游标读取器 |
| `history_clock.rs` | 历史行的时间戳样本 |
| `hyperlinks.rs` | 超链接仓库与按屏幕划分的 registry |
| `test_fixtures.rs` | 本 crate 私有的测试夹具：独立 grid 与角色本地的表 |

## 设计约束

- `Line` 的 cell 存取只借字符表，测量只借宽度表；复制、reflow 与备用屏克隆共享表句柄，宽度刷新就地更新。
- 截取文本时的超链接由调用方传入所属屏幕的 `Hyperlinks`，grid 不认识屏幕。
- 终端数据按字节处理，有损文本转换不进入截取输出。
