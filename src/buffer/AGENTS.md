# buffer 领域

`paste_store.rs` 保存 `PasteStore` 与 `paste_*`
操作：命名、自动命名、顺序、数量上限及增删改查；`BufferState::add_deferred` 同步提交并返回拥有型 `BufferNotice` 名字，普通路径仍原点同步通知；拥有型
`PasteBuffer` 在 `paste_buffer.rs`，`mod.rs` 只做装配与 re-export。

`paste_buffer.rs` 同时保存 paste buffer 的创建顺序、大小与原始字节名字比较器 `buffer_order` 及同文件测试；
共享排序值和泛型引擎在 `src/kernel/sort.rs`，借用根的查询入口暂留 `src/ui/sort.rs`。

- 保留原始数据字节与名字清理语义；buffer 删除、替换和通知的时机不因结构迁移改变。
- 单元测试与实现同处各自文件末尾。现有根状态和通知依赖留待依赖反转，不扩大领域间依赖。
