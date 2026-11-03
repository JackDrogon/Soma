# soma-runtime

Soma 在 Tokio 与操作系统之上的适配层；它是什么、提供什么见 [README](README.md)。本文件讲内部布局与约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `runtime_startup.rs`、`bootstrap_signals.rs` | current-thread runtime 构建；daemon fork 前后的信号掩码交接 |
| `fd.rs` | 描述符分类（反应堆能否等待）与按类选流 |
| `stream/` | PTY、终端、普通描述符与 peer socket 的 Tokio 流适配器；共用 `AsyncDescriptor` 的注册与「就绪后调用一次」原语，socket 的 `recvmsg`/`sendmsg` 规则在 `PeerSocket` 自己。普通文件与内存设备用 `BlockingFdStream`：不注册反应堆，读写阻塞调用线程 |
| `signal.rs` | 信号计数与唤醒（定时器记录表在 `soma-timer`） |
| `buffer.rs` | 原始字节缓冲与按 EOL 取行 |
| `witness/`、`census/` | 描述符、反应堆注册与 payload 的 witness，以及 census 累加器，只在诊断 cfg 下计数 |
| `trace.rs` | USDT probe，只在 `usdt-probes` feature 下编译 |
| `test_fixtures.rs` | 私有测试夹具：PTY 与 census 的 family 表 |

## 设计约束

- runtime 不出现领域词；领域概念与 owner 身份放在它上面的 crate。资源表、读写循环与任务调度不在这里（`soma-resource`、`soma-turn`）。
- Tokio 是唯一的产品后端，不加后端选择、遗留实现或运行时 fallback。
- 区分描述符所有权与就绪注册：表项消失不能证明底层资源已释放，witness 跟着值走。
- 计数状态与 probe 记录只在 `cfg(soma_internal_resource_probe)` 下存在，普通构建是签名相同的空孪生，调用点不带 cfg；
  生产代码不为计数检测 `cfg(test)`。断言计数的测试用该 cfg 门控，经 `just resource-probe` 运行。
- 流读入的是原始字节，原样交给资源表；描述符以拥有型类型持有。
- `usdt-probes` feature 编译 `trace` 的 USDT provider，普通构建没有 probe；probe 名与参数是外部 collector 的契约，
  调用点随重组消失时整项删除并记入 `docs/perf-observability.md`，不留永不触发的 location。
- 生命周期改动用 [tests/README.md](../../tests/README.md) 列出的隔离入口与 [资源探针报告](../../docs/resource-witness-report.md) 验证。

## 测试归属

- `test_fixtures` 只在 `cfg(test)` 下编译，供本 crate 测试使用；其他 crate 经公开 API 自己搭场景。
- 需要 PTY 或 fork 的场景在私有 bwrap sandbox 子进程里跑；需要角色 driver、TTY 或进程类型的组合测试放在对应上下文。
- 测试在本 crate 的 libtest 二进制运行，路径从本 crate 模块开始（如 `census::resource_census::tests::…`）。
