# soma-platform

OS 适配、BSD compat 与日志：把操作系统能力和上游依赖的 libc/BSD 行为包装成 Rust 接口。纯文本工具在 `soma-text`。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `log/` | 进程日志状态、日志与 fatal 宏、日志消息与原始字节包装 |
| `bytes.rs` | 整条消息的字节组装与 OS 错误文本 |
| `stdio.rs`、`defaults.rs` | 原始字节标准流输出；平台路径常量 |
| `shell.rs`、`command_words.rs` | shell 选择与路径展开；命令单词转义、拼接与模板替换 |
| `pty.rs`、`termios.rs`、`close_from.rs` | PTY 对与 `login_tty`；终端属性；exec 前批量关闭描述符 |
| `system.rs`、`query.rs`、`account.rs` | `system(3)`；NSS 用户与组查询；HOME 缓存 |
| `get_opt.rs`、`process_name.rs` | BSD `getopt(3)`；程序名与信号名 |
| `posix_regex.rs`、`fnmatch.rs`、`glob.rs` | 字节正则、fnmatch 与 source-file glob |
| `osdep_linux.rs` | Linux 专用探测：前台进程名、cwd |
| `json/` | layout JSON 的字节解析 |
| `environment.rs`、`x11_colour.rs`、`text_diagnostics.rs` | 进程环境、X11 颜色数据库、文本诊断 |

## 设计约束

- 系统能力按 std → `rustix` → `nix` 的顺序选 typed API（std 语义等价时优先，规则见[开发指南](../../docs/devguide.md)）；
  不手写 `extern "C"`、不复制 C 类型布局、不直接依赖 `libc`。
  必须直接调用的 C 函数经 `nix::libc` 并写 `// SAFETY:`；新增前先说明 typed API 为何不满足契约。
- C 字符串只在 `system.rs`、`query.rs` 这类 OS 边界内当场构造，不出现在接口里。
- 消息先完整组装再交给 sink，不输出半条；原始字节（含非 UTF-8 与 NUL）走字节方法。
