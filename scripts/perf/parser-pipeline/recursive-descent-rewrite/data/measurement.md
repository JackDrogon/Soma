# 正式纯解析测量与历史证据身份

来源：2026-10-05 正式仓库 Criterion 报告及 full.log 的整理摘录；不是本次重新测量。

- Linux x86_64；rustc `1.100.0-nightly`，commit `6eeff9a52c3e35c4c4cbf5651f342dcd2191866f`，LLVM 23.1.1。
- Criterion 0.8.2；opt-level 3、thin LTO、codegen-units 1；CPU 7、SMT sibling 55、schedutil，未改系统设置，不声称无干扰。
- 每侧 30 samples，warmup 1 s、目标 measurement 2 s，95% CI。逐负载先 table 后 descent，不是随机多轮配对。
- `iter_batched_ref(PerIteration)` 返回拥有型 AST：lexer/grammar/AST 生成与真实关闭日志检查计时；setup、build、返回 AST Drop 不计时。这里的关闭日志检查仍取互斥锁。
- `criterion.csv` 的估计来自原 JSON 的 slope，synthetic10k 使用 mean；与 full.log 对照到其显示精度。区间为各侧耗时区间，未计算比值区间。
- executable SHA-256：`032b225ba85a6306e51365c067946f47fe7f819493c5e0665a377c57804a09e2`。
- Cargo.lock SHA-256：`f61d0329edce91de3367fcfb003e09fccda25077e9219019fa27794f47045803`。
- 源码与 benches 汇总 SHA-256：`76f14a036c48d1bd60262ac178ab1e4c31605ca87aae3798dbac57ec7dab2ace`。
- 预检：default-bindings308 为 33413 B / 958 commands / 553 blocks / 深度 4；synthetic10k 为 945590 B / 26632 commands / 15238 blocks / 深度 4；blocks2499 为 37494 B / 2500 commands / 2499 blocks / 深度 2499；两侧拓扑和词字节相同。

## 历史口径更正

手写 `Instant` harness 交替先后顺序，但只留下每侧中位数，未保留逐轮表；`parse_config` 包含 build 和返回列表清理，旧 grammar-only 补丁返回 usize，AST 在计时函数内释放。原标签 319 错误，outcome 明确为 308/308；保留原数值不改写。

隔离 Criterion 原型把日志探针固定 false，不能和正式保留日志检查的结果混算。原型 samples 与正式 samples、编译产物未入库；正式复现入口已经在 benches，不再依赖历史 pin。

## 用户原话与验证摘要

- 2026-10-04 19:03 UTC：“OK，那你手写递归下降吧，并且要保证和c的效果100%解析上兼容，但是要尽量rust native化，并且度量性能”。紧接着要求“按照TDD开发”。
- 2026-10-05 02:05 UTC：“我的意思是使用Criterion cargo bench之类的作为工具，计算耗时的时候去除掉`{ } 深嵌套的构建耗时`”。
- 2026-10-05 02:37 UTC：“你需要将这部分parser的bench脚本从_ref迁移到repo里”。这些是必要引语摘录，不是会话导出。
- 差分范围：随机语法、变异、字节汤、argv、深输入；记录打印/诊断/文件/行号/分组关系/flags/环境。深输入只记录顶层 plain 打印，不声称完整嵌套渲染覆盖。
- 工作记录摘要：原特征测试 31/31，parser transcript `8_597_205_528_742_223_290` 不变；重写全门禁 Cargo 2333/2333、上游 151/151；正式 bench 迁移后 Cargo 2347/2347、上游 151/151，PASS、partial=false。原始 verify 报告于 2026-10-07 清理，已删除，以上未作独立复验。
