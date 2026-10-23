# C 字符串类型清理计划

2026-10-22 立项。用户原话：“CStr这种东西现在能完全清理掉吗”“为啥啊，你可以临时用一下或者模拟用一下，safe rust导出是这个有点扯点了”
“你开始处理，处理完CStr后继续处理runtime拆解，都按照最优方案拆解，拆解完之后进行实现”。进度与证据：
[`_ref/progress/cstr-removal/`](../_ref/progress/cstr-removal/README.md)。

## 1. 目标

`CStr`、`CString`、`c"…"` 字面量和 `c_char` 是 C2Rust 翻译遗留的表示：C 的 `const char *` 被逐个译成了 C 字符串类型。
决定 D2（[Rust 惯用化计划](rust-idiom-migration.md) 决定表）早已定下内存中用 `Vec<u8>`/`BString`/`&[u8]`，惯用化只清了结构体字段，
静态表、常量、参数和返回值没有清。

终态：

- safe Rust 的任何接口（函数签名、结构体字段、常量、静态表、trait、`impl From`）都不出现这四种记号；
- NUL 结尾只是系统调用那一刻的需要，只在三个 OS 边界里作为私有表示存在：
  - `src/process/` 的 exec 镜像（fork 前准备好的 argv/envp/路径，fork 后不能分配，所以必须预先带 NUL），落在 `exec_string.rs`；
  - `src/platform/query.rs` 的 NSS 查询（`getpwnam_r` 等）；
  - `src/platform/system.rs` 的 `system(3)`（lock 命令；实施中发现，原计划漏列）。
  三处都不在 `pub` 项里出现这些类型，对外只收 `&[u8]`；
- 新源码规则 `c-strings` 把上面两条变成门禁（白名单只有这三个文件；白名单文件里任何带可见性修饰的接口——含
  `pub(crate)`/`pub(super)`、多行签名、公开类型的载荷与字段、`impl` 头——都不得出现这些记号）。

用户可见行为不变：不改输出、错误、退出码、线上字节。

## 2. 现状（`script/census.py`，2026-10-22）

生产代码 1666 处（字面量 1428、`CStr` 157、`CString` 68、`c_char` 13），测试 1485 处；需要判断的类型/方法行生产约 430、测试约 450，
其余是字面量行。集中在 language（命令目录）、tty（termcap 表、features）、config（默认按键绑定）、command、ui。
逐文件数据：`evidence/census-before.txt`、`evidence/effort-before.txt`。

## 3. 规则（每处改写只按这些规则判断）

| # | 场合 | 改成 |
|---|---|---|
| G1 | 编译期文本：`const`/`static`、静态表的字段、返回 `&'static CStr` 的函数 | `&'static str`，字面量 `c"x"` → `"x"`；含非 UTF-8 字节的编译期常量（只在测试里有）用 `&'static [u8]`/`b"x"` |
| G2 | 拥有型运行时值（`CString` 的变量、字段、返回值） | `BString`；`Option<CString>` → `Option<BString>`；只为断言“无 NUL”而写的 `CString::new(..).expect(..)` 删掉 |
| G3 | 借用参数 | `&[u8]`；参数只在本卡内、且所有调用方都传编译期文本时可用 `&str`。跨卡接口一律按 §4 |
| G4 | C 的“遇 NUL 截断”语义（`CStr::from_bytes_until_nul`、`build_c_string`、注释写着 “cut at its first NUL” 的构造） | 在原地显式保留：`crate::text::c_string_bytes(bytes)`（从 `platform::bytes` 移到 `text`，同一事实源）。std-only 的 `soma-tmux-ipc` 不能依赖 text，按架构边界就地写 |
| G5 | 被转换值上的 `.to_bytes()`、`CStr::to_bytes` | `str` 上改 `.as_bytes()`/`str::as_bytes`，字节上删掉 |
| G6 | 测试 | 跟随新接口改写；断言不变、强度不降；`CString::new(b"raw-\xff")` 之类夹具改字节切片；测试私有辅助函数一并改 |
| G7 | OS 边界 | 只在 §1 的三处，作为私有表示；对外接口收 `&[u8]`，NUL 截断在边界内部统一做 |
| G8 | fork 后的子进程代码 | 不分配：传给 rustix 的短路径用 `&str` 字面量（rustix 用栈缓冲转 C 字符串），其余用 exec 镜像预先准备的 NUL 结尾存储 |

