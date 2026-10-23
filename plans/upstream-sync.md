# Soma：把 tmux 基线从 `e880cf63` 推进到 `95c1c3d7`

2026-10-12 用户要求：“现在的 soma 是基于 e880cf63 的 tmux 版本……推进将这个 commit 到最新的 tmux 代码修改 apply 到 soma”。
本计划是这项工作的唯一方案文档；进度、证据和逐片状态只记在 `_ref/progress/upstream-sync/`。

## 1. 范围

- 起点：`e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`，现行固定基线）。
- 终点：`95c1c3d7c50795170fd95ec8614bf45fea09faab`（2026-10-09，取计划当天 `origin/master`；之后的上游提交不追）。
- 上游 201 个提交，其中非合并 161 个：77 个改源码（+3464/−2615），84 个只改测试、文档或构建。新增 regress case 66 个，
  删除 1 个（`screen-redraw-popups.sh`），修改 36 个；case 总数 151 → 216。
- 逐提交清单与分类：`_ref/progress/upstream-sync/evidence/commits.tsv`。

**不移植**（被固定 C 配置关掉，与旧基线相同的 `--disable-utempter --disable-utf8proc --disable-systemd --disable-cgroups
--disable-sixel --disable-jemalloc`）：`b7fd92b7`（utmp 选项，`HAVE_UTEMPTER`）、`f8c7f64a`、`14d546fe`、`6a5745c7`（systemd socket
activation / OOM）、`2b5b5381`（jemalloc）、`56b36d67`（Makefile 调试符号）、`ef881f31`（configure `--with-socket-path`，默认值不变）、
OSS-Fuzz 与 CI 提交。实现者若发现其中有不受条件编译保护的部分，按普通提交移植并在报告里说明。

`tmux.1` 不随 Soma 发布，但它是用户可见行为的参考；移植时以新版手册核对行为。

## 2. 原则

1. **独立阶段，不夹带结构重组**：DDD 计划 P3 暂停，本计划完成并验收后再继续（P3 的三份设计本来就要按新树重刷 census）。
   移植中不做与上游改动无关的重构；遵守现行 DDD 规则（`layer-deps` 等源码规则不得新增条目，`plans/ddd-architecture.md` §4–§6
   的放置规则）。
2. **按行为移植，不逐行翻译 C**：以上游提交的意图和 `95c1c3d7` 的最终 C 行为为准，落到 Soma 现有的 Rust 结构里；上游为 C 内存
   管理做的改动（如 `9a922920` 在 yacc 里追踪分配防泄漏）只核对 Rust 侧有没有对应的语义问题，没有就记“无需移植”。
3. **最终状态对齐 `95c1c3d7`**：按主题分片，不要求重现上游的中间状态；同一 C 函数被多个提交改过时，一片里移植到最终形态。
4. **用户可见差异**：`DIFF.md` 现有条目逐条对新基线复核（例如 `a1fd084d` 调整了上游宽度表，而 Soma 的宽度改用 Unicode 数据）。
   新基线下仍成立的保留并改写对照对象，不再成立的删除；新增差异仍需用户授权。
5. **seed 386**：它的根因（`tty_cmd_cell` 宽字符遮挡回退不裁剪 overlay）随 `34cd5da4` 删除 popup/overlay 机制一起消失，不单独修，
   也不记 `DIFF.md`。

## 3. 参考与验收口径

- **固定 C 参考**：`_ref/progress/upstream-sync/c-ref/95c1c3d7/tmux`（与旧基线同一套 clang、`-O0 -g`、configure 参数，sha256
  `041f43b5…`，运行需 `--ld-library-path` 指向固定 Cellar ncurses 6.6 / libevent 2.1.13）。
- **上游回归**：新冻结源码与 manifest（216 case），复核现有三类同步适配（`tty-keys.sh`、`prompt-words-history.sh`、
  `partition_cases.py` 的三个文件）在新版本上的形状；新版本已不需要的适配删除，需要新增或扩大适配的先报用户。先对 C 参考跑一遍
  全量，得到 Linux 上 C 自己的通过集合，作为 Soma 的对照目标。
