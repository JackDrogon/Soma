# 手写递归下降：证据归档

对应主题为 [递归下降重写](../../../../docs/parser-perf/topics/recursive-descent-rewrite.md)。`data/` 保存正式 Criterion 中心估计及区间、历史手写计时、差分计数、边界探测与测量身份；全部是文本，原始 Criterion samples 未入库。

`reference/` 保存当时手写 bench、差分 harness 与 pin 接线补丁，仅作参考，不编译、不应用到当前产品。两个 Rust harness 保留当时流程和计时边界，归档时重排空白/精简说明注释及可选尾逗号；差分非 UTF-8 测试词的首三个字节改用十六进制拼写，字节值不变。不是逐字节源码快照，不声称可在当前树直接编译；历史大线程栈与旧输出路径也只描述当时做法。

正式可执行基准在 [仓库基准说明](../../../../benches/README.md)，不需要这些补丁。归档的 `summarize.py` 是新增只读核对工具，由 git 定位仓库，默认仅向 stdout 输出，不写文件、不测性能、不覆盖归档：

```sh
python3 scripts/perf/parser-pipeline/recursive-descent-rewrite/summarize.py --help
python3 scripts/perf/parser-pipeline/recursive-descent-rewrite/summarize.py
```

可执行采集输出应按通用维护说明写入 `_ref/tmp/parser-perf/` 的全新运行目录。脚本不包含会话导出、凭据、主机用户信息或原始采样。
