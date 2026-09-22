# 第三方来源与版权声明

本文件记录 Soma 仓库中**由 tmux C 源码机器翻译而来**的 Rust 模块，以及定向运行时迁移新增派生代码和 terminfo 依赖的来源与版权归属。

## 1. 这些文件是什么

`src/*.rs` 与 `src/compat/*.rs` 中共 **155 个**模块不是手写的 Rust 代码，
而是用 C2Rust 对固定 tmux 基线逐个编译单元做 1:1 翻译得到的输出。
每个 `.rs` 文件对应上游的一个 `.c` 编译单元，翻译以保留函数、结构体、控制流、
资源管理方式和指针语义为目标，未作 Rust 化重写；这不是行为等价已验收的声明。

由此产生两点必须讲清楚的事实：

- **它们是派生作品（derived work）。** 上游源文件头部的版权声明与许可条款随翻译
  一并继承，本文件逐一保留。
- **它们不是原版文件。** `src/xmalloc.rs` 不是 Tatu Ylonen 当年那份 `xmalloc.c`，
  `src/compat/getopt_long.rs` 也不是 OpenSSH/OpenBSD 那份 `getopt_long.c`。
  它们是这些文件经 tmux 修改、再经 C2Rust 翻译后的版本。凡是原始声明要求
  “派生版本必须明确标注”的，此处即为该标注。

翻译过程中，C 预处理器会把共享头文件展开进每个编译单元，因此头文件里的
类型定义、宏和内联代码也进入了 Rust 输出。这些头文件本身**不是**独立的翻译单元，
其来源单独记在第 5 节，不计入 155 之内。

`src/lib.rs` 与 `src/main.rs` 整合生成器的模块清单、crate 属性和薄入口，并保留
必要的根工程胶水；它们不是 C 编译单元的翻译实现，不计入这 155 个映射。

`src/libc_bindings.rs` 集中提取这些生成模块中已有的 libc-family 类型、常量和外部声明，
包括 system libc、libm、libresolv 与本地 BSD libc-compatible 接口及公共头定义。
它不是新增 C 翻译单元，不计入 155 项映射。其系统头文件布局来自原 Linux x86_64、
glibc 2.43 转换环境；未从第三方 Rust `libc` crate 复制或替换定义。原模块的来源映射、
版权和许可记录继续保留；此聚合不将系统头文件声明统一归入 tmux 的许可，也不替 Soma
选择整体许可证。

`src/process_spawn.rs` 是手工提取的派生模块，不是新的 C2Rust 翻译单元，也不计入 155 项映射。
它提取固定基线中 `cmd-pipe-pane.c` 的 `/bin/sh -c` 子进程建立逻辑、`job.c` 的子进程建立逻辑，
以及 `environ.c` 的环境导出规则；shell argv0 名称选择复用提取自 `tmux.c` 的共享函数，
信号处置复位策略复用 `src/proc.rs` 中提取自 `proc.c` 的实现。原有调用顺序和正常路径语义
保持，已授权的环境准备 OOM 差异见 `DIFF.md`。对应来源的版权行是
`Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>`（`cmd-pipe-pane.c`）和
`Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>`（`job.c`、`environ.c`）、
`Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>`（`tmux.c`）及
`Copyright (c) 2015 Nicholas Marriott <nicholas.marriott@gmail.com>`（`proc.c`），
逐字取自第 2 节固定 commit 的文件头部；许可正文均为已在 4.1 节保留的 ISC-TMUX-A 文本，
此处只作引用，不重复抄录，也不改写任何措辞。原模块 `src/cmd_pipe_pane.rs` 与 `src/proc.rs`
在 TSV 中的来源映射、分组与计数保持不变。

`src/process_spawn_pane.rs` 同样是手工提取的派生模块，不计入 155 项映射。其 pane 子进程
termios、FD 与 exec 顺序取自固定基线 `spawn.c`，复用上述共享准备和信号策略。
`spawn.c` 的版权行为 `Copyright (c) 2019 Nicholas Marriott <nicholas.marriott@gmail.com>`，
许可正文为 4.1 节的 ISC-TMUX-A；原 `src/spawn.rs` 的 TSV 映射保持不变。

