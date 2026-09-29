# Format 域

## 概览

`format/` 负责 `#{...}` 格式展开、样式化绘制与宽度裁剪，以及它依赖的 JSON、模糊匹配和正则替换辅助。

## 定位

| 关注点 | 位置 |
| --- | --- |
| 格式树、变量、修饰符、展开主流程 | `mod.rs`（`format_tree`、`format_expand_state`） |
| `#()` 任务及其缓存与刷新 | `mod.rs`（`format_job`、`FormatJobState`、`format_job_dispatch`） |
| `#[...]` 样式绘制、宽度、左右裁剪 | `draw.rs`（`format_draw`、`format_width`、`format_trim_*`） |
| JSON 解析与查询 | `json.rs`（`json_parse`、`json_find`，`PARSE_DEPTH_MAX` 限深） |
| 模糊匹配与高亮列 | `fuzzy.rs`（`fuzzy_match`、`FUZZY_*` 权重） |
| 正则替换 | `regsub.rs`（`regsub`） |

## 局部约束

- 区分三类状态：`FormatTree` 是一次展开的上下文（变量与 lazy 回调），`FormatExpandState` 是单次递归展开的游标（循环深度、时间、flags），`FormatJob` 是跨展开存活的任务缓存。不要把后者的生命周期绑到前两者上。
- lazy 回调只算一次并缓存到条目的 `value`；回调先拷出函数指针和 key，释放条目借用后以 `&mut FormatTree` 调用，返回后再按 key 查找条目。
- `format_job` 的输出在 `format_job_update`/`format_job_complete` 里写回，并可能触发 `server_status_client`。改动任务注册、client 解绑或 `job_free` 顺序时，确认回调不会落到已释放的 client 或任务上。
- 展开与任务命令按原始字节处理（`OwnedFormatBytes`），不要为方便改成 UTF-8 字符串往返。
- `draw.rs` 的宽度与裁剪走 `format_width`、`format_trim_left`、`format_trim_right`；修改时对照终端单元宽度、宽字符与样式标记的现有测试和固定基线。
- `regsub.rs` 保留 tmux 按字节的反向引用规则；`fuzzy.rs` 的权重常量影响匹配结果排序，改动要核对调用方的用户可见结果。
- `json.rs`、`fuzzy.rs`、`regsub.rs` 仍有 C 形态结构与 libc 类型，迁移时按单个模块闭合完成，不在展开主流程里混用两套表示。
