# soma-text

保留原始字节的纯文本工具：UTF-8 编解码与字符存储、显示宽度、vis/unvis、base64 和 C 风格数字解析。
只依赖 `std`、`bitflags` 与 `unicode-width`，不依赖其他 Soma crate。

## 它解决什么问题

各上下文共用字节分类、字符编解码与宽度计算，但这些算法不应依赖命名、选项、日志或 packed 字符身份等领域策略。
将它们独立后，底层库也能复用同一套实现，领域依赖由 Cargo 在编译期隔开。
拆出过程与理由见[设计](../../docs/text-terminfo-extraction-design.md)。

## 公开接口

| 项 | 作用 |
|---|---|
| `is_c_space`、`c_string_bytes` | C 空白字节分类与首个 NUL 前的字节视图 |
| `strtonum`、`StrtonumError`、`number` | 有界十进制解析、具名错误与十进制前缀扫描 |
| `parse_c_float`、`hex_float_magnitude` | C 浮点常量解析与十六进制浮点舍入 |
| `vis`、`strunvis` | OpenBSD 字节可见化及反向转义解码 |
| `base64::{b64_ntop, b64_pton}` | 保留 glibc libresolv / tmux 边界语义的 base64 编解码 |
| `utf8` | 字符存储、增量解码、码点与原始字节片段迭代 |
| `width` | 可替换宽度表、度量、填充、清洗及 UTF-8 可见化 |

宽度表默认不加载 tmux 策略；命名、诊断与 `codepoint-widths` 配置接线仍由调用方拥有。
更细的定位与局部约束见 [`AGENTS.md`](AGENTS.md)。

## 谁依赖它

所有 Soma 上下文都可依赖本 crate。使用方的 crate 根写 `use soma_text as text;`，代码里的
`crate::text::…` 路径不变；本 crate 内部写 `crate::…`。

## 测试

```sh
just test-lib          # 含 -p soma-text
```

单元测试随实现在本 crate 自己的 libtest 二进制里运行，覆盖字节分类、数字解析、vis/unvis、base64、
UTF-8 存储与片段恢复，以及宽度覆盖和清洗边界。`test_support` 只供本 crate 的测试使用。
