# Soma Rust 编码风格

本文以 [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html) 为蓝本：Google 的通用规则全部收录，
只服务于其内部项目（Chromium、Fuchsia、Android 等）的条目不收；Soma 在其上**只加严**，加严处标为“**Soma 加严**”。
本文没写的，依次看 [Rust Style Guide](https://doc.rust-lang.org/nightly/style-guide/) 与
[Rust API Guidelines](https://rust-lang.github.io/api-guidelines/)；它们与本文冲突时以本文为准。

## 0. 目标

风格规则服务于这些目标：

- **可读、可维护优先于好写。** 代码会存在很久，写的时候多花一点力气，换来长期更容易读，是值得的。
- **便于自动化。** 一致的写法让工具驱动的大规模改动（LSC）容易进行；有意选择对重构友好的写法。
- **与 Rust 生态一致。** 能沿用生态惯例就沿用，减少意外和学习成本。
- **每条规则要值得记。** 只收有实际收益的规则。
- **减少无谓争论。** 有了规则，评审时不必反复讨论同一个风格问题。

规则能交给工具的交给工具：格式归 rustfmt，其余落到 `[workspace.lints]` 与 `clippy.toml`。

**Soma 加严**：不写用正则扫描 Rust 源码的脚本来约束代码形状；编译器和 Clippy 管不到的规则，写 Rust lint 或靠代码审阅。

### API 设计规则的适用方式

区分库代码（供别的项目使用、解决通用问题）与应用代码（供单个应用使用、解决具体问题）。对库代码，API 设计规则是硬性的；
对应用代码，API 设计规则是强建议，应用代码应优先简单直接，避免过早泛化与抽象，只做眼前需要的。

## 1. 代码组织

术语：crate 是编译单元，总含一个无名的根模块；模块是 crate 内组织代码、控制名字可见性的单位，可嵌套，可跨文件和目录。

### 1.1 crate 与模块

- 叶子模块有一个主要的自定义项（如 `Foo`）时，模块和文件以它命名（`mod foo`、`foo.rs`）；没有主要抽象的叶子模块按职责命名。
  理由：一眼看出文件内容。
- 非叶子模块不实现 API，只放模块声明；可以有少量把各部分接起来的代码。`mod tests` 不影响“叶子”的判定。
  理由：容易找到东西，不混淆结构与内容。

**Soma 加严**：

- 每个 crate 是普通 Rust crate：`src/lib.rs` 就是根模块；不用 `#[path]`，不建只为包装而存在的模块。
- **禁止重导出**：任何模块都不写 `pub use`、`pub(crate) use`、`pub(super) use`，也不在 `lib.rs`/`mod.rs` 上写供别的模块经
  `crate::…`/`super::…` 引用的 `use`。使用方按定义处的路径导入（`use soma_command::queue::cmd_ctx::CmdCtx;`）。
- **根上不起别名、不导入**：不写 `use soma_mux as mux;`、`use soma_platform::{fatalx, …};` 这类根导入；依赖 crate
  直接用 crate 名（`soma_mux::…`）。唯一例外是 compat 模块按版本或平台选择不同实现、不同宏时的导入。
- crate 内部路径从根写起（`crate::queue::…`）。
- 一个文件一个主要类型；只有 `mod.rs`、没有别的文件的目录不建，直接用一个文件。

### 1.2 导入（`use`）

- **不用 glob 导入。** 只有两种情况可以用：内联模块里的 `use super::*`；处理某个 enum 的方法体或函数体内的 `use Enum::*`。
  不定义 prelude；第三方 crate 推荐 prelude 时由评审决定是否接受。理由：glob 让大规模改动更费力，没有跳转时也看不出名字来源。
  **Soma 加严**：`use super::*` 只用于 `mod tests`；不写 `pub use submodule::*`。
- **一条 `use` 只从一个模块导入**（rustfmt `imports_granularity = "Module"`）：`{..}` 里不出现 `::`。
  `use foo::bar::{Bar, Baz};` 可以，`use foo::{Foo, bar::Bar};` 不行。
- **trait 优先在局部导入**：除非 trait 的方法在整个文件里大量使用，否则在函数体内 `use`。
- **顶层函数用模块名限定调用**：导入它所在的模块，写 `模块名::函数名()`（`use std::mem;` 然后 `mem::take(..)`）。
  名字本身足够明确时可以直接导入函数。理由：大家默认未限定的小写名字来自本模块。
- **类型和 trait 导入后用不带路径的短名**（`use regex::Regex;` 然后写 `Regex`）。名字有歧义时可以用 `io::Error` 这样的
  限定，或重命名（`use std::io::Error as IoError;`）；宏和生成代码里可以写路径。

**Soma 加严**：

- 代码中（表达式、类型、模式）不写超过两段的路径（Clippy `absolute_paths`，`absolute-paths-max-segments = 2`）；
  路径写在文件头或函数内的 `use` 里。测试同样适用：`mod tests` 开头 `use`，不在断言里拼全路径。宏定义体内的 `$crate::…` 不受限。
- 分组顺序 std/core → 外部 crate → 本 workspace（rustfmt `group_imports = "StdExternalCrate"`）。

### 1.3 依赖声明（`Cargo.toml`）

**Soma 加严**：

- 外部依赖的版本只在根 `Cargo.toml` 的 `[workspace.dependencies]` 写一次，各 crate 用 `xxx.workspace = true`，按需加 `features`。
- 版本只锁大版本：`tokio = "1"`、`bitflags = "2"`；`0.x` 的 crate 锁到次版本（`nix = "0.31"`），与 Cargo 的兼容规则一致。
  不写补丁号，不用 `=` 精确锁定；具体版本由 `Cargo.lock` 固定，升级用 `cargo update`。不在 crates.io 上的依赖用 git `rev` 固定，
  并在上一行注释说明原因。
- 每个依赖表（`[dependencies]`、`[dev-dependencies]`、`[build-dependencies]`）先写 soma crate，再写外部依赖，按内容分组，组之间空一行：
  - soma crate 按 [crate 地图](../crates/AGENTS.md)的层次从上往下分组（组合根、命令、应用服务、模型、数据与语言、共享值、基础库、
    开发依赖），组内按地图中的行序。
  - 外部依赖按用途分组，如 Tokio 系（`tokio`、`tokio-util`、`tokio-test`）、字节缓冲（`bytes`）、OS 接口（`rustix`、`nix`）、
    文本与时间、数据结构、错误与诊断、基准测试；组的划分与顺序以根 `[workspace.dependencies]` 为准，新增依赖归入已有的组，
    没有合适的组时新开一组。
  - 根 `[workspace.dependencies]` 每组上方用一行注释写组名；各 crate 的依赖表只用空行分组，不重复组名注释。
- 用途不明显的外部依赖，在根里它的上一行注释写为什么需要它（指向设计文档的章节）。注释跟着条目移动。

## 2. 格式

- 用 rustfmt 格式化（`just fmt`，检查 `just fmt-check`，配置在根 `rustfmt.toml`）：每行最多 113 列（`max_width = 113`）、
  十六进制字面量小写（`hex_literal_case = "Lower"`）、格式化宏匹配器（`format_macro_matchers = true`）、
  字面量里的不可见字符用转义（零宽连接符写 `\u{200D}`）。
- `#[rustfmt::skip]` 只用于两种情况：有意义的手工对齐（多行相似代码、矩阵构造）；生成代码。不为个人偏好跳过格式化。

**Soma 加严**：链式调用最多三段（`a.b().c().d()`），更长的拆成有名字的局部变量。

### 2.1 函数体分段（Soma 加严）

rustfmt 不会在函数体里加空行，分段要自己写。总原则：**空行表示「换了一件事」**。只读每段的第一行，就应该能把函数读成
一串步骤。

**怎么切段**

1. 一段是一个说得出名字的意图：能用一句话概括的几行（「展开路径」「找输出 pane」）是一段。说不出名字，说明切错了位置，
   或者这一段混了两件事。
2. 分段是递归的：函数体、循环体、闭包体、match 臂、if/else 分支、`{}` 作用域块，各自是一层，都按同一套规则分段。嵌套块的
   缩进和大括号已经把它和外层隔开，块内部要不要分段只看它自己的内容。
3. 同一层的同一件事不空行：一个意图内部的几行紧挨着，在中间空行会让读者以为换了步骤。变量的声明和第一次使用放在同一段，
   不提前声明、隔几段才用。
4. 守卫和它检查的东西是一段（取值后紧跟的 `let … else { return }`、`if … { return; }`）。守卫之后空一行，再开始正事。

**哪些边界要空行**

5. 读状态、计算、提交效果之间空行：修改状态或对外产生效果的几行（insert、report、send、设置退出码）前面空一行，让
   「这里改变了外部」显眼。
6. async 里每个 `.await` 都是边界：等待前后状态可能已经变了，同步步骤和等待之间空一行。
7. 控制块前后空行：`for`、`if`、`match`、作用域块整体是外层的一段。例外：紧接着的那一行就是在使用这个块的结果。
8. 返回值前面如果是另一段工作，空一行；返回值只是上一行的直接结果（`let x = f(); Ok(x)`）时不空。
9. 注释前空一行，注释紧贴它说明的代码。`// Step N:` 路标、空行和注释标记的是同一个段落边界。

**嵌套块太长、条件太复杂时**

空行只能把长块切开，不能让它变短，长块和难懂的条件要换别的手段：

10. 提出去的代码放在哪里，看它有几个调用方：只有一个调用方的，留在那个函数里，免得读者在文件作用域里多记一个名字。
    - 用 `let` 定义有名字的闭包，写在使用它的那一行的紧前面，上面一行注释说明 why；读者顺着往下读，不用跳。
      不写函数体内的 `fn`：放在后面要跳过去找，放在前面又挡住主流程。
    - 只在定义处调用一次的，不写成闭包（clippy `redundant_closure_call` 也不允许），写成赋给好名字变量的块表达式：
      `request.flags = { … };`。
    - 有名字的闭包尽量用参数传值，不隐式捕获外层变量：依赖要在签名里看得见，也避免捕获的借用挡住外层。
    - 闭包超过二三十行就不再留在函数里，长闭包反而割裂函数的阅读，按下一条提成方法。
    - 函数开头可以放只在本函数用的小类型（如 `struct EnteredDepth`），让元组有名字。
    - 下面几种提成类型的方法或关联函数：有多个调用方；超过二三十行；是这个类型的领域操作（被别的函数调用的步骤，
      例如 `start_read`、`load`、`complete`）；或者需要单独写单元测试（内部 `fn` 测试够不到，边界多的纯计算要能直接测）。
    - API 要求传闭包的地方（`cx.step`、`with_clients_mut`、builder），闭包只做适配：一次调用加上借用必需的最小动作。
      这类闭包要 move 所有权，捕获不可避免。
10a. 复杂条件和含义不明的值先起名：组合条件赋给谓词名的局部变量（`is_verbose_requested`），一组相关判断提成有名字的
     函数（`parse_flags`），`(usize, bool)` 这种元组改成具名的小结构。名字表达不了的，再写注释。注释只写 why：与上游 C
     的对应、反直觉的地方、为什么这一段必须在这里。长段落开头用一行注释说明这一段在做什么；字段写清用途和生命周期。
11. RAII 作用域块：
    - 块的意义是划定析构点，所以开头写一行注释，说明这里释放了什么、为什么必须在后面的步骤之前释放。
    - 块很长，往往说明资源持有得太久，先缩小作用域，而不是靠空行撑着。
12. 循环体超过两段，就把循环体提出去；match 某个臂超过几行，就把这个臂提出去，让 match 读起来像一张分派表。提到哪里按
    第 10 条。
13. 嵌套达到两层以上（例如闭包套 async 再套闭包），先用守卫提前返回把它压平，或者按第 10 条提出去，再考虑空行。

**克制**

14. 两三行、只做一件事的函数或块不拆；连续空行最多一行。
15. 同一个文件里，同类结构用同一种分法（例如每个 `prepare` 都是「准入 → 选项 → 构造 → 返回」）。

**自检**：从外到内，每一层都把每段换成一句话。每一层都应该读得像一张步骤清单，并且对应上游 C 的动作。哪一层换不出来，
那里就该再拆。

```rust
// 三段：守卫、提交退出码、排队收尾。只在这里用的一步写成紧挨着使用处的有名字闭包，参数显式传入（第 10 条）。
fn complete(self, command: CommandBorrow<'_>) {
    if !command.clients().config().is_finished() {
        return;
    }

    // A command-line `tmux source-file` reports failure through its exit code; an attached client keeps running.
    let mark_unattached_failed = |clients: &mut ClientRegistry, key: ClientKey| { /* … */ };
    if self.has_failed && let Some(key) = self.pins.client() {
        command.clients().with_clients_mut(|clients| mark_unattached_failed(clients, key));
    }

    let after = self.after;
    let tasks = command.command_state().tasks();
    tasks.insert_after(command, after, b"cmd_source_file_complete_cb", move |task, item| { /* … */ });
}

// 只调用一次的一段：块表达式赋给有名字的变量。
request.flags = {
    let arguments = command.args();
    // …
    flags
};

// 循环体三段：发起读、等待、处理结果。这两步被 async 主流程调用，是请求的领域操作，所以是方法（第 6、10 条）。
for path in paths {
    let (reading, wait) = cx.step(move |ctx| request.start_read(ctx.command_borrow(), &path)).await;

    let done = wait.await;

    request = cx.step(move |ctx| reading.load(ctx.command_borrow(), done)).await;
}
```

完整的参照：`crates/soma-handlers/src/flow/source_file.rs`、`crates/soma-handlers/src/buffer/load.rs`。

## 3. 所有权与借用

- **避免 `Rc` 和 `Arc`**：优先唯一所有权和借用；只有在所有权与借用结构写起来、理解起来、维护起来都过于复杂时才用，
  由评审判断。理由：Rust 不靠共享所有权指针也能表示对象图，这些指针有运行时开销和自身的复杂度。
- **借用优先于深拷贝**：只在真正需要深拷贝时 `.clone()`，不拿 `.clone()` 代替借用；按性能需要权衡。克隆 `Rc`/`Arc` 本身不是深拷贝。

**Soma 加严**：

- 用 `Rc`/`Arc` 时写明谁共享、为什么共享。
- 状态显式传递：函数收借用包（`CommandBorrow`、`ServerBorrow` 等）或只借所需部分，不用可变全局变量代替参数
  传递；单例函数等设计模式必要时可以用，写明为什么；`thread_local!` 可以用
  （如为性能做缓存、复用缓冲），但不把它当全局变量的替代。

## 4. 函数的输入与输出

- **不可变数据收最灵活的引用**：传数据本身的引用，不传智能指针、容器或包装的引用。`&T` 而非 `&Box<T>`，`&[T]` 而非
  `&Vec<T>`，`&str` 而非 `&String`，`Option<&T>` 而非 `&Option<T>`（Clippy `borrowed_box`、`ptr_arg`、`ref_option`）。
  非线性字符数据（rope/cord）除外。
- **返回值：迭代器还是集合**：通用库代码尽量返回迭代器（具体类型或 `impl Iterator`）。下列情况返回 `Vec` 合适：多数调用方
  本就要建 `Vec`；实现自然地建出 `Vec`；结果需要随机索引；算法写成 `for` 循环更好、额外分配无关紧要；函数的目的就是建新集合；
  返回已有的 `Vec`。应用代码里返回 `Vec` 更简单且不需要迭代器的灵活与性能时，返回 `Vec` 即可。
- **参数：迭代器还是切片**：只需遍历输入的通用库代码收迭代器或 `impl IntoIterator`；应用代码收 `&[T]` 更简单时收切片即可。
- **`impl Into<T>` 参数**：只在库 API 的调用处易用性至关重要时考虑，并权衡代码膨胀；应用代码几乎不用。
- **API 里用 `enum` 而非 `bool`**：参数用途不明显时用 enum；保留 `bool` 时在调用处的参数列表里加注释说明它的用途。
- **报错方式按契约选**：
  - 原因显然、调用方不需要细节的失败用 `Option`。
  - 外部因素（I/O、网络）造成、调用方要区分失败方式并恢复的失败用 `Result`。
  - 违反不变量、属于 bug 的情况用 `panic!`；这类缺陷要在代码里修，不在运行时处理。
  - 测试可以用 panic 断言。

**Soma 加严**：

- 错误类型用 kernel 的 `Result`/错误枚举，不用字符串或 `()` 当错误。
- 不可信的外部输入（终端字节流、IPC、配置）绝不能触发 panic。
- 内部状态已被类型或不变量排除的情况，不再加防御分支。

## 5. 类型

- **newtype 还是类型别名**：以下情况用 newtype：语义上有明显差别；类型值得有自己的 API；希望以后能换底层类型；
  容易混用（如日期计算里的 `Day`、`Month`、`Year`）。
- **具名字段优先于元组**：`.0`、`.1` 很快就难读。单字段的 newtype 元组结构体、很局部不会混淆的地方除外。

**Soma 加严**：

- C 标量改原生类型：长度/下标 `usize`，坐标/尺寸 `u32`，字节 `u8`，真假 `bool`，-1 哨兵改 `Option`。
- 结构体字段不跨 crate 公开：除没有不变量的纯值记录（`*Init` 装配参数、协议载荷）外，字段一律私有，别的 crate 经 owner 的方法读写。

## 6. Trait

- **需要时再加 trait 实现**：底层库代码要预判使用者的需要，应用代码按需添加。
- **能实现标准库 trait 就实现它，不另起同义方法**：例如实现 `FromStr`，而不是写 `fn from_str(&str) -> Self`
  （Clippy `should_implement_trait`）。为了便于发现，可以同时保留方法和 trait 实现。
- **能 `#[derive()]` 的不手写。**
- **泛型优先于 `dyn Trait`**：库函数参数优先收泛型（`T: Trait` 或 `impl Trait`），代码体积要紧时除外。理由：`dyn` 有胖指针和
  虚表查找开销，挡住内联等优化；有些 trait 不是 `dyn` 兼容的。
- **什么时候定义 trait**：只为这几种用途定义：泛型约束；接受或返回 `impl Trait`/`dyn Trait`；扩展 trait。其余情况用 inherent
  `impl`。不为组织代码定义 trait。
- **扩展 trait**：只为给别的 crate 的类型加方法而存在，不用于泛型或动态分派；名字以 `Ext` 结尾（`ForeignTypeExt`）；
  一般由拥有原类型的团队拥有。预期会广为人知、价值很大的扩展方法（如基础库）除外。以输入 trait 的形式定义 trait
  （如 `DateLike`）并为多个外部类型实现，不属于扩展 trait。
- **重要 trait 的具体指引**：
  - 有公开字段的类型：考虑实现所有字段都实现的 trait。
  - 错误类型：尽量实现 `Copy`（不得不含 `String` 这类非 `Copy` 字段时除外）。
  - `Copy`：可以合理确定以后仍是 `Copy` 时实现。
  - `Clone`：多数类型都应实现，代表外部资源的类型除外。
  - `Default`：有 `new()` 或有默认状态时实现（Clippy `new_without_default`）。
  - `PartialEq`/`Eq`：想让使用者用 `==` 时优先实现 `PartialEq`；实现 `Eq` 时注意它要求自反性。
  - `PartialOrd`/`Ord`：想让使用者用 `<`、`>` 时优先实现 `PartialOrd`；实现 `Ord` 时注意它要求全序。
  - 可能用作 map key 或被缓存的类型实现 `Hash` 和 `Eq`；还有明确全序时再实现 `Ord`。
- **重要的 `From` 实现配显式构造函数**：`From` 是主要构造方式之一时，再加 inherent 的 `new()`、`new_from_foo()` 或 `from_foo()`。
- **选项结构体实现 `Default`**：字段全公开、主要当“一袋选项”传给函数的结构体实现 `Default`，便于 `..Default::default()`。

**Soma 加严**：

- inherent `impl` 和类型放在同一个文件。
- 借用包里的回调用函数指针或泛型，不加 `&dyn` 字段。

## 7. 并发

- **处理 poison**：绝不伸进 poisoned 的 mutex 里取内容。

## 8. 宏

表达 API 时依次优先：普通函数、类型、trait、对象和模块 → `macro_rules!` → 其他代码生成 → 过程宏。决定用宏或代码生成时
权衡代价：IDE、代码搜索等工具对宏支持更差；宏会造出方言，让人更难跨代码库工作；大规模改动更难、更贵。
`macro_rules!` 作用于 AST，比文本代码生成更不脆弱，适合简单的代码生成。

## 9. 命名

- **方法命名遵循标准库风格**：转换用 `as_`（廉价借用）、`to_`（有成本）、`into_`（消耗 `self`），配合相应的 `self` 约定
  （Clippy `wrong_self_convention`）。
- **生命周期用描述性名字**，类型的生命周期尤其如此。例外：极其通用的抽象（如 `Cow`）；能用匿名生命周期 `'_` 的地方；只表达方法
  输入输出关系或局部高阶约束（`for<'a>`）时可以用单字母，最多两个，更多时用描述性名字。
- **泛型参数用短名**（单字母或多字母），与它代表的东西相关；单字母最好取自最重要的 trait bound。适用于大多数类型的 API
  （如 `Vec<T>`）可以用 `T`、`U`。
- **扩展 trait 名字以 `Ext` 结尾**（`ForeignTypeExt`）。
- **初始化函数**：构造函数用 `new()`，多个时用 `new_with_foo()`；返回 `Result` 的构造函数用 `try_new()`。值到值的转换用
  `from_foo()` 并配 `From` 实现。
- **避免缩写**：不用项目外的人不太会知道的缩写（尤其首字母缩略词），不靠删掉词中字母来缩写。维基百科上常见的缩写、项目外的人
  也不会混淆的缩写（如 `IpAddr`）可以用，但仍以不缩写为先。

**Soma 加严**：

- 名字回答“它为什么存在”，贴近领域（`has_usable_ip` 好过 `process`）。
- getter 不加 `get_`（见 §11 getter 与 setter）。
- 代码和注释里不写计划或任务编号。

## 10. 文档与注释

- 给公开 API 写文档注释（可借助 `missing_docs` lint）。最佳实践：
  - 考虑写例子：不必每个函数都有，但例子整体上要能让人明白 crate 怎么用。
  - 会因畸形输入 panic 的函数，总要写明 panic 的情况。
  - unsafe 函数和 trait 要写清不变量。
  - 用大写和标点。
  - 不解释语言基础。
- 注释要说代码没说出来的东西；没什么有见地的话可说时宁可不写，不要把函数名换个说法复述一遍。不言自明的 enum 变体可以不写文档。
- 格式：
  - 用 `///` 给紧随其后的项（函数、结构体、enum、trait、类型别名）写文档；用 `//!` 给模块或 crate 本身写文档，放在文件顶部。
  - 遵循 [Rust Style Guide 的文档注释规则](https://doc.rust-lang.org/nightly/style-guide/#doc-comments)，用 Markdown。
  - 非文档注释（实现说明、与使用者无关的 TODO）用 `//`。
  - 直接用 `///`、`//!` 写文档，不用宏生成文档。
  - 鼓励混用文档注释与普通注释：公开文档写 `///`，实现说明写 `//`。

**Soma 加严**：

- 每个类型、trait 和非私有函数都有 `///` 文档；超过几行的私有函数写一句它做什么。
- 注释写为什么：意图、边界、反直觉的地方、契约；不留注释掉的代码。
- 主流程有多个阶段时用 `// Step N: …` 路标分段。

## 11. 其他语言特性

- **unsafe 代码**：能用 safe 代码实现同样功能时不写 unsafe。不得不写时：
  - 封装成 safe 抽象，尽量与业务逻辑隔离，最好放在依赖很少的单独 crate。
  - 加以 `SAFETY:` 开头的注释，说明为什么正确。
  - 写出技术理由（可以针对单个 unsafe 块，也可以覆盖整个文件或构建目标）：为什么不能写成等价的 safe 代码；如果是为了性能，有没有基准。
- **unstable 特性**：可以用，工具链固定在 `rust-toolchain.toml`；每个 crate 根只声明自己用到的 `#![feature]`。
- **getter 与 setter**：
  - `foo()` 返回 `&T`，或 `T: Copy` 时按值返回 `T`。
  - `foo_mut()` 返回 `&mut T`。
  - `take_foo()` 把值清空（设为 `None` 或默认状态）并返回旧值。
  - `set_foo()` 按值收 `T`。
  - `with_foo()`/`with_mut_foo()` 经闭包访问（`object.with_foo(|foo| frob(foo))`），闭包的返回值由它转发返回。
  - `replace_foo()` 设置新值并返回旧值。
- **经闭包的访问器**适合：属性在内部可变性包装（`Mutex`、`RefCell`）里，闭包提供作用域，比返回 `MutexGuard<T>` 这类 RAII
  对象少泄露实现细节；属性改变后需要后续工作或校验、又不能用 `set_foo()`（如属性类型克隆代价大或不能克隆）。只需一个时，
  `with_foo()` 也常用于可变访问。
- **成套实现预期的 API**：实现了 `len()` 就实现 `is_empty()`（Clippy `len_without_is_empty`）。
- **不访问不归自己的 `#[doc(hidden)]` 项**，把它们当私有。
- **负责任地用 `const fn`**：只有预计以后仍保持 `const` 的公开函数才标 `const`（把 `const fn` 改回普通函数是破坏性变更）。
- **不为非数学目的重载运算符**：运算符只用于原本的数学或逻辑含义，不当语法糖。
- **对外公开的 enum 标 `#[non_exhaustive]`**（Clippy `exhaustive_enums`）。例外：enum 永不变化（描述既有的本体，如
  `enum Color { Red, Green, Blue }`；能用布尔表示的两态，如 `enum Visibility { Visible, Hidden }`）；或者可能变化，但承诺用 LSC
  修复由此造成的破坏。
- **字段公开的公开结构体标 `#[non_exhaustive]`**。例外：字段不太会变（描述既有本体，如矩形）；可能变化但承诺用 LSC 修复；
  希望使用者能用结构体更新语法初始化（`Person { name: "foo", ..Default::default() }`）。
- **函数上的 `#[must_use]`**：调用方忽略返回值就无法正确使用该函数时（包括无副作用的纯函数，如 `HashMap::get()`）；返回值代表
  错误或其他关键信息时（返回类型已标 `#[must_use]`，如 `Result`，则函数不必再标）。
- **类型上的 `#[must_use]`**：用于本应由上面规则标 `#[must_use]` 的函数返回的类型，例如错误类型、代表惰性计算的类型。
- **不在 `main()` 之前运行代码**（不用 `ctor` 之类的机制）。

**Soma 加严**：

- crate 级 `unsafe_code = "deny"`；保留的 `unsafe` 只在审计过的 OS 边界，每处带 `// SAFETY:`（Clippy `undocumented_unsafe_blocks`）。
- 可见性只用私有、`pub(super)`、`pub(crate)`、`pub`；不写 `pub(in …)`。项只在被别的 crate 使用时才 `pub`。

## 12. 实现细节

- **不过度依赖类型推断**：加足显式类型，让熟悉代码库的人能看出推断出的类型；类型优先写在变量声明上而不是 turbofish 上，
  编译器强制要 turbofish 时可以写 `_`。调用返回类型泛化的方法（`.into()`、`.parse()`）、复杂迭代器链的结果，都应写出类型。
- **模式匹配优先于先检查再 `unwrap`**：用 `if let Some(value) = option`、`let … else`、`match` 向编译器证明正确性，
  不写 `if option.is_some() { use_value(option.unwrap()) }`。
- **`expect` 优先于 `unwrap`**：不变量无法用类型表达、必须 panic 时，用 `expect` 写明原因。
- **匹配 `non_exhaustive` enum 时不省略模式**：列出所有变体，不关心的放进通配分支（`Shape::Triangle | _ => {}`）；只关心个别
  变体时用 `if let` 或 `let … else {}`。只关心个别变体且 `match` 比 `if let` 清楚时除外。
- **断言带上下文字符串**：想给断言加注释时改用格式字符串（它会出现在日志里）；断言失败可能被用户看到时；记录值有助于理解失败
  原因时；需要说明失败是调用方误用 API 还是实现有 bug 时。不要只把条件复述一遍（`"values should always be sorted"`）。
- **直接遍历更清楚时不用迭代器组合子链**：避免又长又复杂的组合子链；不在 `for` 循环头里构造组合子链，先赋给有名字的变量；
  除非有充分理由，不用 `Iterator::for_each`。短链、以及组合子本身承载大量逻辑（如 `any()`）时，组合子更好。
- **不调用 `panic::catch_unwind`。**
- **拼接与替换用 `format!`/`write!`**：拼接两个以上字符串用 `format!("{a}{b}{c}")` 而不是 `a + b + c`；替换字面量字符串里的
  内容用格式字符串而不是 `str::replace`。理由：分配更少；用标准格式字符串，不自造模板语法。

**Soma 加严**：

- 生产代码不用 `unwrap()`，测试里可以（Clippy `unwrap_used`，`allow-unwrap-in-tests = true`）。
- `Option`/`Result` 的组合子（`map`、`and_then`、`map_or_else` 等）读起来不如 `match`、`if let`、`?` 清楚时就展开。
- 控制流扁平：失败与边界先用守卫语句返回，不堆深层嵌套，也不用大量 `break`/`continue` 把流程撕碎。
- 字节串保持原始字节，不做 UTF-8 往返。

## 13. 测试

**Soma 加严**：

- 单元测试放在被测代码同文件末尾的 `#[cfg(test)] mod tests`，在被测代码所在的 crate 运行。
- 测试进程工具（子进程重跑、fork、分配计数）只经 `soma-test-harness`。

## 14. 工具

| 规则 | 工具 |
| --- | --- |
| 格式、导入粒度与分组 | rustfmt：`rustfmt.toml`（`imports_granularity = "Module"`、`group_imports = "StdExternalCrate"`） |
| 代码中的长路径 | Clippy `absolute_paths`，`clippy.toml`：`absolute-paths-max-segments = 2` |
| glob 导入 | Clippy `wildcard_imports` |
| 宽引用参数 | Clippy `borrowed_box`、`ptr_arg`、`ref_option` |
| `unwrap` | Clippy `unwrap_used` |
| 标准 trait 同义方法 | Clippy `should_implement_trait` |
| `Default` 与成套 API | Clippy `new_without_default`、`len_without_is_empty` |
| 公开 API 文档 | rustc `missing_docs` |
| `unsafe` | rustc `unsafe_code = "deny"`，Clippy `undocumented_unsafe_blocks` |
| 拼写 | `typos`（`typos.toml`） |
| 未使用依赖、依赖来源与重复版本 | `just deps-check`：`cargo shear` 与 `cargo deny --offline check bans sources`（`deny.toml`） |
| 可见性、限定路径、2018 惯用法 | rustc `unreachable_pub`、`unused_qualifications`、`rust_2018_idioms` |

表中各项都在根 `Cargo.toml` 的 `[workspace.lints]` 打开，`just lint`（Clippy `-D warnings`）把它们当错误。
`#[allow]` 必须写 `reason`（Clippy `allow_attributes_without_reason`）。
