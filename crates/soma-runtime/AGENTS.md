# soma-runtime

Soma 唯一的事件与资源运行时，建在 current-thread Tokio 之上；它是什么、提供什么见 [README](README.md)。本文件讲内部布局与约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `runtime_startup.rs`、`bootstrap_signals.rs` | current-thread runtime 构建；daemon fork 前后的信号掩码交接 |
| `io_context.rs` | 最底层的 I/O 借用块与 task 准入的唯一实现 |
| `io_resources/`、`fd.rs`、`identity.rs` | 资源表、描述符租约、资源生命周期；描述符分类；资源身份 |
| `native_endpoint/` | 融合进角色回合的双向 endpoint 与就绪队列 |
| `channel/` | 有界 owner channel 与计数账本 |
| `flow/` | 写确认、终止 fence 与传输载荷计量 |
| `signal.rs` | 信号计数与唤醒（定时器记录表在 `soma-timer`） |
| `turn_clock.rs`、`pending_work.rs`、`turn_queue.rs`、`deferred_frees.rs` | 回合工具：时钟、待处理工作 fence、分批队列、safe point 回收 |
| `buffer.rs` | 原始字节缓冲与按 EOL 取行 |
| `io_terminal.rs` | 流传输与融合 endpoint 共用的读配额与终止原因 |
| `witness/`、`census/` | 资源生命周期 witness 与 census，只在诊断 cfg 下计数 |
| `trace.rs` | USDT probe，只在 `usdt-probes` feature 下编译 |
| `test_fixtures.rs` | 私有测试夹具，包括 `EndpointHarness` 与 PTY 场景 |

## 设计约束

- runtime 不出现领域词；领域概念与 owner 身份放在它上面的 crate。
- Tokio 是唯一的产品后端，不加后端选择、遗留实现或运行时 fallback。
- 区分描述符所有权、就绪注册、租约、排队工作与 task join 债务：表项消失不能证明底层资源已释放。
- 计数状态与 probe 记录只在 `cfg(soma_internal_resource_probe)` 下存在，普通构建是签名相同的空孪生，调用点不带 cfg；
  生产代码不为计数检测 `cfg(test)`。断言计数的测试用该 cfg 门控，经 `just resource-probe` 运行。
- endpoint 读入的是原始字节，原样追加给 owner；描述符以拥有型类型持有，owner 保留句柄直到关闭完成。
- `usdt-probes` feature 编译 `trace` 的 USDT provider，普通构建没有 probe；probe 名与参数是外部 collector 的契约，不随内部重组改动。
- 生命周期改动用 [tests/README.md](../../tests/README.md) 列出的隔离入口与 [资源探针报告](../../docs/resource-witness-report.md) 验证。

## 测试归属

- `test_fixtures` 只在 `cfg(test)` 下编译，供本 crate 测试使用；其他 crate 经公开 API 自己搭场景。
- 需要 PTY 或 fork 的场景在私有 bwrap sandbox 子进程里跑；需要角色 driver、TTY 或进程类型的组合测试放在对应上下文。
- 测试在本 crate 的 libtest 二进制运行，路径从本 crate 模块开始（如 `census::resource_census::tests::…`）。
