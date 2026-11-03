# soma-platform

OS 适配与 BSD compat：把操作系统能力和上游依赖的 libc/BSD 行为包装成 Rust 接口。日志在 `soma-log`，纯文本算法（fnmatch、
正则）在 `soma-text`，JSON 在 `soma-json`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `os_error.rs` | OS 错误的 C 库文本（`strerror`） |
| `stdio.rs`、`defaults.rs` | 原始字节标准流输出；平台路径常量 |
| `shell.rs` | shell 选择、校验与路径展开 |
| `pty.rs`、`close_from.rs` | PTY 对与 `login_tty`；exec 前批量关闭描述符（终端属性应用在 soma-runtime 的 `terminal`） |
| `system.rs`、`query.rs`、`account.rs` | `system(3)`；NSS 用户与组查询；HOME 缓存 |
| `get_opt.rs`、`process_name.rs` | BSD `getopt(3)`；程序名与信号名 |
| `glob.rs` | source-file 的文件系统 glob |
| `osdep_linux.rs` | Linux 专用探测：按进程组查前台进程名与 cwd（cwd 失败才查询会话首进程）、时钟与本进程描述符的 best-effort blocking 设置 |
| `signal_disposition.rs` | 按顺序设置默认或忽略的信号处置；本进程角色与 fork 后的子进程共用 |

## 设计约束

- 系统能力按 std → `rustix` → `nix` 的顺序选 typed API（std 语义等价时优先，规则见[开发指南](../../docs/devguide.md)）；
  不手写 `extern "C"`、不复制 C 类型布局、不直接依赖 `libc`。
  必须直接调用的 C 函数经 `nix::libc` 并写 `// SAFETY:`；新增前先说明 typed API 为何不满足契约。
- C 字符串只在 `system.rs`、`query.rs` 这类 OS 边界内当场构造，不出现在接口里。
