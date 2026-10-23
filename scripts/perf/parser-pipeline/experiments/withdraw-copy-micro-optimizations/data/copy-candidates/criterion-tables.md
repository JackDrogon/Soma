# 完整 Criterion 点估计

30 samples、1 s warmup、2 s measurement、95% CI；详细区间和原始 sample JSON 见各目录。

| 目录 / 项目 | p9 | 候选 | 变化 |
| --- | ---: | ---: | ---: |
| cmp-k1 / copy-current/deep2499 | 208.46 µs | 206.25 µs | -1.060% |
| cmp-k1 / copy-current/medium512 | 43.653 µs | 42.857 µs | -1.823% |
| cmp-k1 / copy-current/shallow64 | 6.0853 µs | 6.0985 µs | +0.217% |
| cmp-k1 / copy-real/default-bindings308 | 121.66 µs | 127.85 µs | +5.088% |
| cmp-k1 / copy-real/synthetic10k | 3.1922 ms | 3.3477 ms | +4.871% |
| cmp-k1 / load-real/default-bindings308 | 325.71 µs | 324.12 µs | -0.488% |
| cmp-k1 / load-real/synthetic10k | 8.7862 ms | 8.7669 ms | -0.220% |
| cmp-k1 / CPU55 ticks | 47/5012 | 0.937749% | VALID |
| cmp-k2 / copy-current/deep2499 | 211.31 µs | 203.84 µs | -3.535% |
| cmp-k2 / copy-current/medium512 | 42.861 µs | 43.271 µs | +0.957% |
| cmp-k2 / copy-current/shallow64 | 6.2118 µs | 6.4176 µs | +3.313% |
| cmp-k2 / copy-real/default-bindings308 | 121.40 µs | 121.86 µs | +0.379% |
| cmp-k2 / copy-real/synthetic10k | 3.1784 ms | 3.1819 ms | +0.110% |
| cmp-k2 / load-real/default-bindings308 | 327.03 µs | 325.79 µs | -0.379% |
| cmp-k2 / load-real/synthetic10k | 8.7972 ms | 8.8574 ms | +0.684% |
| cmp-k2 / CPU55 ticks | 41/5207 | 0.787402% | VALID |
| cmp-k2a / copy-current/deep2499 | 212.68 µs | 215.23 µs | +1.199% |
| cmp-k2a / copy-current/medium512 | 43.353 µs | 47.096 µs | +8.634% |
| cmp-k2a / copy-current/shallow64 | 6.0615 µs | 6.2246 µs | +2.691% |
| cmp-k2a / copy-real/default-bindings308 | 122.13 µs | 126.82 µs | +3.840% |
| cmp-k2a / copy-real/synthetic10k | 3.1896 ms | 3.2803 ms | +2.844% |
| cmp-k2a / load-real/default-bindings308 | 325.16 µs | 320.36 µs | -1.476% |
| cmp-k2a / load-real/synthetic10k | 8.7794 ms | 8.6687 ms | -1.261% |
| cmp-k2a / CPU55 ticks | 76/4829 | 1.573825% | VALID |
| cmp-k3 / copy-current/deep2499 | 205.41 µs | 207.44 µs | +0.988% |
| cmp-k3 / copy-current/medium512 | 43.739 µs | 42.921 µs | -1.870% |
| cmp-k3 / copy-current/shallow64 | 6.2038 µs | 6.1543 µs | -0.798% |
| cmp-k3 / copy-real/default-bindings308 | 121.55 µs | 127.67 µs | +5.035% |
| cmp-k3 / copy-real/synthetic10k | 3.1543 ms | 3.4239 ms | +8.547% |
| cmp-k3 / load-real/default-bindings308 | 323.97 µs | 323.26 µs | -0.219% |
| cmp-k3 / load-real/synthetic10k | 8.7414 ms | 8.6999 ms | -0.475% |
| cmp-k3 / CPU55 ticks | 41/5019 | 0.816896% | VALID |
| cmp-k3a / copy-current/deep2499 | 205.34 µs | 204.05 µs | -0.628% |
| cmp-k3a / copy-current/medium512 | 43.113 µs | 43.370 µs | +0.596% |
| cmp-k3a / copy-current/shallow64 | 5.9597 µs | 6.1459 µs | +3.124% |
| cmp-k3a / copy-real/default-bindings308 | 122.13 µs | 124.47 µs | +1.916% |
| cmp-k3a / copy-real/synthetic10k | 3.1783 ms | 3.3065 ms | +4.034% |
| cmp-k3a / load-real/default-bindings308 | 324.05 µs | 325.11 µs | +0.327% |
| cmp-k3a / load-real/synthetic10k | 8.7976 ms | 8.6996 ms | -1.114% |
| cmp-k3a / CPU55 ticks | 15/5200 | 0.288462% | VALID |