`src/terminal/tty_driver.rs` 是从固定基线 `tty.c` 的终端读写、恢复顺序与 raw 写重试规则
提取的 Rust-native owner/task 实现，不是新的 C2Rust 翻译单元，也不计入 155 项映射。
文件头保留 `tty.c` 的 `Copyright (c) 2007 Nicholas Marriott` 与 ISC-TMUX-A 全文；
原 `src/terminal/tty.rs` 的 TSV 映射保持不变。

`src/ipc/codec.rs` 的 wire 头长度、最大帧长、FD 标记与 native PeerMessage 编解码派生自
固定基线 `compat/imsg.h` 与 `compat/imsg.c` 的既有字节契约，不是新的 C2Rust 翻译单元，
也不计入 155 项映射。文件头保留 `compat/imsg.h` 的四条版权行与 4.2 节 ISC-TMUX-B 全文。
原 `src/ipc/imsg.rs` 与 `src/ipc/imsg_buffer.rs` 的 C 分配实现已删除，不再占用 TSV 行。

曾改编自固定 libevent `2.1.13-stable` 的 `event.c`、`evmap.c` 的 `src/runtime/reactor.rs`，
以及改编自其 buffered-I/O facade 的 `src/runtime/backend.rs`，均已随旧事件后端删除。
它们从未计入 155 项 C2Rust 映射，也未占用 TSV 行；仓库中已没有需要为其保留的头部声明。
仍然改编自同一 libevent 基线的只有下一段的 `src/runtime/buffer.rs`。

`src/runtime/buffer.rs` 的纯字节存储、pullup/drain 与五种行结束提取语义改编自固定
libevent `2.1.13-stable`（commit `79ddfb460847999b807cba76d04e73891f29c6ee`）的
`buffer.c`。该文件头部及下文 4.7 节逐字保留适用的 Niels Provos / Nick Mathewson
BSD 3-clause 声明。它只覆盖隔离的首个 WP5 byte-storage slice，不包含 token/handle、
C facade、FD I/O、callback、格式化、buffer move、BufferedIo 或生产接线，不计入 tmux 的
155 项 C2Rust 映射，也不表示完整 WP5 或完整 C facade 已完成。

## 2. 固定基线

| 项目 | 取值 |
| --- | --- |
| tmux 上游 | <https://github.com/tmux/tmux> |
| tmux commit | `e880cf63e0a9fe095d7c5d313761520fb1a8653c`（`next-3.9`） |
| C2Rust | <https://github.com/immunant/c2rust> |
| C2Rust commit | `627cc9f96f8c8b1754acca77c43024497bd36e5a` |
| C2Rust 本地补丁 | DFExpr 环路修复，见 `_ref/progress/tmux-rust-port/evidence/alerts-dfexpr-local-patch.md` |
| 翻译平台 | Linux x86_64 |

DFExpr 补丁只修翻译器自身的一处缺陷，不改变被翻译源码的归属。

## 3. 逐文件映射

完整映射见 `third_party/tmux-sources.tsv`，共 155 行数据（外加一行表头）。字段为：

| 列 | 含义 |
| --- | --- |
| `rust_module` | 本仓库中的 Rust 文件路径 |
| `c_source` | 对应的上游 C 文件路径，相对 tmux 源码树根目录 |
| `notice_group` | 适用的声明分组，对应第 4 节的小节标题 |
| `copyright_holders` | 该文件头部的逐条版权/作者行，多条以 `;` 分隔 |

路径映射规则：`src/` + C 相对路径，`-` 换成 `_`，`.c` 换成 `.rs`，`compat/` 子目录保留。
例：`cmd-list-keys.c` → `src/cmd_list_keys.rs`，`compat/imsg-buffer.c` → `src/compat/imsg_buffer.rs`。

分组计数：

| 分组 | 文件数 |
| --- | --- |
| ISC-TMUX-A | 145 |
| ISC-TMUX-B | 5 |
| BSD-3-REGENTS | 2 |
| YLONEN-1995 | 1 |
| OPENSSH-GETOPT-LONG | 1 |
| BISON-SKELETON | 1 |
| 合计 | 155 |

