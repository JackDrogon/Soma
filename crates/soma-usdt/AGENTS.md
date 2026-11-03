# soma-usdt

给外部 tracer 的 USDT 标量事件；不承载内部资源 census，也不记录终端、命令参数或环境载荷。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `lib.rs` | crate 文档与 feature 门控的模块声明 |
| `trace.rs` | `soma` USDT provider、触发入口与参数延迟求值的单元测试 |

## 设计约束

- `usdt-probes` feature 才编译 `trace` 与 `usdt` 依赖；普通构建没有 probe。
- probe 名与参数是外部 collector 的契约；调用点消失时删除对应 probe，并更新 `docs/perf-observability.md`。
- 参数只允许标量元数据，求值闭包只在 tracer 启用 probe 后执行；不采集或上传终端内容。
- provider 只定义一份；宏生成代码的 unsafe 边界限定在 `trace.rs`。

## 测试归属

- 单元测试在 `trace.rs` 末尾，随 `usdt-probes` feature 编译；验证未启用 tracer 时参数闭包不执行。
- 本 crate 只服务 Soma 的外部追踪契约，不是独立通用库，不建 `README.md`。
