# soma-version

固定的上游版本字节（上游 `getversion()`）：`-V`、`#{version}`、`TERM_PROGRAM_VERSION`、终端版本回复与进程日志都读它。

## 设计约束

- 版本字节随兼容基线一起改，不跟随 Soma 自己的 crate 版本。
