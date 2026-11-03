# 与固定 tmux 基线的行为差异

本文件记录已经明确确认并获用户授权的行为差异，不是完整兼容性清单。
对照基线为 tmux `95c1c3d7c50795170fd95ec8614bf45fea09faab`（`next-3.9`）；
当前验收平台为 Linux x86_64 GNU。2026-10 从原基线 `e880cf63` 同步到此时，各条目已对新基线逐条复核：
原“`codepoint-widths` 区间终点为 `U+7FFFFFFF`”一节因上游 `d4dc0325` 自行修复、两边行为一致而删除（原文见 git 历史）。
原“`close_range` 失败时没有 `closefrom` 回退”一节于 2026-10-16 经用户批准改回 glibc `closefrom` 语义
（`crates/soma-platform/src/close_from.rs`：先 `close_range`，失败则枚举 `/proc/self/fd`，回退失败则终止），两边一致后删除；
原文与核对证据见 `_ref/progress/ddd-architecture/evidence/diff-md-audit/verification.md` 的 #19 与
`_ref/progress/ddd-architecture/evidence/p3/slices/CLOSE-FROM-report.md`。

## TTY 显式跟踪和清除下划线颜色

**授权日期：2026-10-15（用户选择“方案 B：修复”）。状态：已实现。** 独立于 DDD 保行为重组，纠正固定 C 与 Soma
共有的输出缺陷；这是有意偏离固定 tmux `95c1c3d7` 的用户可见变化。

### 原行为

`tty_colours_us()` 发出调色板 `Setulc1` 后不保存 current us；TTY reset 的默认判等、整行 alike-run 合批与空白 erase
判定也忽略 us。结果是 `SGR 58;5;N` 或 RGB 下划线色可能泄漏到后续默认 cell、border、status；只改变前景色时可能重复
发射同一个 `Setulc1`。输入 `SGR 0` 已正确清除 pane cell，并非输入解析缺陷；出现与否受增量/完整绘制和复位时序影响。

### 新行为

Soma 在发射调色板下划线色后保存 current us，和 RGB 路径一致。仅 us 非默认时也执行有效 reset；整行合批和空白 erase
run 不跨越 us 变化。后续默认 cell 在输出前通过 `SGR 59` 或已有的 `SGR 0` 清除真实终端的 us，同批只改 fg 不再重复
发射未变的下划线色。增量与完整行绘制均保留 cell 的下划线颜色。

### 授权范围与限制

- 仅调整 TTY 输出的 us cache、reset 与 run 边界；不修改全局 `Cell::PartialEq` / `looks_like`、输入 SGR 解析、palette
  映射、终端能力选择或其他属性规则。
- 保留上游的 `Basic(Black)` reset 哨兵：测试验证 RGB → basic black → default 的实际发射正确，没有另行更改该条件。
- **OSC 8 超链接在 border 后的变体不在本次范围**（历史 seed 361）；不宣称所有渲染时序差异已消除。
- 默认差分基线切换为同步后源码加同一产品补丁的冻结 Soma 构建 `_ref/baseline/sync-95c1c3d7-sgr58/tmux`；旧基线保留。

### 验证

`crates/soma-tty/src/client_tty/tty.rs` 的 `drawing_output` 字节回归覆盖 palette 分批/同批、RGB 分批、fg 改变不重复 us、bold 控制、
palette/RGB 整行合批与空白 erase run，以及 black 哨兵。真实 PTY raw probe 对照固定 C、旧冻结 Soma 与修复构建，
确认漏 reset 和重复发射仅在修复构建消失。原始证据与验收结果见
`_ref/progress/upstream-sync/evidence/sgr58/README.md` 的“修复（2026-10-15）”。

## TTY 在边框前关闭超链接

**授权日期：2026-10-23（用户确认“是问题”，按修复处理）。状态：已实现。** 纠正固定 C 与 Soma 共有的输出缺陷；
这是有意偏离固定 tmux `95c1c3d7` 的用户可见变化。上一节 SGR58 授权时明确不含的“OSC 8 在 border 后的变体”即本项。

### 原行为

边框、滚动条和窗口外的填充区由 `screen-redraw.c` 以 `tty_cell(tty, gc, NULL)` 绘制，没有 hyperlinks 上下文。
`tty_hyperlink()` 在这种情况下把 `tty->cell.link` 改为 0 后直接返回，不向终端发送关闭序列 `OSC 8 ;;`。若前一个绘制的
格子打开了超链接，终端仍处在链接中，随后这些格子被并入该链接（在终端里可点击）；缓存却记为无链接，之后不带链接的格子
不再补发关闭，本批输出末尾的 `tty_reset()` 也只在缓存有链接时才关闭，所以链接会一直开到后面某个格子打开新链接为止。

窗口比 client 小、pane 某行最后一列带链接时，完整重绘里该格之后紧接窗口外填充和窗口右边框，必然出现：固定 C 参考二进制
在真实 PTY 里 attach 与 `refresh-client` 各 3 次全部复现，且这一批输出到结束都没有关闭链接。两个并排 pane 之间的竖边框不受
影响，因为那里先画完整行 pane（右侧 pane 的格子会关闭链接）再单独画边框。增量重绘里是否触发取决于合并时序，因此差分测试里
时有时无（历史 seed 361）。上游 master `729fa175`（2026-10-23）的 `tty_hyperlink()` 与绘制调用均未变化，仍有此缺陷。

### 新行为

没有 hyperlinks 上下文时，Soma 若终端仍有打开的链接就发送关闭序列，并把缓存记为无链接（这样缓存与真实终端一致；
上游记为请求的 link，之后同一链接的格子会误以为已打开）。有 hyperlinks 上下文时的行为不变：未知或缺失的 link 发关闭，
已知 link 发打开。

### 授权范围与限制

- 仅调整 `Tty::hyperlink`（`tty_hyperlink()` 的移植）在无 hyperlinks 上下文时的输出与缓存；不改链接登记、OSC 8 输入解析、
  `tty_reset()` 的关闭条件或其他属性规则。
