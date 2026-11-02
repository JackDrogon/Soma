# soma-char

按键与 grid cell 共用的字符身份：32 位 packed 字符、角色本地的字符表，以及经诊断钩子静态选择日志行为的 UTF-8 算法。
不并入 `soma-text`：text 不持字符表等身份。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `packed_char.rs` | packed 字符编码与字符表 `CharacterTable` |
| `utf8/` | 字符组装与解码、文本宽度与转义、诊断钩子 `TextDiagnostics` |
| `name.rs` | 对象名的校验与清洗（上游 `tmux.c` 的 `check_name`、`clean_name`） |

## 设计约束

- 字符表与宽度表是两份独立的共享表：按键名、选项渲染与 packed 操作只借字符表，宽度诊断只借宽度表。
- 日志与 fatal 只经 `TextDiagnostics` 钩子，本 crate 不依赖日志实现。
