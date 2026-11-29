# State 的同一性、渲染当中的树外渲染、带着 context 的树外渲染、文字里的控制字节

- 日期：2026-11-29
- 状态：已实施
- 提交：`64a3b0d` feat(state)；`07815b6` fix(runtime)；`b7253f2` feat(context)；`bf73ca4` feat(input)
- Brief：[state-offtree-controls](briefs/state-offtree-controls.md)

## 背景

用户在给了改库与发版的授权之后补了一句：「eink-rs和ink-rs 如果有不合理的 你也可以顺便发版， 以及如果你有觉得应该加的feature」。主 agent 让一个不改文件的子 agent 对照 bingo 的 TUI 找“因为库缺东西而绕路”的代码与库自己不一致的地方（2026-11-29）。这条记录取其中四处，随 0.1.8 发布：

1. `State<T>` 没有 `PartialEq`、`Debug`。props 要 `PartialEq`，bingo 为了把一个 `State` 放进 props 套了一层 `Rc` 并手写 `Rc::ptr_eq`（`controls.rs`）。句柄里是 runtime、slot、generation 三个数，比较是现成的。`get` 在卸载之后 panic、`set` 被忽略，没有不 panic 的读法。
2. “渲染当中不许写 state”的检查用线程上的一个计数（`RENDER_DEPTH`）。一个组件在自己的渲染里调用 `render_to_string`（bingo 的 `dim_markdown` 如此）时，里面那棵树有自己的 runtime，它的 effect 里写自己的 state 被外面的计数当成“渲染当中的写”。bingo 的选区因此把树外的绘制挪到事件处理与 layout effect 里，另用一个计数器触发重画。
3. 树外渲染的那棵树看不到调用它的组件所在位置的 context。bingo 的 `rows.rs` 手工把十个 context 重新提供一遍；应用加了一个 context 而忘了这里时，树外画出的行与屏幕上不同，没有任何报错。
4. 一次读到的一串字节里有可打印的字与控制字节时（打字快，或脚本一次送达 `abc\r`），这一串作为一段文字交给 `use_input`，控制字节留在文字里。bingo 的输入处理自己按字节拆开（四十多行）。

## 决策

Claude 按用户的授权（上面的原话）定：

- `State<T>` 实现 `PartialEq`、`Eq`、`Hash`、`Debug`，按句柄的同一性（runtime、slot、generation），对 `T` 没有要求。加 `try_get(self) -> Option<T>`：卸载之后是 `None`。
- 渲染的计数按 runtime 记。一个组件的渲染里调用 `render_to_string`、`render_to_rows` 时，里面的 runtime 照自己的规矩跑：它的 effect 可以写它自己的 state。外面的规矩不变：在一个 runtime 的渲染当中写这个 runtime 的 state，debug 构建里 panic。文档里“panic”的说法写明是 debug 构建。
- `Scope::contexts(&self) -> ContextSnapshot`：这个组件的子节点此刻看得到的 context（祖先提供的，加上这次渲染到这一刻为止自己 `provide` 的），取值的快照。`ContextSnapshot::provide(&self, child) -> Element` 给出一个把这些值提供给 `child` 的元素，用在树外渲染的根上；`ContextSnapshot::without::<T>(self) -> Self` 去掉一种（应用不想让树外的树碰到的那种，例如登记屏幕上位置的表）。快照之后外面的值变了，快照不跟着变；树外的树不订阅外面的 provider。
- 输入：一段不带修饰的文字里有控制字节（`0x00–0x1f`、`0x7f`）时拆开：可打印的各段作为文字，每个控制字节作为它自己的按键事件（回车、Tab、退格、Esc、`ctrl`+字母）。括号粘贴的内容不拆，照旧走 `use_paste`。

## 备选与取舍

- **`ColorLevel::None` 之下保留粗体、暗色、反色：** `host::text_style` 在这一级丢掉每一种样式，NO_COLOR 的约定说的是颜色。改它会改掉“`ColorLevel::None` 给出不带转义的纯文字”这个现在被 `render_to_string` 的使用者依赖的性质，得加一个新的级别，`ColorLevel` 的穷尽匹配随之变。这一版不做。
- **鼠标事件带点击次数：** 给 `MouseEvent` 加字段会破坏按字面量构造它的代码；应用按时间与格子自己数，十几行。不做。
- **`render_to_rows` 收一个 context 的参数：** `RenderOptions` 是字面量构造的公开结构，加字段是破坏性的；快照自己给出包住子树的元素，两个渲染函数的签名不变。
- **只量高度、不绘制的 `measure_height`：** `render_to_rows(..).len()` 给出同一个数；省下的是绘制，等有人量出它是瓶颈再加。
- **命中测试带裁剪与滚动、`use_input` 的“处理过”：** 值得做，改动面比这四处大，另开记录。

## 方案

一个 Claude 子 agent（opus），worktree 在 `<scratchpad>/ink-wt-079`，分支 `wt/state-offtree-controls`。brief 见 [state-offtree-controls](briefs/state-offtree-controls.md)。验收同 078：fmt、两组 feature 的 clippy 与测试、`cargo doc` 带 `-D warnings`。主 agent review、合入，之后发 0.1.8（记录 080）。

## 结果

- 四个提交在 worktree 里做完，快进合入 main。本地：fmt、两组 feature 的 clippy、默认 feature 1421 个与 `--no-default-features` 1386 个测试、`cargo doc` 带 `-D warnings` 通过。新测试 `tests/state.rs`、`tests/offtree_render.rs`、`tests/input_control_bytes.rs`；其中“内层的树在 effect 里写自己的状态”与 `ab\x18cd` 两个在旧代码上失败。
- 公开的 API：
  - `State<T>` 实现 `PartialEq`、`Eq`、`Hash`、`Debug`，按 runtime、slot、generation 比较，对 `T` 没有约束；`State::try_get(self) -> Option<T>`。
  - `Scope::contexts(&self) -> ContextSnapshot`；`ContextSnapshot`（`Clone`、`PartialEq`）有 `provide(&self, child) -> Element` 与 `without::<T>(self) -> Self`。
- 与 brief 不同的地方：
  - 渲染当中的检查：线程上的 `RENDER_DEPTH` 删掉，每个 runtime 的 `Store` 记自己的渲染层数。输出与焦点的写入，检查排在查到 runtime 之后，写给一个不存在的 runtime 不 panic。
  - 快照共享值、不复制：provider 在值变化时换掉 `Rc`，不在原处改。两个快照在类型相同、值相等时相等，放进 props 的快照在值没变时不引起重渲染。
  - `provide` 在活的树里：值变了时通知读者；类型的集合变了时 `child` 重新挂载（内部的组件以类型序列的 64 位哈希为 key）。`without` 在活的树里挡不住真实祖先提供的值，文档写明。
  - 树外的树在 `use_effect` 里写的状态不出现在这一次的行里（passive effect 在取帧之后运行，与 `render_to_string` 一致）；`use_layout_effect` 里写的出现。
  - `abc\r` 在这之前是拆开的；这一次补上的是其余的控制字节（Ctrl+字母、LF、NUL 等）。
- 留着的：树外的树不继承调用处 `View` 的背景色（它不在 context 链上），窗口大小取 `RenderOptions` 的。
- 发版在记录 [080](080-release-0-1-8.md)。