- **差分对照**（`tests/diff/`）：现基线 `_ref/baseline/pre-idiom/tmux` 代表旧行为，popup 改浮动 pane、damage rectangles 改增量重绘
  之后 terminal/screenwriter 等差分会按设计出现差异。迁移期间差分只用来确认改动没有波及上游没改的区域；验收前单独决定新的差分
  基线（候选：在 harness 中支持固定 C 参考作基线，或者在上游回归全部对齐后冻结新的 Soma 构建）。
- **最终验收**：上游回归 216 case 的结果与 C 参考一致（C 自己在 Linux 上失败的 case 单列）；`just verify --full` 在新口径下全绿；
  源码规则 19/19、`layer-deps` 不增；根 `AGENTS.md`、`README.md`、`tests/README.md`、`DIFF.md` 的基线 commit 改为 `95c1c3d7`。

## 4. 分片与顺序

文件租约按 Soma 模块划分，同一波内互不重叠；每片在主树直接编辑，交回时主树可编译、源码规则无新增、定向测试通过。

| 波 | 片 | 上游提交 | 说明 |
|---|---|---|---|
| 1 | U1 popup 移除 | `34cd5da4`（+`166851bf`） | 删除 popup 与 overlay 机制，`display-popup` 改为开浮动 pane 的兼容命令；面最广，租约最大 |
| 1 | F1 format | `389908d0` `5fbfaca6` `c4eb4ab5` `1bb90bdd` `38b4813f` `c3443298` `2e9189c0` `4a98a9de` `95aaa6cc` | `format.c`、`fuzzy.c` |
| 1 | P1 parser | `9a922920` `f8d74ec9` `4dc67a5d` | `cmd-parse.y` |
| 1 | K1 终端输入与特性 | `61581458` `7a816f90` `e7618f41` `aa4123ab` | `tty-keys.c`、`tty-features.c`、`tty-term.c`（不含 `tty.c`） |
| 1 | L1 零散独立 | `4624bc21` `bbd00148` `abb1c798` `86af3c81` `d4dc0325` `a1fd084d` `4ae837de` | `layout-custom.c`、`sort.c`、`utf8*.c`、`mode-tree.c` |
| 1 | T1 测试设施 | 测试类提交 | 新冻结源码、manifest、适配复核、C 参考全量回归；不碰 `src/` |
| 2 | R 重绘 | `0a1adfa1` `556235fb` `7fc7f1bf` `a21247a5` `bbecdc80` `3f5d0540` `dfcb5880` `19b76607` `183c3432` `5e5e15f6` `37b1631e` `0e701cbe` `83f62d0a` `dda0e4d4` | damage rectangles、同步更新滚动追踪、可见范围、无边框菜单；依赖 U1 |
| 2 | C 复制模式 | `a0a0e122` `ddd0698e` `50160131` `a1d25b28` `4d2494df` `e361b8f8` `5932140d` `ca5c28d2` | OSC 133 命令、匹配计数、选择修复 |
| 2 | M 窗口与布局 | `eee95e64` `b25af0a0` `9be3a351` `a511a7ab` `e63e2df7` `a16e6284` `f9eb4059` `21b3da3b` `cb44afd4` `88410126` `db3950ed` | `window.c`、`layout.c`、`session.c`、`spawn.c` 与相关命令 |
| 2 | S client/server/选项 | `0e1f6ed8` `950a7f66` `c9c6a8f2` `3d5f946f` `11a07999` `d1d07f97` `a8523db8` `d041d56b` `aed66721` `f7195bec` `bd4a63ab` `47c789a0` `b4f7b85e` | 生命周期、`TMUX_TMPDIR`、新选项与默认值 |
| 3 | D 命令描述 | `f510adb7` | 每个命令加一行描述并接入 `list-commands`；改动面覆盖全部命令文件，放最后 |
| 4 | Z 收口 | — | 新差分基线、全量验收、文档基线更新、`DIFF.md` 复核 |

第 2 波各片共享 `screen-write`、`window`、`server-client` 一类热点文件，开波前按第 1 波交回后的实际文件刷新租约，不能并行的串行。
每片交回后 lead 跑：`check-lib`/`typecheck`、`fmt-check`、`lint`、`test-quick`、源码规则，以及该片相关的新旧上游 case
（Soma 与 C 参考各一次）。
