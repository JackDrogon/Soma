# soma-resource

无领域语义的 IO 资源：一个流对应资源表的一项，唯一的 `Handle<K>` 管生命周期，其他使用者持有可复制的 `Ref<K>`。
代际身份让旧引用在删除或替换后失效。每条流一个通用读写循环：每轮最多写一次、读一次，然后等待下一次唤醒；
没有读取意图就不读取。

流始终由表项持有，因此 `Discard` 首次 poll、句柄 Drop 和 detach 都在当前调用中释放或转移流，不依赖读写循环再次运行。
输入保留在日志中，消费者用绝对偏移访问和消费；取消读取不会丢失已经读入的字节。
IO 失败只停止读写循环并唤醒等待者，流与 fd 保留到所有者关闭或丢弃句柄；此时 `is_open` 仍为 `true`，同步控制仍可操作流。

## 公开接口

| 定义位置 | 项与作用 |
| ---- | ---- |
| `kind` | `Pty`、`Tty`、`Fd`、`Socket`；`ByteStream`、`WriteHalfClose` 限定可用操作 |
| `stream` | `Stream`：标准异步读写，同步终端控制与写半关（默认 `Unsupported`），带描述符的读写（只有 socket 流覆盖）；`BlockingMode` 明示阻塞模式 |
| `handle` | `Handle<K>`、`Ref<K>`、`ResourceKey`；所有权、非拥有引用与代际身份，`Handle::port` 在表存活时取得操作入口 |
| `handle` | `CloseMode`、`CloseOutcome`；丢弃、写完再关、关闭写方向后读到 EOF，报告未发送字节数 |
| `io` | `Io`：资源表本身；`new(opener)` 注入描述符适配器，`open_descriptor(fd, class)` 建流，`open_listener(fd)` 建监听，`open` 存已有流；`port(r)`、`payload` 汇总保留与排队字节及容量 |
| `io` | `DescriptorClass`（`Pty`、`Pipe`、`Terminal`、`Socket`、`File`）与 `DescriptorOpener` trait；角色装入唯一 opener，新的资源种类加方法；`File` 按描述符本身决定阻塞或轮询 |
| `listener` | `Accept` 与 `Listener`：`accept().await` 交出未登记、非阻塞且 close-on-exec 的 fd；监听不是字节流且只有一个使用者，不进流表，析构即关闭 |
| `port` | `Port<K>`：一条流的操作入口（`Rc<Io>` 加 `Ref<K>`）；read、withdraw_read、write、drained、flushed、pending_write、is_open |
| `port` | `Port<Socket>` 的 `next_frame`（解一帧并配上它认领的描述符）与 `write_with_fds`；帧实现 `DescriptorFrame` 给出认领点 |
| `port` | `Port<Pty>` 的 `set_terminal_size`、`has_pending_data`、`foreground_process_group`、`session_leader`；`Port<Fd>`/`Port<Socket>` 的 `shutdown_write`；`descriptor_number` 只提供诊断编号，不做 syscall |
| `port` | `Port<Tty>` 的 `terminal_size`、`termios`、`apply_termios`、`discard_output`、`set_blocking_mode`、`write_immediate`；阻塞模式用 `BlockingMode` 指定 |
| `port` | `written` 等待下一次实际写进展；`set_writable` 控制写门，关闭时保留队列；`decode` 就地解出一帧 |
| `port` | `Read`、`Offset`；start、end、with_unread、consume 管理保留输入 |
| `port` | `take_unread`、`restore_unread`；移出输入以允许解析时回写同一资源表，再放回新读入字节之前 |
| `io_loop` | `Port::io_loop`：调用方单独启动的通用读写循环任务 |
| `child_wait` | `ChildWait`：`Io::expect_child(pid)` 登记，`wait()` 在角色信号阶段 `Io::complete_wait(pid, status)` 交付原始 wait status 后完成；先回收后等待也不丢，析构即注销 |

下面的函数接收调用方实现了 `Stream` 的流，在 current-thread Tokio runtime 中调用：

```rust
use std::rc::Rc;

use tokio::task::{self, LocalSet};

use soma_resource::handle::CloseMode;
use soma_resource::io::Io;
use soma_resource::kind::Fd;
use soma_resource::port::Read;
use soma_resource::stream::Stream;

async fn receive(stream: Box<dyn Stream>) -> std::io::Result<()> {
    LocalSet::new().run_until(async move {
        let io = Rc::new(Io::default());
        let handle = io.open::<Fd>(stream);
        let port = io.port(handle.reference());
        let io_loop = task::spawn_local(port.clone().io_loop());
        while let Read::Data(_) = port.read().await? {
            port.with_unread(port.start(), |bytes| assert!(!bytes.is_empty()));
            port.consume(port.end());
        }
        let outcome = handle.close(CloseMode::Drain).await;
        assert_eq!(outcome.unsent, 0);
        io_loop.await.unwrap();
        Ok(())
    }).await
}
```

同一资源最多一个 reader；后一个 poller 替换前一个的 waker。`with_unread` 的回调内不能重入资源表或丢弃句柄。
角色用 `Io::new(&ReactorOpener)` 装入 runtime 的描述符适配器；`Io::default()` 仍可存已有流，但打开流或监听的描述符返回
`Unsupported` 并关闭描述符。
`Port` 持有表、不持有流：任务和同步调用方用它，领域记录存 `Handle` 或 `Ref`。
`Drain` 等待写队列清空，`ShutdownWrite` 还要等待对端 EOF；取消这两种关闭 future 后仍继续关闭。
写门默认开启；`set_writable(false)` 后字节仍可入队但读写循环不写出，所有者必须在平滑关闭前重新开启写门，否则队列无法排空。
`written` 从 future 首次 poll 时开始计数，返回此后流实际接受的字节数；新建的下一次等待不会重复报告此前进展。
同步控制返回 `Option<io::Result<T>>`：流已不存在时为 `None`，流不实现控制时为 `Some(Err(Unsupported))`；IO 失败本身不移除流。
需要在解析时回写资源表的调用方使用 `take_unread` / `restore_unread`，避免持有 `with_unread` 的表借用；用法见对应 rustdoc。

## 测试

在仓库根运行：

```sh
just test-lib --no-fail-fast "'-E'" "'package(soma-resource)'"
just test-doc soma-resource
```

单元测试覆盖内存双向流、脚本式短写与失败、读取意图与取消、绝对偏移、同步关闭与 detach、按种类的同步控制、失败保留流、
借用外解析与输入恢复、写进展唤醒与写门、资源载荷汇总。
维护规则见 [AGENTS.md](AGENTS.md)，精确接口契约和示例见各项 rustdoc。
