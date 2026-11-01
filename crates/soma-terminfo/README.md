# soma-terminfo

保留原始字节的 terminfo 数据库查找、typed capability 查询与 ncurses 6.6 语义的参数展开。
需要外部 terminfo 数据，不链接 ncurses，也不调用外部 `tput`/`infocmp`。

## 公开接口

| 项 | 作用 |
|---|---|
| `load`、`LoadError` | 读取数据库与报告加载错误 |
| `Database::{flag, number, string}` | typed capability 查询 |
| `tparm::{Variables, Param}` | 展开变量与 typed 参数 |
| `tparm::{expand, expand_into}` | 展开 capability，返回字节或复用调用方缓冲区 |

## 查找与展开规则

规则取自固定的 ncurses `6.6` Linux 构建配置：

- 查找顺序：`TERMINFO`、`$HOME/.terminfo`、`TERMINFO_DIRS`，然后是固定默认目录
  `/home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/share/terminfo`、`/etc/terminfo`、`/lib/terminfo`、
  `/usr/share/terminfo`。`TERMINFO_DIRS` 的空元素表示第一个默认目录。用到 Cellar 的数据目录并不依赖它的 C 库。
- 只用首字节子目录布局，没有 hex 目录或 hashed database 后端；环境变量照常读取，不另加 AT_SECURE 限制。
- 支持名称与文件别名、symlink、扩展能力，以及 `TERMINFO` 的 `hex:`/`b64:` 内联数据；`b64:` 同时接受标准字母表和
  ncurses quickdump 的 URL-safe 字母表。
- 候选文件以非阻塞方式打开，只接受 regular file，读取有上限。名称区按原始字节匹配，不要求名称、描述或扩展
  capability 名是 UTF-8：只在交给 decoder 的临时副本里等长替换不用的名称元数据；与 string value 共用的非法字节
  保持原样，由 decoder 拒绝该候选。
- 参数展开移植 ncurses 的 typed 参数分析与解释：保留原始字节，检查参数数量与类型，大写变量跨调用保留，结果在首个
  NUL 处截断（同 C 字符串）。

## 测试

```sh
just test-lib          # 含 -p soma-terminfo
```

文档示例中的 capability 查询需要可读的 `xterm` 数据；真实 PTY 与固定参考入口见 [tests/README.md](../../tests/README.md)。
接口契约见 [rustdoc](src/lib.rs)，拆分理由见[设计](../../docs/text-terminfo-extraction-design.md)，维护约束见 [AGENTS.md](AGENTS.md)。
