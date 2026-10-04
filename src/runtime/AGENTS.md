# Runtime 领域

## 概览

`runtime/` 是唯一基于 Tokio 的事件与资源运行时，提供 current-thread runtime builder
和各应用角色使用的原语；它不是可选择的后端层。

## 定位

| 关注点                                                       | 位置                                       |
| ------------------------------------------------------------ | ------------------------------------------ |
| runtime 构建、crate 内模块表、`BufferLineEnding`             | `mod.rs`                                   |
| 原始字节缓冲 `Buffer` 与按 EOL 风格取行（`take_line_bytes`） | `buffer.rs`                                |
| runtime 启动前跨 daemon fork 的信号掩码准备与交接            | `bootstrap.rs`                             |
| 带 slot 与 generation 的资源标识 `ResourceId`                | `identity.rs`                              |
| FD 所有权、注册与就绪 I/O                                    | `fd.rs`、`io.rs`                           |
| 有界队列与流控                                               | `channel.rs`、`flow.rs`、`slots.rs`        |
| deadline 与信号唤醒                                          | `deadline.rs`、`signal.rs`                 |
| 资源生命周期 census 与 probe                                 | `witness.rs`、`census.rs`、`probe.rs`      |
| 可选 USDT probe，仅在 `cfg(feature = "usdt-probes")` 下编译  | `trace.rs`                                 |
| 原生契约与 owner 测试                                        | [`tests/README.md`](../../tests/README.md) |

## 局部约束

- Tokio 是唯一的产品事件后端。不要加入后端选择、遗留实现或运行时 fallback。
- 区分描述符所有权、就绪注册、lease、排队工作和 task join 债务；表项消失不能证明底层资源已经释放。
- 资源计数只用于诊断。计数状态（`witness` 与 `channel` 账本）和 probe 记录（`probe.rs`）只在
  `cfg(soma_internal_resource_probe)` 下存在，各自通过计数版/空版孪生实现，因此调用点不带
  cfg。census 遍历及 owner census 入口只在该 cfg 下编译。生产代码从不为计数检测
  `cfg(test)`：断言账本计数的测试在各自 `mod tests` 内以 `#[cfg(soma_internal_resource_probe)]`
  门控，并通过 `just resource-probe` 运行。任何生命周期改动都用
  [`tests/README.md`](../../tests/README.md) 中列出的具名测试和隔离运行时流程验证。
- `runtime/` 是 OS/资源边界，不要把命令或 session
  策略迁入这里。调用方可见行为与上级指南的兼容性契约保持一致。
