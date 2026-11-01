# tmux 传输外提为独立 crate

2026-10-22 lead 起草；用户授权“crate拆解工作继续推进吧”，并要求“尽量少写 python 来字符串匹配扫描代码做 checker”。
承接 [runtime 外提设计](runtime-extraction-design.md) §8。

## 1. 目标与边界

- 终态：`src/tmux_transport/`（`soma-tmux-transport`）搬到 `crates/soma-tmux-transport/`，与 `soma-tmux-ipc`、`soma-runtime`、`soma-slots`
  并列；它只依赖外部库与这三个独立 crate，不依赖任何上下文 crate。测试在它自己的 crate 里跑。
- 边界靠 Cargo 依赖保证：独立 crate 写不出 `use soma_kernel` 之类的路径，越界直接编译失败。**不新增词法扫描规则**；
  `tests/source/check.py` 只改已有的依赖数据表。
- 不改用户可见行为：日志文本与先后、fatal 文案、socket 权限、错误输出都保持现状。

## 2. 现状（2026-10-22 取证）

transport 对上下文的全部依赖：

| 依赖 | 位置 | 用途 |
|---|---|---|
| kernel `ClientKey` | `peers.rs` `PeerTarget::ServerClient(ClientKey)`、`peer_client()` | 分派目标：client 角色的分派器，或 server 侧某个 client |
| kernel `ClientFlags`、`Result`/`ServerError` | `listener.rs` `create_listener(path, flags)` | 只用 `DEFAULT_SOCKET` 选 umask；失败包成 `ServerError::SocketCreate { path }` |
| platform `set_blocking` | `listener.rs` | listener 设非阻塞 |
| platform `fatal!` | `peers.rs` `add_peer_fd`、`add_peer` 共 4 处 | 设非阻塞、注册 Tokio stream、注册与借出资源根失败即退出 |
| platform `log_debug!` | `peers.rs` 3 处、`peer_sender.rs` 1 处 | C `proc.c` 的 debug 日志（add/remove peer、bad version、sending message） |

测试另依赖 app：`peers.rs` 的 `fused_peer_tests` 用真实 `RoleDriver` 服务 peer（driver 编排）；`tests::peer_contracts`、`tests::outbox`
只拿 `run_role`/`RoleDriver` 当运行环境与 `Peers` 的容器，不跑回合；`listener.rs` 测试用 `app::test_support::new_run_root`。
transport 外的 `Peers` 使用点：app driver 8、connection 5、client lifecycle 3、server client_lifecycle 2；`PeerTarget`：app driver、
client lifecycle、app client role。

## 3. 决定

### 3.1 transport 不保存分派目标；帧交给持有 peer 的一方

transport 删除 `PeerTarget`、`Peer::dispatch` 与 `begin_peer_dispatch`/`finish_peer_dispatch`/`peer_client`；`add_peer`/`add_peer_fd`
不再收目标。帧该交给谁，由已经持有该 peer `PeerSender` 的一方决定，这是唯一事实源：

- client 角色：`ClientRole` 持有它与 server 的 peer（driver 比较 `CoreState::installed_client_role()` 的 `peer_id()`；core 不是端点，签名里不出现传输类型）；
- server：每个 `Client` 持有自己的 peer（`ClientRegistry::client_with_peer(id)`，谓词即原 lost 检查用的 `client.peer_id() == Some(id)`）；
- 两者都不持有：client 已丢失，driver 删除该 peer（原 `remove_if_client_lost` 的语义）。

driver 现场查出 `PeerHolder { ClientRole, ServerClient(ClientKey) }`（driver 私有，强类型）再派发；对应上游 `proc_add_peer()` 交给每个 peer
的 dispatch 回调与参数。被否决的方案：`Peers<T>` 泛型（只有一个具体类型，没有可提炼的共性，泛型没有价值）、`PeerTarget` 下沉 kernel
（为一个类型剥离而剥离）、app 另建 `PeerId → 目标` 映射（与持有者重复，peer 生命周期出现两个事实源）。原“分派期间目标被取走”的
重入保护随之删除：派发路径（`client_dispatch`、`connection::dispatch`）不回到 driver 的服务与退役步骤，重入在结构上不存在。

`Peers::add_peer` 只接受已注册到 Tokio 的 stream：注册 stream 根无需分类、必然成功，借回新根也必然成功，二者是不变量（`expect`），
`add_peer` 因而不返回错误；只有 `add_peer_fd` 的设非阻塞与注册 reactor 两步会失败（§3.3）。

### 3.2 listener 只管 socket

`create_listener(path, access: SocketAccess) -> io::Result<UnixListener>`，`SocketAccess { Owner, OwnerAndGroup }` 在 transport 里映射到
C `server_create_socket` 的两个 umask（`0o177`、`0o117`）——权限位跟 socket 创建放一起；“默认 socket 给组权限”是 server 策略，
留在调用方。非阻塞用 std `UnixListener::set_nonblocking`。`ServerError::SocketCreate { path, source }` 的包装移到
`app/role/server.rs` 的一个本地函数，三个调用点共用。