- 默认差分基线切换为同步后源码加 SGR58 与本项两处产品补丁的冻结 Soma 构建
  `_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux`；上一版基线 `sync-95c1c3d7-sgr58` 保留。

### 验证

`crates/soma-tty/src/client_tty/tty.rs` 的 `drawing_output` 字节回归：链接格子后紧接无上下文的边框格子必须先关闭链接；无上下文绘制的
链接格子不被记为已打开，之后有上下文时重新打开。两条用例在修复前均红，修复的两处各自变异会使对应用例变红。
seed 361 原始用例对新基线回放 5/5 一致。真实 PTY 复现（窗口 20x5、client 41x10，pane 第 1 行末列为链接格，
attach 与 `refresh-client` 两次完整重绘，每个二进制 3 次）：固定 C 与上一版基线每次都在链接未关闭时画出填充与边框，
新基线与修复后构建每次都在第一个无上下文格子之前关闭。证据见 `_ref/progress/osc8-border-link/`。

## 内存耗尽统一走 Rust 默认处理（abort）

**授权日期：2026-09-30（用户决定，计划 D7：“放弃可失败分配”）。状态：已实现。**
取代 2026-09-14“环境预构造发生 OOM 时的子进程行为”一节（该节原文见 git 历史）。

### 原行为

tmux 的 `xmalloc`/`xcalloc`/`xvasprintf` 等在分配失败时以 `fatal`/`fatalx` 打印诊断（如
`xcalloc: ...`、`xvasprintf: ...`）并退出；少数路径（如 child 中 `environ_push` 逐项 `setenv`）不检查
失败而继续。

### 新行为

Soma 不再逐处处理分配失败：内存耗尽时走 Rust 标准库的默认处理，打印
`memory allocation of N bytes failed` 后 abort（`SIGABRT`），不再输出 tmux 风格的 `fatal`
诊断，也不保留可失败分配接口、故障注入测试及其 C interposer fixture。

- job/pane 的 argv、envp、PATH 候选与环境变体仍在父侧 fork 前一次准备好；fork 后的子进程依旧
  不调用分配器（由 allocator trap 测试守护）。因为准备不会再失败，原“选中的环境准备 OOM 时 child
  `_exit(1)`”的分支不再存在。
- 来自 peer、pane 或文件的长度仍按 C 的协议/大小上限校验，不因此改为按任意长度分配。
- 正常路径的 raw argv/env 字节、环境过滤与顺序、PATH 搜索、SHELL 覆盖、cwd/PWD 选择不变。

## C 未定义行为与调试日志的四处确定化

**授权日期：2026-09-27。状态：已实现；定向单元测试已添加，结果见“验证”。** 用户确认四处一并登记，视为
对固定基线的修正。以下行号均指固定基线 `95c1c3d7` 源码（四处在 `e880cf63..95c1c3d7` 间上游均未改动语义）。

### 空的 `user-keys` 序列

原行为：`tty_keys_build` 把 `user-keys` 的每一项交给 `tty_keys_add1`（`tty-keys.c:488`）。值为空串时
（如 `set -g user-keys[0] ""`），函数把结尾的 `\0` 当作第一个字符存入节点后执行 `s++`，读取字符串结尾之后的
字节，属越界读；按键树里可能多出取决于内存内容的节点。

新行为：空序列不加入按键表；其余项照常加入，后加入的序列仍替换冲突的早先按键。

### terminfo 能力项缺少 `=`

原行为：`tty_term_create`（`tty-term.c:580`）以 `strcspn(caps[i], "=")` 求名字长度后取
`value = caps[i] + namelen + 1`；项内没有 `=` 时该指针越过字符串结尾，随后按能力类型读取，属越界读。
正常 tmux client 发送的能力快照总是 `名字=值`，只有自行实现私有协议的异常 client 能发出这种项。

新行为：没有 `=` 的项不设置任何能力（与名字为空的项同样跳过）；其余项照常解析。

### 已清除的 `COLORTERM`

原行为：`tty-term.c:638` 在 client 环境中找到 `COLORTERM` 条目后直接 `strcasecmp(envent->value, ...)`；
条目处于已清除状态（`value == NULL`）时是对空指针调用。固定基线里 client 环境只经 `environ_put` 填入、总带值
（`environ.c:153`），该路径实际不可达。

新行为：已清除视为未设置，不据此启用 `RGB` 或 `256` 特性。

### `-v` 调试日志中的命令队列名

原行为：`cmdq_name`（`cmd-queue.c:96`）把 `<client 名>` 格式化进同一块 `static char s[256]` 并返回其指针；
`cmdq_next` 开头保存该指针（第 709 行）后执行命令，若命令向另一个 client 的队列追加命令，`cmdq_append` 再次
调用 `cmdq_name`（第 323 行）覆盖缓冲区，`cmdq_next` 之后的日志行显示成另一个 client 的名字。

新行为：每次调用返回独立的字节串，日志始终显示当前队列所属的 client。只影响 `-v` 写出的
`tmux-server-*.log`，不影响任何命令输出。名字超过缓冲区时终止 server 的行为（`xsnprintf` 溢出）保持不变。

### 授权范围

仅覆盖上述四处由越界读、空指针或共享静态缓冲区造成的结果；`user-keys`、能力快照、`COLORTERM` 与日志的其余
语义不变。

### 验证

- `crates/soma-tty/src/keys/key_trie.rs` 的 `an_empty_key_sequence_is_not_stored`：空序列不产生节点，后续非空序列正常加入。
- `crates/soma-tty/src/term.rs` 的 `entries_without_equals_are_ignored`：能力项 `colors`（无 `=`）不设置 `colors`、同批的
  `clear=x` 正常设置。历史合并测试名为 `entries_without_equals_and_a_cleared_colorterm_are_ignored`；已清除
  `COLORTERM` 与未设置得到相同 client 特性的分支现位于同文件 `tty_term_create`，当前测试不再构造这个不可达状态。
- `crates/soma-command/src/queue/queues.rs` 的 `queue_names_are_independent_values`：两次调用各自得到 `<first>`、`<second>`，
  空 client 为 `<global>`。
