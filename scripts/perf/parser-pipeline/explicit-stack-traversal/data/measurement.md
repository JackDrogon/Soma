# 栈安全与生命周期测量身份

来源：2026-10-05 栈安全 AFTER 最终报告、同目录 `*-after.log` 和 `*-before-replay.log`。CSV 为日志中心估计及 95% CI 的单位归一化摘录，print 选 plain；其它三种模式统计没有放入 CSV。

- BEFORE 二进制 SHA-256：`b877a77d953f860bafa58b127d052afd849715a8e17736f6faa21da56d735f7d`。
- 栈安全 AFTER 二进制 SHA-256：`e1b0bb48e83153d4ba8f41a21a52b3b0205938f289f1879bd5a4adac68031e6f`。
- BEFORE `source-before.tar` SHA-256：`a111a429280ba08ad16eb8ee788943f1f9d65f98f3b38cc509ff3c19a668c359`；AFTER `source-after.tar`：`8d38fa820dc07fde48cd9f57070a30a414c113a4ce745c7b4b2546cc99e83ff8`。二进制与 tar 未入库，不链接到不存在的快照。
- Linux x86_64、AMD EPYC 7R13、nightly-2026-09-24、LLVM 23.1.1、Criterion 0.8.2、opt3/thin LTO/单 codegen unit。
- CPU 7、SMT sibling 55、schedutil；32 MiB benchmark 线程；30 samples / 1 s warmup / 2 s 目标 measurement / 95% CI；主机 load 约 9–20，不能声称核心独占。
- BEFORE 在同会话重放，不用更早的首次基线替代。每阶段先后测量，不是随机多轮配对；没有收益比值 CI 或符号检验。
- build 消费预先准备的 raw AST，返回列表析构不计时；print/copy 不计源树准备或返回值释放；drop 测 bottom-up 新树唯一最后 Rc 释放，非 clone drop。
- 负载为 `confirm-before { … }` 三档 64 / 512 / 2499，命令数 67 / 515 / 2502。32 MiB 只为让旧递归实现可测，栈安全由独立 2 MiB 子进程证明。
- AFTER 同时包含显式遍历、日志树守卫、缩小复制帧与原子日志检查。不能把合计增益或回退全部归因到其中一项。
