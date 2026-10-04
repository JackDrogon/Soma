# 与固定 tmux 基线的行为差异

本文件记录已经明确确认并获用户授权的行为差异，不是完整兼容性清单。
对照基线为 tmux `e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`）；
当前验收平台为 Linux x86_64 GNU。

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

## `codepoint-widths` 区间终点为 `U+7FFFFFFF`

**授权日期：2026-09-26。状态：已实现，定向单元测试通过。**

### 原行为

固定基线 `utf8.c` 的 `utf8_add_to_width_cache` 解析 `U+XXXX-U+YYYY=W` 后，以
`for (wc = wc_start; wc <= wc_end; wc++)` 逐个写入宽度缓存，计数器是有符号的 `wchar_t`。
终点为 `U+7FFFFFFF`（`WCHAR_MAX`）时，写入最后一个码点后 `wc++` 有符号溢出，属未定义行为；
在 Linux x86_64 GNU 上实际表现为回绕后条件恒真，读取该选项的进程陷入死循环。
C2Rust 首次翻译以 wrapping 运算复现了这一死循环。

### 新行为

区间以 `RangeInclusive` 遍历，写入终点 `U+7FFFFFFF` 后正常结束，缓存内容与终点为其他值时
的规则相同（区间内每个码点写入同一宽度）。其他条目的解析、拒绝规则及宽度缓存语义不变。

### 授权范围

用户已明确要求把这一差异写入本文件。仅覆盖上述有符号溢出导致的不终止；不改变
`codepoint-widths` 的语法、取值范围或大区间本身的写入代价（例如覆盖大半码点空间的区间在两边
都要逐个写入）。

### 验证

`src/terminal/utf8.rs` 的 `a_range_ending_at_the_largest_code_point_terminates` 断言
`U+7FFFFFFE-U+7FFFFFFF=2` 产出且仅产出这两个码点。其余解析规则由同文件
`codepoint_width_entries_parse_like_tmux` 及 B1.F1 的新旧实现差分测试覆盖，差分语料为避开 C
的死循环使用 `U+7FFFFFFE` 作为终点，证据见
`_ref/progress/rust-idiom-migration/evidence/B1.F1/20260926-utf8/README.md`。

## C 未定义行为与调试日志的四处确定化

**授权日期：2026-09-27。状态：已实现；定向单元测试已添加，结果见“验证”。** 用户确认四处一并登记，视为
对固定基线的修正。以下行号均指固定基线源码。

### 空的 `user-keys` 序列

原行为：`tty_keys_build` 把 `user-keys` 的每一项交给 `tty_keys_add1`（`tty-keys.c:453`）。值为空串时
（如 `set -g user-keys[0] ""`），函数把结尾的 `\0` 当作第一个字符存入节点后执行 `s++`，读取字符串结尾之后的
字节，属越界读；按键树里可能多出取决于内存内容的节点。

新行为：空序列不加入按键表；其余项照常加入，后加入的序列仍替换冲突的早先按键。

### terminfo 能力项缺少 `=`

原行为：`tty_term_create`（`tty-term.c:574`）以 `strcspn(caps[i], "=")` 求名字长度后取
`value = caps[i] + namelen + 1`；项内没有 `=` 时该指针越过字符串结尾，随后按能力类型读取，属越界读。
正常 tmux client 发送的能力快照总是 `名字=值`，只有自行实现私有协议的异常 client 能发出这种项。

新行为：没有 `=` 的项不设置任何能力（与名字为空的项同样跳过）；其余项照常解析。

### 已清除的 `COLORTERM`

原行为：`tty-term.c:632` 在 client 环境中找到 `COLORTERM` 条目后直接 `strcasecmp(envent->value, ...)`；
条目处于已清除状态（`value == NULL`）时是对空指针调用。固定基线里 client 环境只经 `environ_put` 填入、总带值
（`environ.c:153`），该路径实际不可达。

新行为：已清除视为未设置，不据此启用 `RGB` 或 `256` 特性。

### `-v` 调试日志中的命令队列名

原行为：`cmdq_name`（`cmd-queue.c:96`）把 `<client 名>` 格式化进同一块 `static char s[256]` 并返回其指针；
`cmdq_next` 开头保存该指针（第 706 行）后执行命令，若命令向另一个 client 的队列追加命令，`cmdq_append` 再次
调用 `cmdq_name`（第 323 行）覆盖缓冲区，`cmdq_next` 之后的日志行显示成另一个 client 的名字。

新行为：每次调用返回独立的字节串，日志始终显示当前队列所属的 client。只影响 `-v` 写出的
`tmux-server-*.log`，不影响任何命令输出。名字超过缓冲区时终止 server 的行为（`xsnprintf` 溢出）保持不变。

### 授权范围

