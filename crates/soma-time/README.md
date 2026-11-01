# soma-time

保留 C 时间接口语义的日历转换与 strftime 格式化工具，复现 glibc 的
`localtime_r`、`gmtime_r`、`ctime_r` 与 `strftime`，LC_TIME 数据来自 `pure-rust-locales`。

## 公开接口

| 项 | 作用 |
|---|---|
| `localtime`、`gmtime` | 将 Unix 秒转换为本地或 UTC 日历快照 `Calendar` |
| `ctime` | 返回本地时间的英文日期字节串，带末尾换行 |
| `Calendar` | 读取 C 日历字段，按 strftime 规则写入有界缓冲或生成时钟显示字节 |
| `TimeLocale` | 启动时捕获 LC_TIME 选择，或显式使用 `POSIX` |

## 测试

```sh
just test-lib          # 含 -p soma-time
```

接口契约与示例见 [rustdoc](src/lib.rs)；拆分理由见[重组计划](../../plans/crates-reorg.md#4-c1soma-time)，生成数据与文件布局见 [AGENTS.md](AGENTS.md)。
