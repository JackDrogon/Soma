# soma-resource-probe

Soma 自己的内部资源探针：在 control 背压、pane pipe 与关闭等场景里记录资源快照与决策，供诊断脚本核对。
probe 构建（`--cfg soma_internal_resource_probe`）才记录；普通构建编译一个签名相同的空孪生，什么也不链接。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `recorder.rs` | `ControlDecisionReason`；`imp` 的两个孪生：probe 构建的记录实现与普通构建的空实现 |

## 设计约束

- 两个孪生的可见性与签名必须一致，调用点不写 cfg；改了任一侧，`just typecheck-probe` 也要过。
- 读起来有成本的输入一律以闭包传入，空孪生从不调用它们；不要为探针在调用方提前计算。
- 只有 probe 构建依赖 `soma-runtime`（读它的 census）；普通构建不能引入任何依赖。
- 探针只观察、不改变行为：记录失败不影响调用方，记录点不改变借用或执行顺序。
- 它记录的是 Soma 的具体场景，不是可独立使用的基础库，所以没有 `README.md`。
