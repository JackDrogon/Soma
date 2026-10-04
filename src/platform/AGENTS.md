# platform 领域

此目录包含 OS 适配与 BSD compat 实现，也包含字节与所有权适配；不能把现有模块划分当成最终架构。

## 模块地图

| 关注点                                                                           | 位置                                                     |
| -------------------------------------------------------------------------------- | -------------------------------------------------------- |
| Linux 专用探测：前台进程名、cwd 等                                               | `osdep_linux.rs`                                         |
| BSD/OpenBSD 兼容函数（`getopt_long`、`vis`/`unvis` 与 `VisFlags`、`strtonum` 等） | `compat/`                                                |
| 整条消息构建（`build_bytes`、`build_c_string`）                                  | `bytes.rs`                                               |
| 原始字节标准流输出、`is_c_space`、C 浮点常量解析（`parse_c_float`）、平台路径（`_PATH_*`） | `mod.rs`                                                 |
| base64                                                                           | `base64.rs`                                              |
| PTY 对（glibc `openpty` 语义）与子进程 `login_tty`                               | `pty.rs`                                                 |
| 用户/组查询（字符编解码与宽度在 `terminal/utf8.rs`）                             | `account.rs`                                             |
| 字节 regex（`regex::bytes`）、fnmatch/glob、日历与 strftime（`jiff`）             | `posix_regex.rs`、`fnmatch.rs`、`time.rs`                |

## 约束与风险

- 不再手写 `extern "C"` 声明或复制 C 类型布局，也不引入直接的 `libc` crate 依赖；系统能力走 std、Tokio、
  `nix`/`rustix` 等 typed API，必须直接调用的 C 函数经 `nix::libc` 重导出并写 `// SAFETY:`。
- 新增 OS 能力先评估 std、Tokio 或契约吻合的 typed crate；不要仅为方便新增直接 libc 调用。
- `bytes.rs` 先完整组装再交给 sink，永远不输出半条消息；分配失败走 Rust 默认 OOM（abort）。它不是
  `printf` 引擎，原始字节（可含非 UTF-8 和 NUL）走字节方法。
