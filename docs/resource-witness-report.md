# 资源见证报告契约

本文说明插桩资源 runner 的场景、报告及判据；运行命令见 [tests/README.md](../tests/README.md#资源诊断)。

## 构建与场景边界

内部资源诊断使用独立构建并立即冻结的 binary，不把插桩结果写回无插桩性能记录。runner 只接受
`soma_internal_resource_probe` cfg build，后端只有 Tokio，没有后端参数或第二次后端构建。

`just resource-probe` 将二进制构建到 `target/probe/`，不覆盖常规 `target/debug/tmux`；还用 probe cfg
运行全部 lib 测试及 `soma-runtime`、`soma-tmux-transport` 的全 feature doctest。census、ledger 等
probe-only 公开项的示例只在这里编译运行。依赖 ledger 计数的单测在 `mod tests` 内以
`#[cfg(soma_internal_resource_probe)]` 门控，普通 `just test-lib` 不含它们。

负控直接写在这些 probe cfg 单测里：持有资源时计数离开基线，释放后回到基线，基线与释放后 `faults` 都为 0。
报告只是 probe 场景本身的诊断，场景 PASS 不等于全部资源验收。

runner 每次只读挂载 binary 后，在自己拥有的 bwrap server 中运行：

- 各 20 次 pane、job、transient peer 与 delayed timer 生命周期；
- 8 MiB control 水位场景；
- 1 MiB detached `pipe-pane -O` 慢消费者场景。

## 报告与原始记录

| 产物 | 契约 |
| --- | --- |
| `evidence/report.json` | `schema` 7，保存 snapshots、summaries、artifacts、shutdown 与场景 `status` |
| `evidence/internal-resource-probe.log` | 逐观察点原始 trace；资源与 shutdown 记录为 `schema` 5 |
| control 场景 summary | 保持 `schema` 2 |

`artifacts` 保存 binary、binary receipt、原始 trace、runner actions、driver argv 的路径与哈希。
`shutdown` 按 `before`、`after` 有序保存完整计数和诊断，`status` 表示 probe 场景是否通过。
资源记录是 6 项原生计数，另带 `coverage`、`faults` 与 `first_fault`：

| 计数 | 来源 |
| --- | --- |
| `tasks_live` | 角色线程上仍存在的任务 future（`soma-turn` 的 `task_census`）；取消但尚未析构的仍计入，已完成的不计 |
| `streams` | 角色资源表（`soma_resource::io::Io`）里的表项数 |
| `owned_fds`、`registrations` | 描述符与反应堆注册的 witness |
| `payload_bytes`、`payload_storage` | 各 owner 自报的缓冲加上 payload witness；字节与背后的存储分列 |

## witness 计数与覆盖

`owned_fds`、`registrations` 与 payload witness 由值自身携带（`crates/soma-runtime/src/witness/`），不由
owner 表遍历推断：随 handoff 转移或在 owner 析构后仍存在的资源保持可见。任务计数同理，计数器挂在
任务 future 自己身上，future 析构才减一。

8 个 owner family（`streams`、`tasks`、`control`、`job`、`file`、`peer`、`tty`、`scm-rights`，表在
`crates/soma-app/src/resource_census.rs`）必须全部自报；`coverage` 非 `complete` 或 `faults` 非 0 一律失败，
未接线的域不能显示为干净的零。**`complete` 只表示覆盖契约成立，不是通过判据。**

`scm-rights` 域从取得所有权起计数：`proc_send` 收到的裸 fd 与 `recvmsg` 产生的描述符各自携带
witness，计入 `owned_fds`。dispatch 只借描述符给 imsg buffer；consumer 取走后由持有它的 client
继续计数，直到打开成资源表里的流（改由流的 witness 计数），或真正关闭。

## 静止点与 shutdown

pane、job、peer、timer 各阶段最多观察 120 次，间隔 50ms；必须连续三次完整分类精确回到 baseline，
保留全部原始样本。命令 client 退出不代表 server 已处理 EOF 与 deferred free；达到观察上限仍不等、
trace 丢弃或必需队列转换缺失均失败。

- `before`：driver 开始 shutdown 时写入，仍持有全部流与任务，必须是完整 census。
- `after`：role 在 RoleDriver 与 role 进程析构后写入，此时只剩任务计数可报，`coverage` 固定为其余 7 个 family；
  断言任务计数与全部 witness 计数归零。

没有中间的 `joined` 阶段：任务不再有 join，流与任务随各自 owner 的作用域在 driver 与根析构时释放，只有 `after` 能证明。

pre-shutdown 完整相等与原有总 deadline 不变。判据由 `tests/e2e/resource_contract.py` 提供给
`check-resource-probe.py`，其确定性测试只验证工具，不替代真实 runner 场景。
