# soma-text

保留原始字节的纯文本工具：UTF-8 编解码与字符存储、显示宽度、vis/unvis、base64 和 C 风格数字解析。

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

## 测试

```sh
just test-lib          # 含 -p soma-text
```

接口契约与示例见 [rustdoc](src/lib.rs)；拆分理由见[设计](../../docs/text-terminfo-extraction-design.md)，文件布局与维护约束见 [AGENTS.md](AGENTS.md)。