仅覆盖上述四处由越界读、空指针或共享静态缓冲区造成的结果；`user-keys`、能力快照、`COLORTERM` 与日志的其余
语义不变。

### 验证

- `src/terminal/tty_keys.rs` 的 `an_empty_key_sequence_is_not_stored`：空序列不产生节点，后续非空序列正常加入。
- `src/terminal/tty_term.rs` 的 `entries_without_equals_and_a_cleared_colorterm_are_ignored`：能力项 `colors`
  （无 `=`）不设置 `colors`、同批的 `clear=x` 正常设置；`COLORTERM` 已清除与未设置得到相同的 client 特性。
- `src/command/cmd_queue.rs` 的 `queue_names_are_independent_values`：两次调用各自得到 `<first>`、`<second>`，
  空 client 为 `<global>`。
- 2026-09-28 运行结果：三项定向测试 3/3 通过（`just test -E` 按名字过滤）；同日 `just verify --full`
  （含全部单元测试与固定上游 151 项）PASS。

## server 整理定时器不再调用 `malloc_trim`

**授权日期：2026-09-30（用户："选择M1，感觉没必要了"）。状态：已实现（2026-10-02）。**

固定基线 `server.c` 的 `server_tidy_event` 每小时整理 job 后调用 `malloc_trim(0)`，把 glibc 堆顶的空闲内存
还给系统。Soma 只整理 job、重新挂定时器，不调用 `malloc_trim`：std 没有对应接口，也不为此更换分配器。
差异只在长时间运行的 server 的 RSS 回落上可见；命令、输出、格式与 `-v` 日志（`server_tidy_event: took …`）不变。

## `-v` 调试日志写信号名

**授权日期：2026-10-04（用户："这一类src/platform/libc_str.rs的c str的转换也应该清理了啊"；"之后你要将这个文件内化掉，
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

验证：`src/platform/posix_regex.rs` 的 `pattern_subject_matrix_preserves_declared_results` 冻结两列结果；上游
`format-modifiers`、`copy-mode-commands`、`copy-mode-test-vi`、`copy-mode-test-emacs` 通过。

## `source-file` 通配结果按字节排序

**授权日期：2026-09-30（决定 D6：复用 `platform/fnmatch.rs` 自实现 glob，按字节排序）。状态：已实现（2026-10-02）。**

固定基线用 glibc `glob(3)`（flags 0），结果按 `strcoll` 的 locale 顺序排序。Soma 逐段 `read_dir` 加 `fnmatch` 展开，
前导 `.` 需显式匹配、不做 `~`/花括号展开、无匹配走 NOMATCH，最终结果按原始路径字节排序。C/POSIX locale 下两者顺序
相同；非 C locale 中名字含非 ASCII 或大小写混排时，配置文件的执行顺序可能不同。验证：`cmd_source_file.rs`、
`osdep_linux.rs` 的 glob 测试，以及隔离 server 中 `source-file '<dir>/*.conf'` 依次执行 `a.conf`、`b.conf`、跳过
`.hidden.conf`。

## 字符宽度改用 Unicode 数据，不再依赖 `LC_CTYPE`

**授权日期：2026-09-30（决定 D4：`unicode-width` 取代 glibc `wcwidth`，去掉 `setlocale`）。状态：已实现（2026-10-02）。**

### 原行为

固定基线在 `main` 里依次尝试 `setlocale(LC_CTYPE, "en_US.UTF-8")`、`"C.UTF-8"`、`""`；都失败时以
`invalid LC_ALL, LC_CTYPE or LANG` 退出，选中的字符集不是 UTF-8 时以 `need UTF-8 locale (LC_CTYPE) but have …` 退出。
字符编解码走 `mbtowc`/`wctomb`，显示宽度走 glibc `wcwidth`（tmux 的覆盖表与 `codepoint-widths` 优先）。

### 新行为

不再设置或检查 `LC_CTYPE`，上述两条退出路径消失，tmux 在任何 locale 环境下都按 UTF-8 工作。UTF-8 编解码由
`src/terminal/utf8.rs` 实现，沿用 glibc 的范围：U+10FFFF 以上直到 U+7FFFFFFF 的 4–6 字节形式照常接受，过长形式、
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

`src/terminal/utf8.rs` 的编解码与宽度测试（含 5/6 字节形式、U+110000 宽度 1、`codepoint-widths` 覆盖）；
`cmd_parse`、`input` 解析器、`tty_keys`、`input_keys` 的快照与 `mux::names` 的名字测试改为 UTF-8 下的结果——
旧实现在测试进程中未调用 `setlocale`，记录的是 C locale 的结果；在基点树上让旧实现先选 UTF-8 `LC_CTYPE`
（与 `main` 相同的顺序）后重跑，6 项结果与新实现逐字节一致。宽度差异清单由 `_ref/script/width-diff.py` 复现。
