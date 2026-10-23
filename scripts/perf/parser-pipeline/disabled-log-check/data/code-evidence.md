# 日志关闭检查：代码证据与测量边界

证据身份：提交 `9cbc40c2f0e8f5a4bef81155d1fe09f925832545`，`perf(log): avoid mutex acquisition for disabled-log checks`，2026-10-06 21:42 +0800。整理时只读 git show 和当前 src/app/log.rs。

变换摘录（参考文本，不编译）：

```rust
// Before
lock_logger().file.is_some()

// After
static LOG_FILE_OPEN: AtomicBool = AtomicBool::new(false);
LOG_FILE_OPEN.load(Ordering::Relaxed)
```

log_open 成功时、log_close 时均在 LOGGER 锁内更新镜像标志和 file 状态；失败打开不发布 true。log_write 仍锁内检查 file，原子标志不用于发布 File 或绕过写入互斥锁。

实测（代码比对）：热检查从互斥锁获取变成原子读。并未保存独立的 A/B 计时、锁调用次数或指令计数，不报告单项加速百分比。

栈安全 AFTER 同时缩小复制帧并改日志开关，结果不能拆成原子开关净收益。更早正式纯解析结果包含 logger 锁；隔离 Criterion 原型固定 false；后续正式运行是原子检查。三个配置必须分开。

原工作记录记录采样时发现锁/解锁；原始 perf 文件已清理，现仅为采样摘要支持的推断。关闭日志的宏参数原本就短路，不能把本改动说成首次避免参数求值。宏外整树访问守卫是另一项改动。