- 2026-09-28 运行结果：三项定向测试 3/3 通过（`just test -E` 按名字过滤）；同日 `just verify --full`
  （含全部单元测试与固定上游 151 项）PASS。

## server 整理定时器不再调用 `malloc_trim`

**授权日期：2026-09-30（用户："选择M1，感觉没必要了"）。状态：已实现（2026-10-02）。**

固定基线 `server.c` 的 `server_tidy_event` 每小时整理 job 后调用 `malloc_trim(0)`，把 glibc 堆顶的空闲内存
还给系统。Soma 只整理 job、重新挂定时器，不调用 `malloc_trim`：std 没有对应接口，也不为此更换分配器。
差异只在长时间运行的 server 的 RSS 回落上可见；命令、输出、格式与 `-v` 日志（`server_tidy_event: took …`）不变。

## `-v` 调试日志写信号名

**授权日期：2026-10-04（用户："这一类crates/soma-platform/src/libc_str.rs的c str的转换也应该清理了啊"；"之后你要将这个文件内化掉，
不要使用这些函数了，rust native化"）。状态：已实现（2026-10-04）。**

固定基线的 `server_signal`、`client_signal` 用 `strsignal` 写信号描述（`server_signal: User defined signal 1`）。Soma 写
信号名（`server_signal: SIGUSR1`），不再调用 libc 的文本函数。只影响 `-v` 写出的 `tmux-server-*.log` 与
`tmux-client-*.log`；信号处理本身、命令输出与错误消息不变（错误原因仍是 C 库在 C locale 下的描述）。

## `-v` 调试日志追加命令失败报告行

**授权日期：2026-10-04（用户选择"`-v` 日志：命令失败时追加一行 xerror 报告"，随统一错误类型一并实现）。状态：已实现
（2026-10-05）。**

固定基线的命令失败在 `-v` 日志中只有 `cmdq_error: <消息>` 一行（失败时报告的，才有这一行）。Soma 在命令以失败结束时
另写一行 `cmdq_report: <命令名>: <报告>`：报告是传播途中附加的上下文（最新在前）、tmux 原文消息，以及捕获到的
backtrace（仅在 `RUST_BACKTRACE`/`RUST_LIB_BACKTRACE` 打开时），经日志转义为一行。tmux 静默失败的路径（如
`break-pane -a` 找不到可上移的索引）在 tmux 中没有任何输出，Soma 也只在这一行写出内部原因。只影响
`tmux-server-*.log`；`cmdq_error` 行、命令输出、错误消息、退出状态和 hook 不变。

## 正则改用 `regex::bytes`

**授权日期：2026-09-30（决定 D5：`regex::bytes` 取代 `regcomp`/`regexec`，差异经固定 glibc 差分后逐条登记）。
状态：已实现（2026-10-02）。**

影响 format 的 `m/r` 与 `s///`、copy mode 搜索和 pane 搜索。配置为无 `REG_NEWLINE`（`.` 匹配换行）、按字节匹配、
`REG_ICASE` 对应大小写不敏感、`REG_NOTBOL` 用前文上下文抑制 `^`，编译大小上限 10 MiB；编译失败时保持 C 的结果
（`s///` 返回原文，`m` 为 0）。以固定 glibc（C locale）冻结的 20 个模式 × 7 个主串与 28 组标志为对照，差异按类：

| 类 | 例子 | 固定 C | Soma |
|---|---|---|---|
| 分支优先级 | `a|aa` 搜 `aa` | 0..2（POSIX 最左最长） | 0..1（最左优先） |
| 模式内反向引用 | `(a)\1` 搜 `aa` | 匹配 | 编译失败（`m/r` 为 0，`s///` 原样返回） |
| 方括号扩展 | `[[.a.]]` 搜 `.`；`[[=a=]]` 搜 `=` | 不匹配 | 匹配（按嵌套字符类解释） |
| 未知字符类 | `[[:unknown:]]` | 编译失败 | 按嵌套字符类接受 |
| 懒惰量词 | `a+?` 搜 `aa` | 0..2 | 0..1 |
| 转义 | `\d+` 搜 `d1`；`\xff` 搜字节 FF | 0..1；不匹配 | 1..2；匹配 |
| 内联标志 | `(?i)a` | 编译失败 | 接受 |

验证：`crates/soma-platform/src/posix_regex.rs` 的 `pattern_subject_matrix_preserves_declared_results` 冻结两列结果；上游
`format-modifiers`、`copy-mode-commands`、`copy-mode-test-vi`、`copy-mode-test-emacs` 通过。

## `source-file` 通配结果按字节排序

**授权日期：2026-09-30（决定 D6：复用 `platform/fnmatch.rs` 自实现 glob，按字节排序）。状态：已实现（2026-10-02）。**

固定基线用 glibc `glob(3)`（flags 0），结果按 `strcoll` 的 locale 顺序排序。Soma 逐段 `read_dir` 加 `fnmatch` 展开，
前导 `.` 需显式匹配、不做 `~`/花括号展开、无匹配走 NOMATCH，最终结果按原始路径字节排序。C/POSIX locale 下两者顺序
相同；非 C locale 中名字含非 ASCII 或大小写混排时，配置文件的执行顺序可能不同。验证：`crates/soma-command/src/flow/source_file.rs`、
`crates/soma-platform/src/glob.rs` 的 glob 测试，以及隔离 server 中 `source-file '<dir>/*.conf'` 依次执行 `a.conf`、`b.conf`、跳过
`.hidden.conf`。

## 字符宽度改用 Unicode 数据，不再依赖 `LC_CTYPE`

**授权日期：2026-09-30（决定 D4：`unicode-width` 取代 glibc `wcwidth`，去掉 `setlocale`）。状态：已实现（2026-10-02）。**

### 原行为

固定基线在 `main` 里依次尝试 `setlocale(LC_CTYPE, "en_US.UTF-8")`、`"C.UTF-8"`、`""`；都失败时以
`invalid LC_ALL, LC_CTYPE or LANG` 退出，选中的字符集不是 UTF-8 时以 `need UTF-8 locale (LC_CTYPE) but have …` 退出。
字符编解码走 `mbtowc`/`wctomb`，显示宽度走 glibc `wcwidth`（tmux 的覆盖表与 `codepoint-widths` 优先）。

