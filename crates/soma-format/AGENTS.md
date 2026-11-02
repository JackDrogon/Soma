# soma-format

`#{...}` 格式展开、`#[...]` 样式文本的宽度裁剪，以及跨展开存活的 format job 缓存（上游 `format.c` 与
`format-draw.c` 的宽度部分；绘制在 `soma-ui`）。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `format_tree.rs` | `FormatTree`：一次展开的上下文（目标、变量、lazy 回调缓存） |
| `expander.rs` | `Expander`：借用树完成展开，含 modifier、条件、比较、算术与循环 |
| `format_borrow.rs` | format 生产代码的唯一借用包 `FormatBorrow` |
| `format_entry.rs`、`value.rs`、`joined_value.rs` | 调用方提供的条目；回调值的构造 |
| `format_lookup.rs` | 变量、选项与 grid 单词的查找 |
| `callbacks/` | builtin 表 `FORMAT_TABLE` 与按对象分文件的回调：server、client、session、window、pane、screen、mouse、buffer |
| `pane_presentation_access.rs` | 回调读取 ui 自有 pane 呈现状态的端口（实现在 ui） |
| `pane_styles.rs` | pane 默认颜色与样式规则 |
| `jobs/` | format job：缓存身份、任务与 registry、角色本地存储、展开中的任务调度 |
| `format_start_request.rs`、`format_start_state.rs` | 待启动 job 的请求与 FIFO |
| `width.rs` | 带 `#[...]` 样式文本的列宽、左右裁剪，以及与绘制共用的 `#` 转义扫描（绘制本身在 `soma-ui::format_draw`） |
| `syntax.rs`、`quoting.rs` | 格式语法扫描；shell 与样式 quoting |
| `time.rs`、`pretty_time.rs` | 本地时间、ctime 与相对时间 |
| `fuzzy.rs`、`regsub.rs` | 模糊匹配；按字节的正则替换 |
| `scrollbar_style.rs`、`style_options.rs` | 需要展开的样式选项 |

## 设计约束

- **三类状态分开**：`FormatTree` 是一次展开的上下文，`Expander` 借用它，递归状态只存深度、时间与 flags；`FormatJob`
  跨展开存活，不把它的生命周期绑到前两者上。
- `Expander` 与 `FormatTree` 的固有方法只分别放在 `expander.rs` 与 `format_tree.rs`；其余操作用短生命周期的借用对象组合。
- lazy 回调只算一次并缓存；调用前先拷出函数与 key、释放条目借用。builtin 每次读取都重新计算，不进 lazy 缓存。
- 回调经 `FormatTree::with_*` 短借目标字段，闭包内只读字段；选项查询、展开、事件与 I/O 都在闭包返回后执行。
- 对象、选项与环境循环先在一次借用内排序并快照，释放借用后才构造子树和展开。
- 展开、任务命令与输出全程按原始字节处理，不做 UTF-8 往返。
- job 的启动、更新与完成接线在 `soma-command`；不改变关闭、重启与 owner 回收的顺序。
- `regsub.rs` 保留上游按字节的反向引用规则；`fuzzy.rs` 的权重影响结果排序，改动要核对用户可见结果；宽度与裁剪改动对照
  宽字符与样式标记的测试和基线。

## 验证

`tests/diff/format-diff.py` 对冻结基线逐字节比较格式展开。
