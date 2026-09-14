# 与固定 tmux 基线的行为差异

本文件记录已经明确确认并获用户授权的行为差异，不是完整兼容性清单。
对照基线为 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`）；
当前验收平台为 Linux x86_64 GNU。

## 环境预构造发生 OOM 时的子进程行为

**授权日期：2026-09-14。状态：已实现，定向失败注入与正常路径回归通过；合并 WP3 独立门禁已返回
APPROVE / HIGH、blocker NONE。** 门禁裁定、审计条件与保留限制见
`_ref/progress/tokio-migration/evidence/wp3-process-gate-review.md`。该门禁不扩大本文件的授权范围，
也不表示 Tokio 已接入生产或迁移完成。

### 原行为

固定基线 `environ.c` 的 `environ_push` 在 child 中分配环境指针表，再逐项调用 `setenv`，
但不检查这些 `setenv` 的返回值。如果某次 `setenv` 因内存不足而失败，child 可能缺少部分
环境变量，随后仍然执行目标程序。

这不表示原版的所有 OOM 都会继续执行：创建初始环境指针表的 `xcalloc` 失败原本就会终止
该进程。这里记录的差异仅针对预构造替代逐项 `setenv` 后的环境准备失败。

### 新行为

为保证 fork 后不再调用分配器，job/pane 所需的完整 raw 环境在父侧预构造。若实际选中的
环境准备因 OOM 失败，在 fork 本身成功的情况下，由 child 在环境安装阶段异步 `_exit(1)`，
不使用不完整的环境继续执行。

- server 不因这项准备失败退出。
- 不新增父侧同步启动错误，也不新增等待 child exec 结果的 error pipe。
- socketpair、fork、forkpty 本身失败时仍走原有同步失败路径。
- 未选中的 cwd/PWD 候选环境准备失败，不影响实际选中且准备成功的候选。
- 不以改选 cwd、丢弃环境变量或回退到其他环境的方式掩盖选中候选的准备失败。

### 授权范围

用户已明确允许上述资源耗尽时的边界差异，并要求写入本文件。此授权不扩大为任意 OOM
策略变更，也不覆盖既有 job、pane、bufferevent 等对象的分配失败处理。

正常路径的原始 argv/env 字节、环境过滤与顺序、PATH 搜索、SHELL 覆盖条件、cwd/PWD
选择及父侧恢复规则仍须保持；tmux 业务算法、调度/消费、水位、超时与测试断言不因此放宽。

### 验证要求

须以失败注入确认：选中环境准备失败时，父侧仍按成功 fork 的原流程继续，child 后续退出 1；
未选中候选失败时仍正常 exec；父侧 libc `environ` 指针和内容不变；child 不调用 allocator、
日志或事件后端。还须通过正常路径的 raw bytes、环境顺序、cwd/PWD 及隔离进程回归。

2026-09-14 的负责人验证：`cargo test --workspace --locked --lib process_spawn -- --nocapture
--test-threads=1` 通过。实际 `job_run` 覆盖选中 OOM 后父侧返回 job、child exit 1、EOF/completion，
以及未选中候选 OOM 仍成功 exec；实际运行前后父 libc 环境指针与内容不变。
pane 以相同 preparer 的真实失败注入、`fdforkpty` 和生产 trampoline 验证异步 exit 1，正常
prepared envp 另验证 raw-byte 输出和父环境不变；**没有直接对完整 `spawn_pane` 对象图做 OOM
注入**，该函数的失败标志转发和原父侧流程由 `process_spawn_pane_source` 守卫覆盖。
两类 child 均启用带正负控制的 Rust allocator trap；这不等于监测了任意第三方 C allocator。

正常 CLI/PTY/argv/env/cwd 探针在固定 C 与 Rust debug/release 上通过；合并后
`just verify --full` 为 151/151 PASS。具体身份、命令及原始失败保留于
`_ref/progress/tokio-migration/evidence/wp3-process-manual-qa.md`。额外 release 完整回归仍有
已记录的 `prompt-words-history` 失败；本项通过不将其改写为 PASS，也不表示 Tokio 迁移完成。
