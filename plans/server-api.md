# server 按“请求 → 服务”重组计划

- **已被取代**：方案改由评审稿 [`docs/client-server-protocol-design.md`](../docs/client-server-protocol-design.md) 承载，评审通过前不执行；下文是早期草稿。
- 状态：2026-10-20 用户提出（“server部分感觉混在一起，没有那种rpc的感觉，不是api分发”），lead 按既有授权（“design和plan的事情你自己做”）设计并执行。
- 设计与证据：`_ref/progress/server-api/`（`design.md` 为唯一方案正文）。
- 约束：不改用户可见行为、协议字节和帧处理时点；不加 trait 或动态派发；沿用 DDD 设计原则与源码规则。

| 阶段 | 内容 | 退出条件 |
|---|---|---|
| A | client → server 请求解码成 `process::ClientRequest`；`app` 里一个路由 `match` 把每个请求交给一个服务入口；删除四层分发 | 入站只有解码与路由两个 `match`；`just verify --full` 全 PASS |
| B | `src/server/` 按服务分目录（client、session、window、pane、notify、io）；拆掉 `ServerActions`；调用方改为 `server::<服务>::<入口>` | `ServerActions` 删除；`verify --full` 与成本门通过 |