### 新行为

不再设置或检查 `LC_CTYPE`，上述两条退出路径消失，tmux 在任何 locale 环境下都按 UTF-8 工作。UTF-8 编解码由
`src/text/utf8/` 实现，沿用 glibc 的范围：U+10FFFF 以上直到 U+7FFFFFFF 的 4–6 字节形式照常接受，过长形式、
代理区、截断与非法字节照常拒绝。宽度仍先查覆盖表与 `codepoint-widths`，否则用 `unicode-width` 0.2.2（Unicode 16.0.0）；
不是合法 `char` 的码点（U+10FFFF 以上）或 crate 无宽度时按 tmux 规则（C1 控制字符 0，其余 1）。

与 glibc 2.43 相比，95 个已分配字符的宽度不同（按类别，箭头为 glibc → 新值）：

| 类别 | 个数 | 例 |
|---|---|---|
| Mc，宽度属性 N，1→0 | 57 | U+09BE |
| Lo/N，1→0 | 14 | U+0D4E |
| No/A，2→1 | 8 | U+3248 |
| Cf/N，1→0 | 5 | U+0605 |
| Mc/W，2→0 | 4 | U+302E |
| Lm/H，1→0 | 2 | U+FF9E |
| Cf/A，1→0；Lo/N，1→2；Po/N，1→3；Mn/N，0→1；Po/N，1→0 | 各 1 | U+00AD、U+17A4、U+17D8、U+2D7F、U+A8FA |

未分配码点也随 Unicode 默认值变化（宽区块默认 2，默认可忽略码点默认 0）。

### 验证

`src/text/utf8/utf8_char.rs`、`crates/soma-platform/src/text_diagnostics.rs` 与 `crates/soma-config/src/widths.rs` 的编解码与宽度测试
（含 5/6 字节形式、U+110000 宽度 1、`codepoint-widths` 覆盖）；
解析器/按键快照与名字测试（现位于 `crates/soma-command/src/parser/command_parse_input.rs`、
`crates/soma-emulator/src/input/parser/input_parser.rs`、`crates/soma-tty/src/keys/tty_keys.rs`、`crates/soma-emulator/src/keys.rs`、`crates/soma-kernel/src/name.rs`）
改为 UTF-8 下的结果——
旧实现在测试进程中未调用 `setlocale`，记录的是 C locale 的结果；在基点树上让旧实现先选 UTF-8 `LC_CTYPE`
（与 `main` 相同的顺序）后重跑，6 项结果与新实现逐字节一致。宽度差异清单由 `_ref/script/width-diff.py` 复现。

## `-v` 输入字节与空标题栈的调试日志

**授权日期：2026-10-15（用户要求将此前会话中已实施、与固定 C 不同的行为补登记）。状态：已实现（实施日期见各项）。**

### 原行为

- C0 的 NUL：`input.c:1315` 用 `%c` 把 NUL 放入日志，`log.c:109–111` 随后按 C string 转义整条消息，
  从 NUL 开始截断；实际日志只有 `input_c0_dispatch: '`，没有结尾引号。
- 从未 push 标题时的 pop：`screen.c:325–327` 在标题栈未分配时先返回，不写 `screen_pop_title` 日志。

### 新行为

- NUL 不截断日志（2026-09-26）：`crates/soma-emulator/src/input/parser/input_state.rs` 与 `input_parser.rs` 借用当前单字节，
  交给 `crates/soma-platform/src/log/` 转义，实际写出完整的 `input_c0_dispatch: '\0'`。
- 空标题栈也记日志（2026-09-26）：`crates/soma-emulator/src/screen/screen.rs::pop_title` 无条件记下 pop 前的栈长度；
  新屏幕接收 `CSI 23;0 t` 时写出 `screen_pop_title: 0`，标题保持不变。

### 范围与限制

只影响 `-v` 的 `tmux-server-*.log`，不改变 pane 字节解析、屏幕或标题结果。此次授权是补登记，不追溯为当时已单独批准这些取舍。

### 验证

2026-10-15 在 bwrap 私有 server 的真实 pane PTY 中输入 NUL、连续 4/3/2 字节 UTF-8 字符及标题 pop，两端 capture
相同，日志分别出现上述差异。历史候选“UTF-8 日志打印尾部残留”**未复现**：固定 C `utf8.c:709` 每次 open 都清零
整个 storage，`input.c:2882–2883` 的 `%*s` 在这些输入下与 Soma `text_assembler.rs` 的定长字节日志相同，不另列差异。
命令、原始日志与边界见 `_ref/progress/ddd-architecture/evidence/diff-md-audit/verification.md` 的 #13–#15。

## 畸形私有 identify 的描述符替换与缺失方向

**授权日期：2026-10-15（用户要求将此前会话中已实施、与固定 C 不同的行为补登记）。状态：已实现（实施日期见各项）。**

### 原行为

- 重复 identify：`server-client.c:2859–2869` 直接覆盖 `c->fd` / `c->out_fd`，不关闭被替换的描述符；后到的不带 FD
  的消息也只把槽改为 `-1`，旧 FD 留在 server 中。
- 缺少 control 方向 FD：`control.c:1009–1021` 仍以 `-1` 创建该方向的 bufferevent；发送到缺失输出方向的字节仍交给其
  output buffer（如 `control.c:468–469`），并非在排队入口丢弃。

### 新行为

- 重复消息仍以后到者为准，但关闭被替换的 FD，包括后到者不带 FD 的情形（2026-09-21）。实现位于
  `crates/soma-client/src/client_messages.rs` 与 `client.rs::IdentifiedDescriptors`；传递 socketpair 后，旧 FD 的对端可观察 EOF。
- 未交付 FD 的方向没有 control endpoint（2026-09-21）。`crates/soma-control/src/transport/control_transport.rs::start` 在缺 stdin
  时不安装读取端；普通 `-C` 缺 stdout 时输出为 `Unavailable`，`control_output.rs::queue_bytes` 直接丢弃交给它的字节，
  不向无效 FD 排队写入。`-CC` 共用 stdin，缺 stdin 时两方向都不可用，启动 DCS 前缀也不会输出。