许可正文按分组集中列在第 4 节，避免重复 152 遍相同文本；
每个文件各自的作者行和年份仍逐条保留在 TSV 里，未作合并或归一化。

## 4. 声明分组正文

以下英文正文逐字取自对应上游 C 文件头部，未作改动。
同组内各文件的换行位置可能不同，但措辞一致；跨组的措辞差异是真实差异，不得抹平。

### 4.1 ISC-TMUX-A

适用于 145 个文件。各文件的版权行见 TSV `copyright_holders` 列，正文如下：

```
Permission to use, copy, modify, and distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

注意 `LOSS OF MIND, USE, DATA OR PROFITS` 一句：这是 tmux 自有的措辞，
与标准 ISC 文本不同，保持原样。

### 4.2 ISC-TMUX-B

适用于 5 个文件：`src/events.rs`、`src/events_payload.rs`、`src/monitor.rs`、
`src/compat/recallocarray.rs`、`src/compat/strtonum.rs`。
另适用于第 1 节所述 `src/ipc/codec.rs`（固定基线 `compat/imsg.h`/`compat/imsg.c` 的 native 派生）。

与 4.1 的区别只在免责段用的是 `LOSS OF USE, DATA OR PROFITS`：

```
Permission to use, copy, modify, and distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

`compat/strtonum.c` 在版权行下另有一行 `All rights reserved.`，已并入 TSV 的
`copyright_holders` 列。

`compat/imsg.c` 与 `compat/imsg-buffer.c` 的头部只列出两位版权人
（Claudio Jeker、Henning Brauer）；同一组件的头文件 `compat/imsg.h` 还列出
Pierre-Yves Ritschard 和 Reyk Floeter，见第 5 节。

### 4.3 BSD-3-REGENTS

适用于 `src/compat/vis.rs`（来自 `compat/vis.c`）与 `src/compat/unvis.rs`
（来自 `compat/unvis.c`）。原文以 `/*-` 开头：

```
Copyright (c) 1989, 1993
	The Regents of the University of California.  All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.
3. Neither the name of the University nor the names of its contributors
   may be used to endorse or promote products derived from this software
   without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE REGENTS AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE REGENTS OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
```

### 4.4 YLONEN-1995

适用于 `src/xmalloc.rs`（来自 `xmalloc.c`）。原文：

```
Author: Tatu Ylonen <ylo@cs.hut.fi>
Copyright (c) 1995 Tatu Ylonen <ylo@cs.hut.fi>, Espoo, Finland
                   All rights reserved
Versions of malloc and friends that check their results, and never return
failure (they call fatalx if they encounter an error).

As far as I am concerned, the code I have written for this software
can be used freely for any purpose.  Any derived versions of this
software must be clearly marked as such, and if the derived work is
incompatible with the protocol description in the RFC file, it must be
called by a name other than "ssh" or "Secure Shell".
```

按上述“派生版本必须明确标注”的要求作出标注：`src/xmalloc.rs` 是派生作品，
由 tmux 修改过的 `xmalloc.c` 经 C2Rust 翻译得到，不是 ssh / Secure Shell 的组成部分，
也不以 `ssh` 或 `Secure Shell` 命名。同一声明也覆盖被展开进翻译输出的 `xmalloc.h`
（见 5.1）。

### 4.5 OPENSSH-GETOPT-LONG

适用于 `src/compat/getopt_long.rs`（来自 `compat/getopt_long.c`）。
该文件来源明确记在其头部：

```
This file is obtained from OpenSSH:
  Repository: https://github.com/openssh/openssh-portable
  Commit: b5b405fee7f3e79d44e2d2971a4b6b4cc53f112e
  File: /openbsd-compat/getopt_long.c
```

文件中另记有 `/* OPENBSD ORIGINAL: lib/libc/stdlib/getopt_long.c */`。
文件同时带有两份声明。第一份（Todd C. Miller，ISC 风格并附 DARPA 资助说明）：

```
Copyright (c) 2002 Todd C. Miller <Todd.Miller@courtesan.com>

Permission to use, copy, modify, and distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

Sponsored in part by the Defense Advanced Research Projects
Agency (DARPA) and Air Force Research Laboratory, Air Force
Materiel Command, USAF, under agreement number F39502-99-1-0512.
```