## 4. 跨卡接口（逐项定死，各卡按此改，不另行决定）

| 所在 | 现在 | 改成 |
|---|---|---|
| `text`（新） | `platform::bytes::c_string_bytes` | `src/text/c_string.rs` 的 `pub fn c_string_bytes(message: &[u8]) -> &[u8]`，文本与文档照搬，`text` 根 `pub use`；路径 `crate::text::c_string_bytes` |
| `kernel/colour/colour.rs` | `option_name(self, theme) -> &'static CStr`、表字段 `dark_option`/`light_option` | `&'static str` |
| `kernel/colour/colour.rs` | `impl From<Colour> for CString` | 删除；调用方用已有的 `Display`（`colour.to_string()`） |
| `kernel/sort.rs` | `fn name(self) -> Option<&'static CStr>` | `Option<&'static str>` |
| `platform/bytes.rs` | `build_c_string`、`c_string_bytes` | 都删除；`built_bytes` 行为不变（`build_bytes` 后按 `c_string_bytes` 截断） |
| `platform/defaults.rs` | `PATH_BSHELL`、`PATH_DEFPATH`、`PATH_TMP`、`PATH_TTY: &CStr` | `&str` |
| `platform/get_opt.rs` | `new(args: &'a [&'a CStr], optstring)`、`next_opt -> Option<(u8, Option<&'a CStr>)>` | `args: &'a [&'a [u8]]`；`Option<(u8, Option<&'a [u8]>)>` |
| `platform/log/logger.rs` | `log_argv_bytes(words, prefix: &CStr)` | `prefix: &str` |
| `platform/query.rs` | 名字参数 `&CStr` | `&[u8]`，内部按 G4 截断后再建 C 字符串 |
| `soma-tmux-ipc` | `message::Command::encode(arguments: &[&CStr])` | `arguments: &[&[u8]]`（OS argv 的词，不含 NUL） |
| `process` | `PreparedArgv<'a>::from_words(&[&'a CStr])` | `PreparedArgv`（去掉生命周期参数）`::from_words(words: &[&[u8]])`：自己拥有带 NUL 的副本，每个词按 G4 截断；`child_view(&self) -> ChildArgv<'_>` 不变 |
| `process` | `PreparedShellArgv0::prepare(shell: &CStr, is_login)`、`as_c_str()` | `prepare(shell: &[u8], is_login: bool)`；`as_bytes(&self) -> &[u8]`（不含 NUL）取代 `as_c_str` |
| `process` | `PreparedExec::prepare(argv, envp, prepared_path, shell: &'a CStr)`、`prepare_path_for(program: &CStr, envp)` | `shell: &[u8]`（复制进自有存储）；`program: &[u8]` |
| `process` | `PwdMode::Set(&'a CStr)` | `Set(&'a [u8])` |
| `process` | `execve_prepared` 等 exec 镜像内部 | process 卡自行设计，C 字符串类型只作私有表示（G7） |
| `buffer/paste_buffer.rs` | `sample(&self, utf8) -> CString` | `BString` |
| `client/client.rs` | `default_shell(core) -> CString` | `BString` |
| `language/command_spec.rs` | `CommandSpec { name, description, usage: &'static CStr, alias: Option<&'static CStr> }` | `&'static str` / `Option<&'static str>` |
| `language/argument_parse_spec.rs` | `template: &'static CStr`；`FlagRules::new(template: &CStr)` | `&'static str`；`const fn new(template: &str)` |
| `language/catalogue/usage.rs` | `CMD_*_USAGE: &CStr` | `&str` |
| `language/arg_value.rs` | `impl From<&CStr> for ArgValue` | `impl<T: AsRef<[u8]> + ?Sized> From<&T> for ArgValue` |
| `config/key_bindings` | `DEFAULT_BINDINGS: &[&CStr]` | `&[&str]` |
| `emulator/grid/grid.rs` | `word_at`、`line_text`、`hyperlink_uri -> Option<CString>` | `Option<BString>` |
| `emulator/screen/screen.rs` | `impl From<ScreenMode> for CString` | 删除；调用方用已有的 `Display` |
| `format/format_lookup.rs` | `format_grid_word(..) -> Option<CString>` | `Option<BString>` |
| `format/pane_presentation_access.rs` | trait `PanePresentationAccess::{copy_word, copy_line, copy_hyperlink} -> Option<CString>`；`WINDOW_{BUFFER,CLIENT,TREE}_DEFAULT_FORMAT: &CStr`；`PaneModeSummary.name: Option<&'static CStr>` | `Option<BString>`；`&str`；`Option<&'static str>` |
| `tty/term.rs` | `TermCaps::string(&self, code) -> &CStr`；`identify_capabilities(name: &CStr) -> Result<Vec<CString>>` | `-> &[u8]`；`(name: &[u8]) -> Result<Vec<BString>>` |
| `tty/features.rs` | `tty_get_features(features) -> CString` | `BString` |
| `ui` | `ModeDescriptor::name -> &'static CStr`；`ModeCtx::key_table -> Option<&'static CStr>`；`PromptKind::name -> &'static CStr` | `&'static str`；`Option<&'static str>`；`&'static str` |
| `ui/status` | `PromptSpec { message, input: Option<&'a CStr> }`；`update_prompt(.., message: Option<&CStr>, input: Option<&CStr>)` | `Option<&'a [u8]>`；`Option<&[u8]>` |
| `ui` | `ClientView::commit_title -> Option<CString>`；`WindowTreeItem::target -> Option<CString>` | `Option<BString>` |
| `ui`、`command`、`format` | 各 `*_TEMPLATE`、`*_DEFAULT_*`、`MODE_TREE_PREFIX_FORMAT` 常量 `&CStr` | `&str` |
| `command/interaction/mode/copy` | `CopyArgumentSpec.template: &'static CStr` | `&'static str` |
| `app` | `main` 的 argv `Vec<CString>`/`&[&CStr]`；`client_role` 的 identify 参数 `tty_name`、`term_name: &CStr`、`capabilities: &[&CStr]` | `args_os()` 经 `OsString::into_vec` 得 `Vec<Vec<u8>>`，向下传 `&[&[u8]]`；`&[u8]`、`&[&[u8]]` |