### 范围与限制

仅限自行发送重复或缺 FD 消息的**畸形私有 IPC** client；正常 Soma/tmux client 的 identify 流程不触发这些差异。
这不是公开 control 文本协议的格式变更，也不意味着支持与上游私有 IPC 互操作。缺方向时的错误消息、断连时机和最终退出状态
未经畸形 IPC 双边运行验证，不作一致或不同的推断。

### 验证

2026-10-15 经 bwrap、真实 SCM_RIGHTS 分别重复传入 stdin/stdout，及用无 FD 消息清槽：在确认 server 已处理后，
Soma 旧端均 EOF，固定 C 在 500 ms 窗口均不 EOF；带 FD 的新端两边均保持打开。缺方向的排队差异仅作源码核对。
详情见 `_ref/progress/ddd-architecture/evidence/diff-md-audit/verification.md` 的 #16–#17。

## `LC_TIME` 使用静态 locale 数据与 UTF-8 编码

**授权日期：2026-10-15（用户要求将此前会话中已实施、与固定 C 不同的行为补登记）。状态：已实现（实施日期见各项）。**

时间本地化迁移于 2026-10-02 实施。**2026-10-16 用户批准保留**（用户：“按照这个推荐设计执行”，推荐理由：纯 Rust 静态数据，
没有进程级 locale 状态，结果确定；差异只出现在宿主未安装该 locale 或使用非 UTF-8 locale 的场景），不改回与 C 一致。

### 原行为

固定 C `tmux.c:454` 调用 `setlocale(LC_TIME, "")`，使用宿主实际安装的 locale；失败时不报告错误，保留原来的 C locale。
`format.c:492–494` 的 `strftime` 按选中 locale 的名称、模板及编码输出，因此已安装的非 UTF-8 locale 可输出非 UTF-8 字节。

### 新行为

`crates/soma-time/src/time_locale.rs` 在启动时按首个非空的 `LC_ALL`、`LC_TIME`、`LANG` 选择名字，去掉 `.编码`、保留 `@modifier`，
再解析为 `pure-rust-locales` 中的静态 locale；无匹配时用 POSIX。不依赖宿主是否安装该 locale；
`crates/soma-time/src/formatter.rs` 的星期、月份、era、替代数字与模板使用静态 UTF-8 文本，不按编码后缀转码。

### 范围与限制

影响 format、状态栏等时间本地化输出。编码后缀被忽略和 locale 数据的可用集合不同，都可能造成差异；这两点随本条一并批准，
但不宣称静态表与任意 glibc 版本的 locale 数据完全相同。CLI 是否保留非 ASCII 输出还取决于 client
的 UTF-8 标志，对照使用显式 `-u` 排除该因素。

### 验证

2026-10-15 宿主仅安装 C、C.UTF-8、en_US.UTF-8、zh_CN.UTF-8。隔离运行中，C.UTF-8 与 zh_CN.UTF-8 的星期/月名相同；
指定未安装的 `zh_CN.GB18030`、`ja_JP.eucJP` 时，固定 C 输出英文星期/月名，Soma 分别输出中文、日文的 UTF-8 文本。
“已安装非 UTF-8 locale 的编码差异”仅由源码和 C locale 语义确认，因本机缺该 locale **未复现**。
命令与原始字节见 `_ref/progress/ddd-architecture/evidence/diff-md-audit/verification.md` 的 #18。

## 未设置颜色的调色板查询不再越界

**授权日期：2026-10-15（用户要求将此前会话中已实施、与固定 C 不同的行为补登记）。状态：已实现（实施日期见各项）。**

### 原行为

`colour.c:1251–1267` 的 `colour_palette_get` 未拒绝颜色哨兵 `-1`；它还会对该负数清除 `COLOUR_FLAG_256` 位，
有表时以仍为负数的下标读取 `palette` / `default_palette`，属越界读。无表时原本就返回 `-1`。

### 新行为

`crates/soma-kernel/src/colour/colour_palette.rs::get` 对 `Colour::Unset` 返回 `None`，只为 basic、bright、palette 颜色查询表项
（2026-09-26）。正常索引、覆盖优先级与未设置颜色的其他语义不变。

### 范围与限制

这是异常参数的确定化，**未找到当前公开输入把 `Unset` 送入有表的 palette 查询的路径**：普通颜色解析拒绝 `-1`，
空颜色选项产生的 cursor colour 不经该查询，clock mode cell 则带 `NOPALETTE`。不将它表述为已证明的正常渲染变化或 C 崩溃。

### 验证

双边源码核对；现有 `overrides_the_sixteen_colours_and_palette_entries` 单测包含“有表时 Unset 仍为 None”的断言，
本轮未重跑该单测，也未构造 C UB 执行。公开输入差异**未复现**；调用路径与限制见
`_ref/progress/ddd-architecture/evidence/diff-md-audit/verification.md` 的 #20。

## 活动 client 目标补齐 session

**授权日期：2026-10-15（用户要求将此前会话中已实施、与固定 C 不同的行为补登记）。状态：已实现（实施日期见各项）。**

### 原行为

固定 C `cmd-find.c:1014–1025` 为 `@`、`{active}`、`{current}` 填入活动 client 的 winlink/window/pane，却不填 session。
`swap-window` 的 group 检查与选择因此使用 NULL session（`cmd-swap-window.c:52–64,83–92`）；
`select-window` 也把它传给 `session_select`（`cmd-select-window.c:95–96,143`）。

### 新行为

`crates/soma-command/src/target/find_state.rs::resolve` 同时填入活动 client 的 session（2026-10-12），不是队列先前保存的 session。
除了消除 Soma 原先的不完整 target 状态，也产生以下已实测的固定 C 差异（在已 attach 的 control client 中发命令）：