第二份（NetBSD Foundation，两条款 BSD；原文以 `/*-` 开头）：

```
Copyright (c) 2000 The NetBSD Foundation, Inc.
All rights reserved.

This code is derived from software contributed to The NetBSD Foundation
by Dieter Baron and Thomas Klausner.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE NETBSD FOUNDATION, INC. AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE FOUNDATION OR CONTRIBUTORS
BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.
```

该文件正文中还嵌有一段从 OpenSSH `getopt.h` 抄来的宏定义及其独立声明，
见 5.3。

### 4.6 BISON-SKELETON

适用于 `src/cmd_parse.rs`。这个模块的来源需要分两层看：

- 被翻译的 `cmd-parse.c` 是 **GNU Bison 3.8.2 生成的产物**，其中包含 Bison 的
  `yacc.c` C LALR(1) parser skeleton。
- 生成它的语法文件是 tmux 的 `cmd-parse.y`，由 Nicholas Marriott 编写，
  采用 4.1 的 ISC 声明（见 5.1）。

Bison skeleton 部分带 FSF GPLv3+ 声明与配套的特殊例外条款，两者必须一并保留：

```
A Bison parser, made by GNU Bison 3.8.2.

Bison implementation for Yacc-like parsers in C

Copyright (C) 1984, 1989-1990, 2000-2015, 2018-2021 Free Software Foundation,
Inc.

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
GNU General Public License for more details.

You should have received a copy of the GNU General Public License
along with this program.  If not, see <https://www.gnu.org/licenses/>.
```

```
As a special exception, you may create a larger work that contains
part or all of the Bison parser skeleton and distribute that work
under terms of your choice, so long as that work isn't itself a
parser generator using the skeleton or a modified version thereof
as a parser skeleton.  Alternatively, if you modify or redistribute
the parser skeleton itself, you may (at your option) remove this
special exception, which will cause the skeleton and the resulting
Bison output files to be licensed under the GNU General Public
License without this special exception.

This special exception was added by the Free Software Foundation in
version 2.2 of Bison.
```

```
C LALR(1) parser skeleton written by Richard Stallman, by
simplifying the original so-called "semantic" parser.
```

GPLv3 全文见 <https://www.gnu.org/licenses/gpl-3.0.txt>；本仓库未随附副本。

### 4.7 LIBEVENT-BUFFER-BSD-3

适用于从固定 libevent `2.1.13-stable` 的 `buffer.c` 改编而来的
`src/runtime/buffer.rs`。上游文件头部原文如下：

```
Copyright (c) 2002-2007 Niels Provos <provos@citi.umich.edu>
Copyright (c) 2007-2012 Niels Provos and Nick Mathewson

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.
3. The name of the author may not be used to endorse or promote products
   derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## 5. 共享头文件来源

以下头文件不是独立的翻译单元，但 C 预处理器会把它们展开进翻译输出，
因此其中的宏、类型定义和内联代码已进入 `src/` 下的 Rust 文件。
它们各自带有自己的作者与声明，单独记录如下。

157 个单元的实际包含关系：142 个直接 `#include "tmux.h"`，16 个直接
`#include "compat.h"`，2 个直接 `#include "imsg.h"`。`tmux.h` 进一步包含
`compat.h`、`tmux-protocol.h`、`xmalloc.h`；`compat.h` 在相应条件下包含
`compat/queue.h`、`compat/tree.h`、`compat/bitstring.h`、`compat/vis.h`、
`compat/imsg.h`。

### 5.1 采用 ISC 声明的头文件与语法文件

| 文件 | 版权行 | 正文 |
| --- | --- | --- |
| `tmux.h` | `Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>` | 同 4.1 |
| `compat.h` | `Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>` | 同 4.1 |
| `tmux-protocol.h` | `Copyright (c) 2021 Nicholas Marriott <nicholas.marriott@gmail.com>` | 同 4.1 |
| `cmd-parse.y` | `Copyright (c) 2019 Nicholas Marriott <nicholas.marriott@gmail.com>` | 同 4.1 |
| `compat/imsg.h` | 见下 | 同 4.2 |

