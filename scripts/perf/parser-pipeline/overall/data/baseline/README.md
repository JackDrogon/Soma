# 流水线优化前基线（P0）

- 冻结二进制 `parser-before`（只读）与源码快照 `source-before.tar`，SHA-256 见 `identity.sha256`。
  产品代码等同 `cmd-parse-depth/evidence/lifecycle-after-20261005-04`；基准新增真实负载组。
- 新增组（`benches/parser/lifecycle.rs::bench_real`），负载为 default-bindings308（33,413 B，958 命令）与
  synthetic10k（945,590 B，26,632 命令），树由真实 parser 建（PARSE_ONLY|NO_ALIAS）：
  `load-real`（`CmdList::parse_config`，解析 + 构建）、`build-real`（raw AST → CmdList）、`print-real`（plain）、
  `copy-real`（模板 `replacement`）、`drop-real`（唯一最后引用释放）。预检命令数与 parser 拓扑一致，copy 命令数相同。
- 条件同 cmd-parse-depth：CPU 7、30 samples/1 s/2 s/95% CI、32 MiB 线程、bench profile。

| 组 | default-bindings308 | 每命令 | synthetic10k | 每命令 |
| --- | --- | --- | --- | --- |
| load | 1.2204 ms | 1.27 µs | 33.327 ms | 1.25 µs |
| build | 649.37 µs | 678 ns | 18.267 ms | 686 ns |
| print | 362.40 µs | 378 ns | 10.736 ms | 403 ns |
| copy | 230.03 µs | 240 ns | 10.800 ms | 406 ns |
| drop | 171.68 µs | 179 ns | 5.3908 ms | 202 ns |

分配调用（`alloc-per-command.txt`，LD_PRELOAD 计数，`--test` 单次减 preflight 基线；load/build/drop 组的 setup
都含解析与构建，因此三者相同）：load 每命令 malloc 12.5 + realloc 2.1 + free 12.5；print 2.3；copy 5.3。
其中纯解析每命令 6.3 + 2.0（`../parse-*.txt`），构建另加约 6.2。