| 操作 | 固定 C | Soma |
| --- | --- | --- |
| `swap-window -d -s a:1 -t @`，client 在 a:0 | server `SIGSEGV` | 成功交换，server 存活 |
| 跨未分组 session 的 `swap-window -d … -t @` | server `SIGSEGV` | 成功交换，server 存活 |
| 同组不同 session 的 `swap-window … -t @`，不带 `-d` | 未拒绝，group 同步后两索引都指向原 `@0`，并发出 window 通知 | 报 `can't move window, sessions are grouped`，窗口不变 |
| 上述同组场景带 `-d` | server `SIGSEGV` | 同一分组错误，server 存活 |
| `select-window -t @` | server `SIGSEGV` | 成功，server 存活 |
| `display-message -p -t @ '#{session_name}\|#{window_id}'` | `\|@0` | `a\|@0` |

### 范围与限制

`{active}`、`{current}` 的 swap 矩阵结果与 `@` 相同；通过文本命令传入时须引用花括号，避免被 parser 当成命令块。
不带 `-d`、同 session 或未分组跨 session 的交换在本轮两边均成功、窗口与选中索引相同，不列为差异。
不声称已穷尽所有 target 消费方、hook、链接 window 或交互 client 的效果。

### 验证

2026-10-15 bwrap 内真实 `-C attach-session`，三个 target × 同 session / 不同 session / 同组不同 session × 带/不带 `-d`，
每边 18 场景；另对 `@` 运行 format 和 select-window 两个消费方。逐项保存 control 原始响应、server 退出信号及交换后
`list-windows`，没有把崩溃后的 server 自动重启。现有单测 `active_client_targets_carry_the_client_session` 本轮未重跑。
原始证据见 `_ref/progress/ddd-architecture/evidence/diff-md-audit/verification.md` 的 #21。

## C 资源未释放的三处路径

**授权日期：2026-10-15（用户要求将此前已修正的 C 缺陷登记为差异）。状态：已实现。**

### 原行为

固定 tmux `95c1c3d7` 的以下三处路径丢失了仍需释放的分配或命令列表引用：

- **非空 CLI 命令解析失败**：`arguments.c:490–500` 的 `args_from_vector` 分配参数值数组，并逐个复制 argv 字符串。
  `server-client.c:2753–2758` 遇 `CMD_PARSE_ERROR` 跳到错误分支，绕过 `2762–2764` 的 values 清理；
  `2778–2785` 只释放 argv 与错误消息，不释放这份独立数组及其值。连接已有 server 后执行未知命令即可进入，
  不需要畸形私有 IPC；命令 client 退出并不会回收 server 中丢失的分配。
- **customize 选项预览显示父级值**：`window-customize.c:1330` 先分配当前值，`1433`、`1445` 又可把同一个
  `value` 指针覆盖为 window/global 的值，`1454` 只释放最后一个值。非数组选项的当前 owner 与父级不同、
  对应父级有本地值且预览高度足够时可进入。例如 session 局部覆盖选项、global 也有值时，显示 `Global value:`
  的赋值会丢失此前的当前值；pane 的预览还可能依次显示 window 和 global 值。
- **动态解析的 `@` hook 成功入队**：`hooks.c:156–168` 解析用户 hook 后调用 `hooks_insert_one`，未释放 parser
  交出的初始 list 引用。`cmd.c:600–605` 的新 list 初始引用数为 1，`cmd-queue.c:492–495` 另外为每个队列命令
  增加引用，移除 item 时只归还该 item 的引用（`429–432`），因此队列执行完仍留下初始引用及命令内容。
  可用非空、可解析的 `@` hook 经 `set-hook -R @name` 运行，或注册后以 `set-hook -E @name` 触发。

### 新行为

- CLI 参数值由局部 `Vec<ArgValue>` 持有；解析错误报告后返回时，数组及参数字节的 owner 正常析构
  （`crates/soma-command/src/queue/queues.rs:69–85`；入口 `crates/soma-client/src/client_messages.rs:359–374`）。
- customize 当前值保存在拥有型快照中，绘制只借用它；window/global 的临时值分别由独立局部变量持有，
  正常退出或预览写入提前结束都会释放各自的值，不因重赋值丢失旧值
  （`crates/soma-ui/src/mode/customize/option_snapshot.rs:16–21`、`customize_mode_state.rs:601–603,771–816`）。
- 动态解析的 hook list 以拥有型 `CommandValueRef` 交给队列；入队只保留队列所需的引用，不遗留 parser 的初始引用，
  最后一个持有者释放后 list 随之销毁（`crates/soma-events/src/hooks/hooks.rs:381–423`、
  `crates/soma-app/src/hook_commands_ports.rs:64–77`、`crates/soma-command/src/table/cmd_list.rs:229–232`、
  `crates/soma-command/src/queue/queue_item_batch.rs:38–85`）。

### 范围与限制

只登记上述资源生命周期修正，不据此宣称命令错误文本、预览内容或 hook 命令语义发生变化。
customize 路径要求有 attached client，并且实际绘制进入相应父级值分支；预览未显示父级值时不属于这里的覆盖泄漏。
hook 项限定已证明可达的 `@` hook 成功解析路径；普通已存命令列表的借用不属于该缺陷，
也不把未证明可达的非 `@` 展开失败错误字符串另算一处。

### 验证

2026-10-15 逐项核对固定 C 与当前 Soma 的分配、引用增减和作用域释放；**未做内存测量**，
未运行泄漏检测器、RSS 对照、重复触发后的增长率采样，也未诱发 C 内存错误。
另在 bwrap 私有 server 中对照现有二进制：未知 CLI 命令两边均退出 1，stderr 为
`unknown command: diff-a-no-such-command`（带末尾 LF）；用户 hook 经 `-R` 与 `-E` 均成功执行相同命令。
这些输出对照仅确认所测命令结果，不代替释放证据。未运行 customize 的真实 PTY 预览或测量其重绘分配。
双边行号、二进制身份和原始输出见
`_ref/progress/ddd-architecture/evidence/diff-md-audit/draft-a.md` 的裁定与运行证据。

## 空参数与零长度 argv 的边界处理

**授权日期：2026-10-15（用户要求将此前已修正的 C 缺陷登记为差异）。状态：已实现。**

### 原行为