`compat/imsg.h` 的版权行共四条，逐字保留：

```
Copyright (c) 2023 Claudio Jeker <claudio@openbsd.org>
Copyright (c) 2006, 2007 Pierre-Yves Ritschard <pyr@openbsd.org>
Copyright (c) 2006, 2007, 2008 Reyk Floeter <reyk@openbsd.org>
Copyright (c) 2003, 2004 Henning Brauer <henning@openbsd.org>
```

`xmalloc.h` 采用 4.4 的 Ylonen 声明，版权块比 `xmalloc.c` 多两行：

```
Author: Tatu Ylonen <ylo@cs.hut.fi>
Copyright (c) 1995 Tatu Ylonen <ylo@cs.hut.fi>, Espoo, Finland
                   All rights reserved
Created: Mon Mar 20 22:09:17 1995 ylo
```

其免责措辞与 `xmalloc.c` 的区别仅在 `they call fatal` 对 `they call fatalx`，
其余条款相同，同样带“派生版本必须明确标注”和 ssh / Secure Shell 命名限制。

### 5.2 采用 BSD 声明的头文件

| 文件 | 版权行 | 正文 |
| --- | --- | --- |
| `compat/queue.h` | `Copyright (c) 1991, 1993` / `The Regents of the University of California.  All rights reserved.` | 同 4.3（三条款） |
| `compat/bitstring.h` | `Copyright (c) 1989, 1993` / `The Regents of the University of California.  All rights reserved.` | 同 4.3（三条款） |
| `compat/vis.h` | `Copyright (c) 1990 The Regents of the University of California.` / `All rights reserved.` | 同 4.3（三条款） |

`compat/bitstring.h` 在版权行后另有一句归属说明，需保留：

```
This code is derived from software contributed to Berkeley by
Paul Vixie.
```

三个文件结尾各带一行 Berkeley 版本标记（`@(#)queue.h 8.5 (Berkeley) 8/20/94`、
`@(#)bitstring.h 8.1 (Berkeley) 7/19/93`、`@(#)vis.h 5.9 (Berkeley) 4/3/91`），
原样存于上游文件中。

`compat/tree.h` 用的是 Niels Provos 的两条款 BSD，与上面三个不同：

```
Copyright 2002 Niels Provos <provos@citi.umich.edu>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### 5.3 内联进 `compat/getopt_long.c` 的 OpenSSH `getopt.h` 宏

tmux 没有单独的 `compat/getopt.h`。`no_argument` / `required_argument` /
`optional_argument` 三个宏常量是直接抄进 `compat/getopt_long.c` 的，
并在原处附带了完整来源与声明：

```
The following macro constants are taken from getopt.h of OpenSSH:
  Repository: https://github.com/openssh/openssh-portable
  Commit: b5b405fee7f3e79d44e2d2971a4b6b4cc53f112e
  File: /openbsd-compat/getopt.h

---- BEGIN - Copyright notice and license of getopt.h ----
Copyright (c) 2000 The NetBSD Foundation, Inc.
All rights reserved.

