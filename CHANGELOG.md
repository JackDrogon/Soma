# 变更记录

本文件记录 Soma 值得使用者知道的变化。与固定 tmux 基线的用户可见行为差异以 [DIFF.md](DIFF.md)
为准，不在这里重复。

## 未发布

### 性能

#### pane 输出吞吐提升约 22%，server CPU 减少约 20%（2026-11-03）

**对比对象**

| 名称   | 代码                                                                                   | release 二进制 sha256（前 16 位） |
| ------ | -------------------------------------------------------------------------------------- | --------------------------------- |
| 基线   | `9e7c65f95d8f7daec2f3e173db7b63c239fe3d32`（2026-11-02，资源层迁移前）                 | `8b130f84a46972ec`                |
| 修复前 | 父提交 `5cd056cbdd3a5e479264a80fbe8c218f4967f462`（2026-11-03）加未提交的 LIA-609 改动 | `e5934ba68d5add58`                |
| 修复后 | 修复前的代码加本条的两处改动                                                           | `92f6644ee0dccd47`                |

**改了什么**

pane 程序持续输出时，server 每解析一个可打印字节都会让 CPU
等待两次：刚写入的字符马上被一次更宽的读读回，CPU 无法从尚未完成的写入里转发数据（store-to-load
forwarding 失败），只能等写入完成。这两处合计约占 server 周期的
30%。改动只消除这两次回读，行为不变。

- `crates/soma-emulator/src/input/text_assembler.rs` 的 `TextAssembler::print`：
  - 修复前：`cell.character = Utf8Char::from_byte(byte)`，写屏后 `let character = cell.character;`
    从内存读回，再 `self.last.copy_from(&character)`。
  - 修复后：`let character = Utf8Char::from_byte(byte);`
    先算出值，`cell.character = character`，写屏后 `self.last = character`，不再读回。`from_byte`
    本来就把尾部清零，所以直接赋值与 `copy_from` 等价。
- `crates/soma-text/src/utf8/utf8_char.rs` 的 `Utf8Char::copy_from`：
  - 修复前：`let mut copy = *source; copy.bytes[len..].fill(0); *self = copy;`，先整块拷到栈上，变长的
    `fill(0)` 调用 memset，随后整块读回。
  - 修复后：`array::from_fn(|index| if index < len { source.bytes[index] } else { 0 })`
    逐字节选择，不调用
    memset，也不经栈中转；其余字段照原样复制。新增单元测试覆盖满长度、截短后清尾与空字符三种情况。

**结果**

回归检查（`tests/perf/regress-check.py`，A = 基线，B = 修复后，A/B 与 A/A 各 5 对记录）：

| 指标                                 |  基线 | 修复后 |   变化 |
| ------------------------------------ | ----: | -----: | -----: |
| single-pane 吞吐（MB/s）             |  21.9 |   26.9 | +22.9% |
| four-panes 吞吐（MB/s）              |  23.0 |   28.2 | +22.6% |
| single-pane server CPU（秒，16 MiB） | 0.712 |  0.566 | −20.5% |
| four-panes server CPU（秒，16 MiB）  | 0.700 |  0.562 | −19.7% |

同一轮里三个二进制交替各跑 5 次的 server
用户态计数（`tests/perf/profile-cli-roundtrip.sh --mode split
--load throughput`，single-pane 16
MiB）：

| 计数       |       基线 |     修复前 |     修复后 |
| ---------- | ---------: | ---------: | ---------: |
| 用户态周期 | 2.13–2.16G | 2.18–2.25G | 1.65–1.70G |
| 用户态指令 |     5.754G |     5.771G |     5.500G |

修复前的指令只比基线多 0.29%，周期却多约
3%：热点函数的机器码与基线逐条相同，但迁移改变了栈深度和代码位置，
这两次停顿的代价跟着变大。修复后周期比基线少约 22%，指令少约 4.4%。

延迟端点（input、resize、timer，以及慢速 pipe 与 control 场景下另一个 client
的往返）相对基线没有方向一致的回退；慢速 pipe 与 control 场景下另一个 client 的往返时间降低约
8%～16%。

测量条件：同一台 AMD EPYC 7R13（Zen 3）主机，CPU governor `schedutil`，测量期间无构建，用法见
[tests/perf/README.md](tests/perf/README.md)。其他主机、CPU 或 governor 下的幅度可能不同。