- 展开型百分比参数：`arguments.c:1068–1076` 的 `args_string_percentage_and_expand()` 先取 `strlen(value)`，
  随即读取 `value[valuelen - 1]`，未排除原始参数为空串；长度为零时下标下溢，属于越界读。公开可达例是对已经浮动的 pane
  执行 `move-pane -t <目标> -X ''` 或 `-Y ''`（`cmd-join-pane.c:219–237,449–468`）。不保证 C 必然崩溃或报出不同文本。
- 私有命令 argv 解包：`cmd.c:303–318` 的 `cmd_unpack_argv()` 在 `1 <= argc <= 1000` 时先写
  `buf[len - 1] = '\0'`，再检查 `len == 0`。`server-client.c:2734–2745` 允许只有 argc 头、没有 packed argv 的
  `MSG_COMMAND` 进入该函数，因此会写到 argv 缓冲区起点之前；该地址可能仍在整条消息的分配内，不能据此声称已证明堆外写或崩溃。

### 新行为

- `crates/soma-command/src/args/args.rs:338–350` 经 `crates/soma-kernel/src/number.rs:23–41` 用有界切片判断 `%` 后缀，空串不会读取最后一个字节，
  而是正常进入数字解析并得到 `invalid`；上述浮动位置参数通过原有错误路径报告 `position invalid`。
- `crates/soma-tmux-ipc/src/message/command.rs` 的 `Command::decode`（`:58–90`）在取一个参数之前先检查剩余切片是否为空；缺少参数
  就以 `CommandDecodeError::Arguments` 拒绝，不改写接收缓冲区。`crates/soma-app/src/connection/dispatch.rs`（`command`） 仍把它映射为 `command too long`。

### 范围与限制

- 第一项仅修正**原始参数本身为空**时的读取，不把“非空 format 展开后为空”另算一个 C 越界路径。未走 format 展开的
  `args_string_percentage()` 在 C 中原本已有空串检查（`arguments.c:1005–1008`），两边该分支仍报告 `empty`，不是本项差异。
- 第二项是**畸形私有 IPC** 的边界修正，不是公开 control 文本协议变更；正常 CLI 的每个 argv 字符串都带终止 NUL，不能产生
  “正 argc、零字节 argv body”。`argc == 0` 的默认命令分支、合法的单个空参数（一个 NUL 字节）及正常 argv 语义不变。
- 登记的是消除越界访问，不是承诺改变原有拒绝文本、C 的具体退出信号或异常输入的全部后果。

### 验证

2026-10-15 对照上述双边源码与公开调用点、私有消息入口。当前 `crates/soma-kernel/src/number.rs::tests::refusals::number_boundaries`
含展开型空串返回 `invalid`、普通百分比空串返回 `empty` 的断言；本轮未重跑该单测。
**未运行 C 空串越界读或零长度 argv 越界写**，未发送畸形 `MSG_COMMAND`，也未用 sanitizer 或内存布局注入诱发崩溃；
不将源码核验写成双边运行复现。完整定位与未运行边界见
`_ref/progress/ddd-architecture/evidence/diff-md-audit/draft-b.md` 的“六项裁定”与“本轮验证记录”。

## control client 的 capture 输出不再收窄长度

**授权日期：2026-10-15（用户要求将此前已修正的 C 缺陷登记为差异）。状态：已实现。**

### 原行为

`capture-pane -p` 输出给 control client 时，`cmd-capture-pane.c:445–449` 以 `(int)len` 作为 `%.*s` 的精度；
`len` 原为 `size_t`，这里指去掉一个尾随换行后的长度。在当前 Linux x86_64 GNU 平台，窄化可能变成负数或更小的非负数。
首个变负区间为 `2^31..2^32−1` 字节：负精度按未指定精度处理，失去原 capture 长度上限；变成较小非负数则可能提前截短。
capture 的拼接缓冲区只分配额外一个字节、并不保证终止 NUL（`cmd-capture-pane.c:70–77,403–406`），
因此失去精度上限后存在越界读风险；不是所有超过 `INT_MAX` 的 capture 都必然越界或崩溃。

### 新行为

`crates/soma-command/src/pane/capture.rs:504–524` 仍去掉一个尾随换行，再按 `Vec` 的真实长度把字节交给 control writer，不转换为 `int` 精度。
`crates/soma-control/src/control_replies.rs:61–66,111–125` 先有界组装 reply，再保留原 C string 语义、截到首个 NUL；
不会因为长度窄化而截到错误位置或继续读取 capture 缓冲区之外的字节。

### 范围与限制

- 仅指 `capture-pane -p` 的 control-client 输出分支；正常短 capture、首 NUL 截断、协议补一个换行、命令 guard 与通知顺序不因此改变。
  不表示 control 回复改成支持任意嵌入 NUL 的二进制协议，也不包含旧 Soma 自己曾有的 debug-log 精度问题。
- **不承诺多 GiB capture 能成功输出。** reply 组装仍可能内存耗尽；组装后还受 64 MiB 的 control reply budget 限制
  （`crates/soma-control/src/mod.rs:22`、`control_state.rs:376–390`），超限走既有 `too far behind` 处理。
- 该极端长度路径有公开入口，但本轮没有构造达到窄化区间的历史或输出；具体超大输入的错误、退出与资源效果未作双边运行证明。

### 验证

2026-10-15 双边源码核对确认上述转换被有界字节写入替代；没有制造多 GiB 输入，也没有执行可能越界的 C 大缓冲区路径。
bwrap 私有 server 中另运行普通 `-C capture-pane -p -t a:0 -S 0 -E 2`，正文两边逐字节同为
`DIFF_B_CAPTURE\nraw-\xc3\xa9\nEND_B`，命令退出 0、stderr 为空；该检查只证明本次普通输出相同，不是极端边界回归通过。
原始 control stdout、binary 哈希与运行限制见
`_ref/progress/ddd-architecture/evidence/diff-md-audit/draft-b.md` 的“本轮验证记录”。

## choose-tree 删除自身所在 window 后 server 不再退出

**授权日期：2026-10-22（用户：“记录在DIFF中，并且fix掉”）。状态：已实现。** 纠正固定 C 与旧 Soma 共有的崩溃；这是有意偏离
固定 tmux `95c1c3d7` 的用户可见变化。

