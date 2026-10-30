# soma-terminfo

保留原始字节的 terminfo 数据库查找、typed capability 查询与 ncurses 6.6 语义的参数展开。
只依赖 `std`、`soma-text`、`terminfokit`、`bstr` 与 `rustix`，不依赖 Soma 上下文。

## 它解决什么问题

终端能力来自外部 terminfo 数据，读取与参数解释不应依赖 TTY owner、根状态或用户错误表示。
独立后，由 Cargo 在编译期隔开这些领域依赖；调用方负责将 `LoadError` 映射成自己的错误。
拆出过程与理由见[设计](../../docs/text-terminfo-extraction-design.md)。

## 公开接口

| 项 | 作用 |
|---|---|
| `load`、`LoadError` | 按固定搜索顺序读取数据库，区分 hardcopy、缺失条目与无数据库 |
| `Database::{flag, number, string}` | 按 ASCII 短名查询 typed capability，保留 string 的原始字节 |
| `tparm::{Variables, Param}` | 显式持有跨调用的 uppercase 变量与 typed 参数 |
| `tparm::{expand, expand_into}` | 展开 capability，返回拥有型字节或复用调用方的缓冲区 |

`terminfokit` 只负责二进制解码与能力元数据，不采用它的数据库搜索或参数解释器。
本 crate 不链接 ncurses，不调用外部 `tput`/`infocmp`，但仍需外部 terminfo 数据；固定默认数据目录、
`TERMINFO`、`HOME/.terminfo`、`TERMINFO_DIRS` 的顺序与 `hex:`/`b64:` 支持不变。
候选文件仍以非阻塞方式打开，仅接受 regular file 并有界读取。

## 谁依赖它

生产代码只有 `soma-tty` 依赖本 crate。它的 crate 根写 `use soma_terminfo as terminfo;`，内部使用
`crate::terminfo::…`；soma-reach 也通过同一别名使用公开 API。
TTY 的 features、overrides、padding 剥除与能力快照发送仍由调用方拥有。

## 测试

```sh
just test-lib          # 含 -p soma-terminfo
```

数据库与参数展开的单元测试随实现在本 crate 自己的 libtest 二进制里运行；固定 ncurses fixture
留在仓库 `tests/fixtures/`，普通测试不链接 ncurses。复用缓冲区的零分配组合测试在
`src/tty/term.rs`，使用 `soma-tty` 测试构建声明的计数分配器。文档示例中的 capability 查询需要可读的 `xterm` 数据。
真实 PTY 与固定参考入口见 [`tests/README.md`](../../tests/README.md)。
