# text 纯文本工具

`soma-text` 是不含 tmux 领域策略的独立字节文本工具 crate；所有上下文都可依赖它。
使用方的 crate 根写 `use soma_text as text;`，内部照旧写 `crate::text::…`；本 crate 内部写 `crate::…`。
下表“位置”列相对本 crate 的 `src/`；说明里的 `src/<ctx>/…` 指仓库根下的上下文。

| 关注点                                               | 位置          |
| ---------------------------------------------------- | ------------- |
| 模块装配与重导出                                     | `lib.rs`、`utf8/mod.rs`、`width/mod.rs` |
| C 空白字节分类（含 vertical tab）、可打印 ASCII | `utf8/bytes.rs`（`is_c_space`） |
| C 字符串的“遇首个 NUL 截断”视图（唯一实现，全仓共用） | `c_string.rs`（`c_string_bytes`） |
| 有界十进制解析与具名错误 `StrtonumError`             | `strtonum.rs` |
| OpenBSD 字节可见化与固定 `VisFlags`                  | `vis.rs`      |
| OpenBSD 转义字节解码（`Decoder`、`strunvis`）        | `decoder.rs`  |
| base64（glibc libresolv / tmux `compat/base64.c` 契约的 `b64_ntop`/`b64_pton`；OSC 52 剪贴板与 terminfo `b64:` 共用） | `base64.rs` |
| UTF-8 字符存储与扩展码点编解码 `Utf8Char`；码点迭代 `Codepoints`；片段迭代 `TextPieces` | `utf8/utf8_char.rs`；`utf8/codepoints.rs`；`utf8/text_pieces.rs` |
| `WidthTable`；纯文本度量、填充、清洗及 UTF-8 可见化 | `width/width_table.rs`；`width/measured_text.rs` |
| 测试辅助 | `test_support.rs` |

- 只依赖 std/core 和外部 crate `bitflags`、`unicode-width`，不依赖其他 Soma crate；此边界由 Cargo 依赖保证。
- 不调用其他上下文拥有的根日志或 fatal 宏，不持有根状态、选项或 grid 字符身份。
- 单元测试留在实现文件末尾，在本 crate 自己的 libtest 二进制里运行，不使用外置测试文件。
- tmux 命名策略在 `src/kernel/name.rs`，共享 packed 字符身份在 `src/kernel/packed_char.rs`。
- `src/kernel/utf8/` 的 `WidthTableExt`、`Utf8CharExt` 是只借宽度表的静态诊断包装；根直接分持
  两张共享表，packed 调用只借字符表。width 配置接线在
  `src/config/widths.rs`，借用持有者的表并就地更新。 `WidthTable` 默认不加载 tmux 策略；text
  的算法从迭代器消费字符，日志/fatal 不进入 text。