### 原行为

在 choose-tree 里对承载该 mode 的 window（或包含它的 session，或 tagged 集合包含它）按 `x`/`X` 并确认 `y`：kill 在同一次按键里
释放了 mode（`mode_tree_free`），`window-tree.c:1454–1458` 的 `window_tree_key` 随后仍调用 `mode_tree_get_current(data->data)` 读取
已释放的 mode 数据。固定 C 的 server 因此退出，其他 session 与 window 一并丢失，后续命令报 `no server running`；
旧 Soma 在同一点读取已清空的树行，`TreeItem::tree` 的 `unreachable!` 使 server panic。只删除别的 window 不触发。

### 新行为

`crates/soma-command/src/interaction/mode/tree.rs::window_tree_mode_key` 在共享输入处理返回后检查该 mode 是否仍存活；已在本次按键中关闭时立即
返回，不再读取树行、绘制或 reset pane。window 照常被删除，server 存活，session 的其他 window 与 client 不受影响。

### 范围与限制

只改 choose-tree 的按键分派在 mode 已关闭后的去向；kill 的目标、确认提示、renumber、通知顺序与删除别的对象的行为不变。
删除 pane 走延迟关闭屏障，不在按键中同步释放 mode，原本就不触发。

### 验证

- 单测 `command::interaction::mode::entry::tests::zoom::choose_tree_killing_its_own_window_stops_key_dispatch` 与
  `…::choose_tree_killing_tagged_windows_including_its_own_stops_key_dispatch`：去掉修复时两者都以原 `unreachable!` panic 失败，
  恢复后通过（`_ref/progress/slots-redesign/evidence/r6-choose-tree-self-kill/mutation-red.log`、`green.log`）。
  删除包含自身的 session 走同一检查，未单独测试。
- 真实 PTY：`tests/e2e/check-lifecycle-contracts.py` 的 `choose-tree-kill-own-window`（attached client、`choose-tree -wN`、`x`、`y`），
  Soma 通过并只剩另一 window。
- 固定 C 的崩溃：R6 复审在 bwrap 私有 server 中双边复现，server 日志保存在同一 evidence 目录（`tmux-server-23.log` 为 C，
  `tmux-server-5.log` 为修复前 Soma）；同一 lifecycle 脚本对固定 C 运行时，此前 113 个观察点与 Soma 逐项一致，到本场景的 `y`
  时报 `server exited unexpectedly`（`c-lifecycle-contracts.stderr`、`{c,soma}-lifecycle-observations.json`）。

## client 在文件传输中途断开后，等待它的命令结束并释放 client

**授权日期：2026-11-03（用户：“记录一下这个问题，记录到DIFF.md中”）。状态：已实现（随 LIA-609 的一次性等待源 `soma_turn::completion` 落地）。**
纠正固定 C 的资源泄漏；没有用户可见的输出变化。

### 原行为

server 要求一个尚未 attach 的 client 读写文件时，等待文件的命令（`load-buffer -`、`source-file -`、`save-buffer`/`show-buffer`
写回 client，以及对未 attach client 的普通路径读写）停在队列上，等文件的完成回调执行 `cmdq_continue`。client 若在传输完成前
断开：

1. `server_client_lost`（`server-client.c:378-387`）先给 client 置 `CLIENT_DEAD`，再给它的每个文件设 `EINTR` 并 `file_fire_done`；
2. `file_fire_done_cb`（`file.c:156-165`）只在文件已关闭、没有 client 或 client 未死时调用回调，这里三者都不满足，于是直接释放文件，
   命令的完成回调（如 `cmd_load_buffer_done`）不执行，`cmdq_continue` 永远不发生；
3. 等待的 item 入队时持有 client 的一个引用（`cmd-queue.c:318-319,344-345`），引用数到不了 0，`server_client_free`
   （`server-client.c:461-486`）永不执行。该 client 已从 `clients` 链表摘除，`server_loop` 也不再排空它的队列。

结果是 client 结构、它的命令队列、等待的 item、命令列表与命令私有数据一直留到 server 退出。每次泄漏一组，不累积成别的错误，
client 已死，所以没有输出。

### 新行为

Soma 的文件等待是命令 await 的一次性等待源，领域只持完成端。上述路径里完成端没有完成就被丢弃，等待的命令收到“没有结果”后
不做任何事、直接结束：不打印（client 已死，`%begin`/`%end` 块早已结束），不设 buffer，不执行 source 的命令。item 随之移出队列，
它对 client 的引用释放，死 client 照常回收。

### 范围与限制

- 只改“client 已死、文件未关闭、回调被跳过”这一条路径上等待命令的去向；`EINTR` 的设置、`file_fire_done_cb` 的判定、
  文件已关闭或 client 存活时的回调、其余 client 断开的处理顺序不变。
- 死 client 队列里排在后面的命令仍按 `cmdq_fire_command` 的规则不执行（`cmd-queue.c:583-584`），与固定 C“永远排不到”的可观察结果相同。

### 验证

- 固定 C 的泄漏（2026-11-03，`-vv` server 日志）：CLI client 执行 `load-buffer -b leak -`。stdin 为普通文件时 buffer 设上、该 client
  断开后立即 `free client … (0 references)`；stdin 为一直没有数据的 FIFO、1 秒后 `kill -9` 该 client 时，日志有 `lost client` 而
  之后直到 kill-server 都没有对应的 `free client`，buffer 也没有设上。脚本 `_ref/script/c-lost-client-file-leak.sh`，
  日志摘录 `_ref/progress/resource-layer/evidence/c-lost-client-file-leak/`。
- Soma 侧回归：`crates/soma-handlers/src/buffer/load.rs` 的 `lost_load_buffer_client_finishes_silently_and_releases_all_pins` 与
  `lost_source_file_client_finishes_silently_and_releases_all_pins`。远端读取未关闭时 client 断开，被抑制的完成送达后命令结束：
  不设 buffer、不执行 source 的命令与排在后面的命令、消息日志不变，队列清空，该 client 的 pin 归零。
