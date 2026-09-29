# platform 领域

此目录包含仍在迁移的 C ABI/compat 边界，也包含字节与所有权适配；不能把现有模块划分当成最终架构。

## 模块地图

| 关注点 | 位置 |
| --- | --- |
| C2Rust 保留的 libc 声明、常量与结构布局 | `libc_bindings.rs` |
| Linux 专用探测：前台进程名、cwd 等 | `osdep_linux.rs` |
| BSD/OpenBSD 兼容函数（`fdforkpty`、`getopt_long`、`vis`/`unvis`、`strtonum` 等） | `compat/` |
| C 堆分配入口 `xmalloc`/`xcalloc`/`xstrdup`/`xmemdup` 等，失败即 fatal | `xmalloc.rs` |
| 显式报告分配失败的整条消息构建 | `bytes.rs` |
| `#[repr(C)]` 结构里的原生字段句柄 | `opaque.rs` |
| base64、`CStr` 键、`is_c_space`，以及测试用分配失败 harness | 其余文件 |

## 约束与风险

- `libc_bindings.rs` 的布局和签名只对固定的 Linux x86_64 基线验证过。不要据此声称其他平台可用，也不要整体换成 `libc` crate；新代码直接走 std、Tokio、`nix` 等 typed API，让旧声明随调用方迁走而消失。
- 新增 OS 能力先评估 std、Tokio 或契约吻合的 typed crate；不要仅为方便继续扩张过渡 ABI 声明。
- `xmalloc.rs` 仍是 `no_mangle` 导出，因为翻译模块经自己的 `extern "C"` 声明调用并用 `free` 释放。最后一个 C 堆拥有者迁走后一起删除。
- `bytes.rs` 先完整组装再交给 sink，分配失败保留真实 `TryReserveError`，永远不输出半条消息。它不是 `printf` 引擎，原始字节（可含非 UTF-8 和 NUL）走字节方法。
- `OpaqueBox<T>` 的所有权等同 `Box<T>`，只改声明布局以躲过 `improper_ctypes`。它只能嵌在由 Rust 创建和 Drop 的对象里，calloc/free 管理的对象不能持有它。宿主结构去掉 `#[repr(C)]` 后应直接改成原生字段。
- `compat/fdforkpty.rs` 位于 fork 边界，子进程侧同样受 `src/process/` 的无分配约束。