This code is derived from software contributed to The NetBSD Foundation
by Dieter Baron and Thomas Klausner.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE NETBSD FOUNDATION, INC. AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE FOUNDATION OR CONTRIBUTORS
BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.
---- END ----
```

## 6. 范围与保留事项

- 本文件只做**来源与声明的如实记录**，不对上述条款作解释，也不给出任何法律结论。
- Soma 自身的许可证**尚未选定**。不要把本文件读成“全部代码统一采用某个许可证”，
  各文件的条款如上所述互不相同，其中 4.6 的 Bison skeleton 部分与其余部分性质不同。
- 上游随发行版附带的 `README`、`COPYING` 等文件不在本次记录范围内；
  参考检出位于 `_ref/code/tmux/`，按只读对待。
- 后续如果新增、删除或重新生成翻译单元，`third_party/tmux-sources.tsv` 与本文件的
  分组计数必须同步更新。

## 7. Rust terminfo 适配与 ncurses 来源

`src/terminfo.rs` 的搜索和 setup 错误策略参考 ncurses `6.6` 的
`ncurses/tinfo/db_iterator.c`、`read_entry.c`、`lib_setup.c`，inline 名称的字节匹配
派生自同目录的 `name_match.c`；
`src/terminfo/tparm.rs` 定向移植同版本 `lib_tparm.c` 中的参数分析、格式解析和解释规则，
固定栈大小来自 `ncurses/term.priv.h`。这些是手写的派生模块，不是新增的 tmux C2Rust
翻译单元，不计入上述 155 项映射；不编译、链接或调用原 ncurses C 实现。

来源归档：<https://invisible-island.net/archives/ncurses/ncurses-6.6.tar.gz>，
SHA-256 `355b4cbbed880b0381a04c46617b7656e362585d52e9cf84a67e2009b749ff11`。
`db_iterator.c` 的版权行为 `Copyright 2018-2024,2025 Thomas E. Dickey` 和
`Copyright 2006-2016,2017 Free Software Foundation, Inc.`；另三个文件为
`Copyright 2018-2024,2025 Thomas E. Dickey` 和
`Copyright 1998-2016,2017 Free Software Foundation, Inc.`。`name_match.c` 则为
`Copyright 2020-2024,2025 Thomas E. Dickey` 和
`Copyright 1998-2013,2016 Free Software Foundation, Inc.`。适用许可正文为：

```text
Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, distribute with modifications, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included
in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE ABOVE COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR
THE USE OR OTHER DEALINGS IN THE SOFTWARE.

Except as contained in this notice, the name(s) of the above copyright
holders shall not be used in advertising or otherwise to promote the
sale, use or other dealings in this Software without prior written
authorization.
```

### rustix 1.1.5

Cargo 依赖 <https://crates.io/crates/rustix/1.1.5> 仅启用基础 `std`、`net`、`net` 在固定
Linux backend 编译所需的 `time`，以及保持现有 libc fault-injection 边界可观察的
`use-libc` feature，用于 Unix
socket 的 typed `sendmsg`/`recvmsg` ancillary API；没有 fork、vendoring 或源码修改。
发布包的许可证表达式为
`Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`，完整许可文本与源码 provenance
见 <https://github.com/bytecodealliance/rustix/tree/v1.1.5>。本记录不替 Soma 选择许可证。

### nix 0.31.3

Cargo 依赖 <https://crates.io/crates/nix/0.31.3> 仅启用 `fs`、`ioctl` 与 `term`，用于 typed
`Termios` 快照、`tcgetattr`/`tcsetattr`、winsize ioctl 和描述符阻塞模式切换；process child
trampoline 另通过该依赖公开重导出的 `libc::execve` 执行父侧已准备好的 argv/envp。没有启用
process/socket backend，没有 vendoring 或源码修改，也没有复制 nix/libc 实现。发布包许可证表达式
为 `MIT`，源码与许可文本见 <https://github.com/nix-rust/nix/tree/v0.31.3>。本记录不替 Soma 选择许可证。

### terminfokit 0.1.0

Cargo 依赖 <https://crates.io/crates/terminfokit/0.1.0> 用于 compiled terminfo 解码与
能力元数据，关闭 default features；没有 vendoring 或修改该 crate。其 SPDX 表达式为
`(MIT OR Apache-2.0) AND X11`，不能省略 ncurses 元数据的附加通知。下面保留发布包
`LICENSE-MIT` 的许可路径；这不替 Soma 本身选择许可证：

```text
MIT License

Copyright (c) 2026 Yasunobu Sakashita

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

发布包 `LICENSE-NCURSES` 的附加通知逐字保留如下：

```text
ncurses capability vocabulary attribution

The capability names and ordering in capabilities.tsv were derived from
ncurses 6.6 include/Caps. The relevant ncurses source is copyright
2018-2024,2025 Thomas E. Dickey and copyright 1998-2016,2017 the Free Software
Foundation, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, distribute with modifications,
sublicense, and/or sell copies of the Software, and to permit persons to whom
the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
ABOVE COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

Except as contained in this notice, the names of the above copyright holders
shall not be used in advertising or otherwise to promote the sale, use or other
dealings in this Software without prior written authorization.

The authoritative ncurses licensing page is:
https://invisible-island.net/ncurses/ncurses-license.html
```
