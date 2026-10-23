# platform 领域

此目录包含 OS 适配与 BSD compat 实现，也包含字节与所有权适配；不能把现有模块划分当成最终架构。

## 模块地图

| 关注点                                                                                        | 位置                                      |
| --------------------------------------------------------------------------------------------- | ----------------------------------------- |
| 模块装配、浮点入口与 `GetOpt` 的永久重导出                                                    | `mod.rs`、`bytes/mod.rs`、`log/mod.rs`    |
| Linux 专用探测：前台进程名、cwd、终端尺寸等                                                   | `osdep_linux.rs`                          |
| BSD `getopt(3)` 兼容 `GetOpt`（`start_argument` 接纳 argv cluster，`next_opt` 解析选项）           | `get_opt.rs`                              |
| 程序名（`getprogname`）与信号号的 tmux 十进制 fallback 名字（`sig2name`）                     | `process_name.rs`                         |
| 整条消息构建（`build_bytes`、`built_bytes`，后者按 C 字符串在首个 NUL 截断）与 OS 错误文本（`error_text`）；整条组装缓冲 `ByteWriter` | `bytes/building.rs`；`bytes/byte_writer.rs` |
| libc `system(3)`（lock 命令；保留 libc 的 SIGCHLD/INT/QUIT 处理），C 字符串只在此当场构造 | `system.rs` |
| 原始字节标准流输出；平台路径（`PATH_*`）                                                      | `stdio.rs`；`defaults.rs`                 |
| C 浮点常量解析与十六进制 nearest-even 舍入（入口仍为 `platform::{parse_c_float,hex_float_magnitude}`） | `float.rs`（私有）                        |
| source-file 文件系统 glob：raw bytes、slash 保留与字节排序（`glob_matches`；无 root 重导出）  | `glob.rs`                                 |
| 纯文本工具：`vis`/`unvis`、`VisFlags`、`strtonum`、`is_c_space`                               | `src/text/`                               |
| base64                                                                                        | `base64.rs`                               |
| 进程日志状态与日志/fatal 宏（`LoggerState`）、消息构建 `LogMessage`、日志字节 `LogBytes`      | `log/logger.rs`、`log/log_message.rs`、`log/log_bytes.rs` |
| shell 选择与检查、argv[0] 字节构建、路径与路径列表展开                                        | `shell.rs`                                |
| 命令单词转义、argv 拼接与模板替换（`args_escape`、`args_escape_into`、`cmd_stringify_words`、`template_replace`；command、format、mux、ui 共用的唯一实现） | `command_words.rs` |
| PTY 对 `Pty`（glibc `openpty` 语义）与子进程 `login_tty`                                      | `pty.rs`                                  |
| exec 前批量关闭描述符 `close_from`（glibc `closefrom` 语义，含 procfs 回退与失败 abort）        | `close_from.rs`                           |
| 用户/组查询；HOME 字节的唯一缓存 `HomeDirectory`（非空 `HOME` 优先，否则 NSS；成功才缓存；根持有，经各借用包读（`ClientBorrow::home`））（NSS 原始调用在 `query.rs`；UTF-8 值/宽度算法在 `src/text/`；packed 字符身份在 `src/kernel/packed_char.rs`） | `account.rs`、`query.rs`                  |
| 字节 regex `PosixRegex`（`regex::bytes`）、fnmatch                                            | `posix_regex.rs`、`fnmatch.rs`            |
| layout JSON 字节 parser（`parse_object_value` 分派 object 字段值） | `json/parser.rs` |
| 日历转换与 strftime（`jiff`）：`localtime`/`gmtime`、`Calendar`、`TimeLocale`、格式上下文 `Formatter`、转换说明 `Spec`、`Era`、输出 `TimeWriter` | `time.rs`、`calendar.rs`、`time_locale.rs`、`formatter.rs`、`spec.rs`、`era.rs`、`time_writer.rs` |

## 约束与风险

- 不再手写 `extern "C"` 声明或复制 C 类型布局，也不引入直接的 `libc` crate 依赖；系统能力走
  std、Tokio、 `nix`/`rustix` 等 typed API，必须直接调用的 C 函数经 `nix::libc` 重导出并写
  `// SAFETY:`。
- 新增 OS 能力先评估 std、Tokio 或契约吻合的 typed crate；不要仅为方便新增直接 libc 调用。
- `bytes/` 先完整组装再交给 sink，永远不输出半条消息；分配失败走 Rust 默认 OOM（abort）。它不是
  `printf` 引擎，原始字节（可含非 UTF-8 和 NUL）走字节方法。
