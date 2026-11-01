# Parser Criterion 基准

`parser` 是独立的 Cargo bench target，对比冻结的 OLD 表驱动解析器与当前递归下降解析器，
并分阶段测量当前命令树的构建、打印、模板复制与最终释放。不执行命令，不启动 server、PTY 或 socket。

## 运行

从仓库根运行，使用 `rust-toolchain.toml` 的工具链和默认 `target/`；不需要 bwrap：

```sh
just bench-parser --no-run                         # 编译，不运行
just check-parser-bench                           # 快速类型检查
just bench-parser -- lex-grammar-ast --test          # 14 项纯 parser smoke
just bench-parser -- '^(build|print|copy|drop)-current/' --test # 21 项生命周期 smoke
just bench-parser -- '^(load|build|print|copy|drop)-real/' --test # 10 项真实负载 smoke
just bench-parser -- --noplot                      # 完整 Criterion 测量
just bench-parser -- blocks2499 --noplot            # Criterion filter：只测纯 parser 这一对
```

默认输出在 `_ref/tmp/parser-criterion/`。用 `SOMA_CRITERION_OUT` 指定新的绝对路径，
smoke 与完整测量分开保存，失败或中断后换新目录：

```sh
SOMA_CRITERION_OUT="$PWD/_ref/tmp/parser-smoke-1" \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser -- --test
SOMA_CRITERION_OUT="$PWD/_ref/tmp/parser-full-1" \
  timeout --signal=TERM --kill-after=2s 230s just bench-parser -- --noplot
```

计时边界、负载与预检、分阶段组、有界 BEFORE / AFTER 和冻结 fixture 的 SHA-256 记录见
[Parser 基准测量契约](../docs/parser-bench.md)；通用测量方法见[性能手册](../docs/perf.md)。