### 3.3 fatal 交给调用方

`add_peer_fd` 返回 `Result<PeerSender, AddPeerError>`，`AddPeerError::{Nonblocking(io::Error), Register(io::Error)}`；`step()` 给出原
fatal 文案（`set peer nonblocking`、`register peer stream`）。唯一生产调用方 app client 角色照原文案 `fatal!`。库不替进程决定退出，
文案与先后不变。原 `register peer root`、`borrow peer root` 两处 fatal 是不可达路径（§3.1），改为带不变量说明的 `expect`。

### 3.4 debug 日志走 `log` facade

transport 的 4 处改用 `log::debug!`（`log` 0.4 已在 lockfile 里，作为直接依赖加入）。platform 的 logger 加一个 `log::Log` 实现：
`enabled` 看 `log_enabled()`，`log` 用 `LogMessage::format(record.args())` 后 `log_write(b"", …)`——与 `log_debug!` 写出的字节相同，
同一把锁，先后不变。`log_open` 时安装一次（`log::set_logger` 只成功一次，重复安装的失败即“已安装”）。日志状态本来就是进程级的
（C `log.c`），facade 不新增全局状态。没安装时（单元测试未开日志）`log::debug!` 什么都不做，等同日志关闭。

### 3.5 测试归属

- `fused_peer_tests`（真实 driver 服务 fused peer：分派顺序、peer 结束、分派中删除自身、kill、shutdown、accept 时取凭证）测的是
  driver 编排，搬到 `crates/soma-app/src/driver.rs` 的 `mod tests`。
- `peer_contracts`、`outbox` 测的是 transport 自己的步骤，留在 transport，改用 `runtime::test_support::run_local` 与自持的
  `Peers` + `IoResources`；不再起 driver，因此也不需要隔离子进程（隔离原因是 driver 安装信号处理）。
- listener 测试的产物目录在测试模块内用 `runtime::test_support::repo_root()` 拼 `_ref/tmp/<case>-<pid>`（同 app 版）。
- 外部测试需要的接缝只放 transport 的 `test_support`（`test-support` feature，同 runtime；`soma-unit` 与 parser bench 在 dev 依赖里打开）：
  `closed_sender`、`received_message`（由部件构造“收到的帧”）、`send_raw`（绕过消息目录发任意类型帧）。被搬走的 driver 测试读 peer 的资源根
  改用公开只读访问器 `Peer::resource()`；发帧用 client 持有的 sender（与 peer 自存的是同一能力的克隆）。

### 3.6 门禁数据（不加规则）

`check.py`：`soma-tmux-transport` 进 `STANDALONE_PACKAGES`（使用方 client、server、connection、app）与 `STANDALONE_DEPS`
（`soma-runtime`、`soma-tmux-ipc`、`soma-slots`、`log`、`rustix`、`tokio`）；`ALLOWED_DEPS` 删 `tmux_transport` 上下文及各上下文对它的边；
上下文 crate 根写 `use soma_tmux_transport as tmux_transport;`，`layer-deps` 按 runtime 先例把该根路径记为独立包边。
`ipc_boundary.py` 识别传输类型的定义位置从 soma-unit 的 `tmux_transport` 模块改为外部 crate `soma_tmux_transport`（同 `soma_tmux_ipc`）。

## 4. 阶段

| 阶段 | 内容 | 退出条件 |
|---|---|---|
| X1 原地解耦 | §3.1–§3.5，代码仍在 `src/tmux_transport/` | transport 的 `Cargo.toml` 不再有 `soma-kernel`、`soma-platform`；`ALLOWED_DEPS["tmux_transport"] = {"runtime"}`；quick verify PASS |
| X2 物理外提 | 搬到 `crates/soma-tmux-transport/`，crate 内 `crate::tmux_transport::` 改 `crate::`，测试在本 crate；§3.6 数据；文档 | `just verify --full` PASS，probe 等于基线，测试总数不变（只在二进制之间移动） |

## 5. 不变量

- 日志字节与先后、fatal 文案、socket 模式位与 umask 还原、错误输出不变。
- peer 生命周期（移除、kill、退役、版本检查）语义不变，只换载荷类型。

## 6. 验收

X1、X2 各跑一次门禁；X2 末 `just verify --full`（分段）+ probe 基线对比 + 测试清单数量对比；改动测试的变异红绿存证据。

## 7. 风险

- `log` facade 与现有 logger 双路径：只有 transport 用 facade，其余仍用宏；两条路径进同一个 `log_write`，不会乱序。
- 持有者查询在 server 侧按 client 存储线性查找（每帧、每次服务与退役各一次），client 数通常很少；若成为热点，再为 `ClientRegistry`
  加按 peer 的索引（届时索引由 registry 自己维护，仍是单一事实源）。
- transport 进 `crates/` 后受 `doc-examples` 约束（名单只减不增），公开项补可运行示例。