## 5. 实施

一个 flip 波，10 张卡按上下文目录划分文件所有权并行（先例：MAEND、VIS 波）。共享派工书
`_ref/progress/cstr-removal/brief/CS-brief.md`；`soma-unit` 把整棵树编成一个 crate，`just typecheck --keep-going` 能报出所有文件的错误，
各卡只修自己文件里的错误。全部完成后 lead 做残余收口（跨卡不一致、漏网），再跑全量门禁。

| 卡 | 文件所有权 | 估算点数 |
|---|---|---|
| CS01 | `src/language/**`、`src/parser/**`、`benches/**` | 94 |
| CS02 | `src/tty/**` | 125 |
| CS03 | `src/config/**` | 75 |
| CS04 | `src/command/interaction/**`、`src/events/**` | 128 |
| CS05 | `src/command/**`（除 `interaction/`） | 141 |
| CS06 | `src/ui/**` | 109 |
| CS07 | `src/process/**` | 122 |
| CS08 | `src/platform/**`、`src/app/**`、`src/connection/**`、`crates/soma-tmux-ipc/**` | 116 |
| CS09 | `src/emulator/**`、`src/format/**` | 91 |
| CS10 | 其余：`src/{kernel,text,mux,buffer,queue,server,client,runtime,tmux_transport,control}/**`、`tests/*.rs` | 66 |

点数 = 类型/方法行逐行计 + 字面量按“文件内统一替换”每文件计 1（`script/census.py --effort`）。

## 6. 收口（lead）

1. 残余收口：`just typecheck`、`just typecheck-probe` 归零；`census.py` 只剩 §1 白名单。
2. 新源码规则 `c-strings`（`tests/source/check.py`）：白名单 `src/process/exec_string.rs`、`src/platform/query.rs`、
   `src/platform/system.rs`，白名单文件里带可见性修饰的接口禁用（见 §1）；known 清单为空。
3. 文档：`src/AGENTS.md`（`c_char` 一句）、`docs/devguide.md` 的 D2 约定、各领域 AGENTS 中提到 `CStr` 的定位行。
4. 全量门禁：`just verify --full`（runtime → test → static,check），resource probe 与基线对比，然后派一位新审查者审 diff。
