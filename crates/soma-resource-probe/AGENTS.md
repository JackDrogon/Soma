# soma-resource-probe

Soma 自己的内部资源诊断：资源存活见证、census，以及 control 背压、pane pipe 与关闭等场景的快照与决策记录。
probe 构建（`--cfg soma_internal_resource_probe`）才计数与记录；普通构建保留签名相同的零成本孪生。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `recorder.rs` | `ControlDecisionReason`；`imp` 的两个孪生：probe 构建的记录实现与普通构建的空实现 |
| `witness/` | 描述符、反应堆注册与 payload 的存活见证；普通构建的 carrier 保留资源所有权，见证本身零大小 |
| `census/` | 按 owner family 汇总的资源 census 与快照，只在 probe cfg 下编译 |
| `test_fixtures.rs` | 私有测试夹具：census 的 family 表 |

## 设计约束

- 两个孪生的可见性与签名必须一致，调用点不写 cfg；改了任一侧，`just typecheck-probe` 也要过。
- 读起来有成本的输入一律以闭包传入，空孪生从不调用它们；不要为探针在调用方提前计算。
- 不依赖 `soma-runtime` 或第三方库；只有 probe 构建的测试依赖 `soma-test-harness`。
- 计数跟着值走：表项消失不能证明资源已释放，见证不持有资源，不延长被观察对象的生命周期。
- 计数状态与记录只在 probe cfg 下存在，生产代码不为计数检测 `cfg(test)`；断言计数的测试用该 cfg 门控。
- 探针只观察、不改变行为：记录失败不影响调用方，记录点不改变借用或执行顺序。
- 它记录的是 Soma 的具体场景，不是可独立使用的基础库，所以没有 `README.md`。

## 测试归属

- 单元测试跟随被测模块；`test_fixtures` 只在 `cfg(test)` 下编译，供本 crate 的 census 测试使用。
- 计数测试经 `just resource-probe` 运行；普通构建保留 recorder 的空孪生测试。
