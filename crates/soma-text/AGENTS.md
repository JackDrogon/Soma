# soma-text

保留原始字节的纯文本工具；它是什么、公开什么见 [README](README.md)。本文件讲内部布局与约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `utf8/` | UTF-8 字符存储与编解码、码点与片段迭代、C 空白字节分类 |
| `width/` | 宽度表、文本度量、填充、清洗与 UTF-8 可见化 |
| `vis.rs`、`decoder.rs` | OpenBSD 字节可见化与反向解码 |
| `base64.rs` | 保留 glibc libresolv 语义的 base64 |
| `strtonum.rs`、`number.rs`、`float.rs` | 有界十进制解析、数字前缀扫描、C 浮点常量解析 |
| `c_string.rs` | 首个 NUL 前的字节视图（全仓唯一实现） |
| `fnmatch.rs`、`posix_regex.rs` | shell 通配匹配；保留 tmux 大小写折叠与捕获偏移约定的字节正则 |
| `test_fixtures.rs` | 本 crate 私有的测试夹具 |

## 设计约束

- 不含 tmux 领域策略：不调用日志或 fatal，不读选项，不持字符表等身份；packed 字符与字符表在 `soma-char`。
- 宽度表默认不加载 tmux 策略，`codepoint-widths` 的接线在 `soma-config`。
- `test_fixtures` 只在 `cfg(test)` 下编译，仅供本 crate 的测试使用。
