# 栈安全验证与失败摘要

这是原工作记录和两个实现者报告的整理摘要，不是重新运行测试，也不替代原始门禁报告。

- 基线来自 `deep-tests-runtime-final.log`：14 项中 3 PASS、11 个明确 SIGABRT / stack overflow，无 OOM 或 timeout；归档的 stack-baseline 摘录保留所有场景。
- 原 AST 实现报告：最终 `just test-lib deep_stack --nocapture` 14/14；parser 39/39，固定 transcript `8_597_205_528_742_223_290` 不变；日志固定 42 行顺序先在旧版后在新版通过。
- 最终命令树实现报告：cmd 的原 8 个深栈用例通过，命令相关回归 94/94；command transcript `7_502_695_116_266_572_114`、arguments transcript `15_248_573_545_854_796_605`、parser transcript 均保持。
- 原始 AST drop、隐式错误清理、成功/失败 build、final Rc、共享 diamond 的最后 owner、Weak 观察者与 flag 子块都有覆盖；打印四种根模式及局部 NUL、判空规则有定向测试。
- 全门禁摘要：Cargo 2391/2391、固定上游 151/151、差分与 resource-probe 全通过，PASS、partial=false，无 FLAKY；verify 原始报告于 2026-10-07 删除，只能称工作记录摘要。

## 为什么做与测量失误

2026-10-05 03:30 UTC 用户要求“保证不管多少层都不会栈溢出”，并要求同时优化性能。约束落实为原生调用栈不随树深度增长，不修改固定语法上限，不承诺无限堆或输出。

Oracle 核对指出：关闭日志时 `log_debug!` 参数已短路；浪费是宏外的递归树访问与 prefix 构造。ESCAPED 只改根列表分隔符，嵌套为空 flags，不是指数转义。

初次回归 runner 错把 crate 前缀带入 libtest --exact，零测试防护先失败；修正后才得到真实产品红基线。首次生命周期 filter 以 `-` 开头被当选项（exit 2），带参数叶子的 `bind-key x` 深链触及语法上限（exit 101）；改用合法 confirm-before 链，不降低限制或测错误路径。

复制归因实验的 Valgrind 遇 CPU 指令 SIGILL，普通 perf 受 `perf_event_paranoid=4` 限制，后只对自有 benchmark 进程使用授权的 `sudo -n perf`。部分报告管线在 pipefail 下 exit 141，不能把整条命令标成功。采样与 annotate 原件已清理，转发停顿结论只留摘要，现归类为推断。
