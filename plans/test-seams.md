# 清理测试开洞：去掉 `test_support` / `test-support`，改用抽象加依赖注入

2026-11-01 用户裁定（原话见 `crates/AGENTS.md`“crate 与可见性”）：不为测试在生产代码里开洞；需要替换依赖时，在依赖处保留一层合理
抽象（如 trait），生产实现与测试的 fake/stub 都实现它，经依赖注入传入（参照 muduo 的 `SocketsOps`）。完成后继续 C4 W3
（`plans/crates-reorg.md`）。普查在 `_ref/progress/test-seams/evidence/`。

## 1. 现状（2026-11-01 普查）

- 21 个生产 crate 有 `pub mod test_support`（约 9400 行），由 `test-support` feature 打开；各 `Cargo.toml` 提到该 feature 203 次。
- 生产文件里还有 71 个 `test_hooks` 转调模块、约 20 处只在测试构建里存在的 `Probe` 变体与 cfg 孪生、284 处 `from_parts` 伪造 key。
- 被别的 crate 引用的项见 `evidence/external-items.tsv`；生产代码里的 OS 调用见 `evidence/os-calls.tsv`。

## 2. 规则

1. **生产 crate 不导出任何测试专用的东西**：删掉全部 `test-support` feature、`pub mod test_support`、`test_hooks`、测试专用的
   `Probe` 变体与 cfg 孪生。完成判据：没有 crate 再声明 `test-support` feature，残留的 `cfg(feature = "test-support")` 由 rustc
   `unexpected_cfgs`（`-D warnings`）报错。
2. **本 crate 自己的测试夹具**写成私有的 `#[cfg(test)] mod test_fixtures`，只给本 crate 的测试用。
3. **测私有步骤的测试放回定义它的 crate**，在那里直接测；对应的 `test_hooks` 删除。
4. **别的 crate 的测试只经生产公开 API 搭场景**：真实构造函数、真实签发的 key（`insert` 后 `remove` 得过期 key，不伪造）、真实操作
   代替私有 setter。经公开 API 搭不出来的场景，说明测试放错了 crate，搬回定义处。
5. **测试必须替换的依赖经抽象注入**：OS 调用、上行调用、观察点在唯一装配点注入，生产给真实实现，测试给 fake/stub。已有的注入点直接用
   （`Executor` 执行表、`TurnClock::sample`、事件 sink）；新的抽象按波次逐个设计，只在测试确实需要替换的边界上加。
6. **共用的测试代码只放在开发依赖 crate**，不放进生产 crate：不含领域的进程/运行时工具进 `soma-test-harness`；多个 crate 共用、只用
   公开 API 搭场景的夹具放进专门的开发依赖 crate，只被它装配对象之上的 crate 使用（避免同一 crate 在测试里出现两份类型）。

## 3. 波次

按被依赖的 crate 自下而上，每波处理一组生产方：删掉它的导出，同一波里改完所有使用方。每波收口：`just typecheck`、`just lint`、受影响
crate 的单元测试。

| 波 | 生产方 |
|---|---|
| T1 | runtime、slots、kernel、text、time、resource-probe、deadline、platform、tmux-transport、process |
| T2 | language、config、queue、parser |
| T3 | emulator、mux |
| T4 | tty、client、format、events、ui、control |
| T5 | server、command、app；删除最后的 feature |
