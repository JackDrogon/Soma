# soma-time

日历转换与 C 语义的 strftime；它是什么、公开什么见 [README](README.md)。本文件讲内部布局与约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `conversion.rs`、`calendar.rs` | `localtime`/`gmtime` 与日历快照 |
| `formatter.rs`、`spec.rs`、`era.rs`、`time_writer.rs` | strftime：格式上下文、转换说明、纪元与有界输出 |
| `time_locale.rs` | LC_TIME 选择 |
| `lc_time/` | LC_TIME 名字与模板；`data.rs` 由 `scripts/gen-lc-time.py` 生成 |

## 设计约束

- `lc_time/data.rs` 是生成文件，不手改；升级 `pure-rust-locales` 后重新生成，由逐 locale 对照测试守住一致。
