# 给画好的格子换底色，离屏渲染出带软折行标记的行

- 日期：2026-11-29
- 状态：已实施
- 提交：`bd3aeb8` feat(text): wrapping reports how each row begins；`a8fdea1` feat(paint): tint_color and tint_inverse restyle the cells a box covers；`41bd721` feat(render): render_to_rows returns plain rows with soft-wrap marks
- Brief：[tint-and-rows](briefs/tint-and-rows.md)

## 背景

bingo 要在全屏界面里用鼠标拖动选中文字并复制（bingo 的决策 0192）。它用 0.1.7 做了第一版：选中的文字在一层绝对定位的 `Text` 里用选区的颜色重画，文字来自在树外用 `render_to_string` 画同一个组件。两处做不好：

- 重画的那一段失去原来的颜色（语法高亮、链接、强调）。库里后画的格子整个替换它下面的格子，没有“保留字形、换底色”的画法。
- `Text` 自动折行之后，复制出来每个屏幕行是一行。折行的位置、折行处有没有吃掉空白，`wrap_line` 在断行的那一刻知道，结果里没有留下。

用户的话：「ink-rs  eink-rs 都可以随时改+发版」。

调研（2026-11-29，结论）：格子是 `Cell::Glyph(StyledChar)` 与 `Cell::Continuation(CharStyle)`；`View` 的底色在 `decoration` 里用带底色的空格填满，画在子节点之前；绝对定位的节点按树的次序画在后面。折行在布局的测量与 `paint` 里各算一次，`paint` 知道每一行的绝对位置。eink-rs 的 markdown 不自己折行，段落、列表、代码块、表格的格子是默认折行的 `Text`，所以标记在 ink-rs 里做一处即可。

## 决策

Claude 按用户的授权（「ink-rs  eink-rs 都可以随时改+发版」）定：

- `Styled` 加 `tint_color(impl Into<Option<Color>>)`。带它的节点在画自己的装饰时，把盒子盖住的、画好的格子的底色换成这个颜色，字形与别的样式不动；空的格子得到底色。宽字符的两格作为一个整体换。遵守祖先的裁剪。`ColorLevel::None` 之下颜色画不出来，改为翻转这些格子的 `inverse`。不传给子节点。
- `Styled` 加 `tint_inverse(bool)`：翻转盒子盖住的格子的 `inverse`，在每个颜色级别下如此。16 色之下 bingo 的选区颜色近似成 ANSI 蓝，蓝色的字在上面看不见，bingo 在那里用反色；库给出这个画法，不由颜色级别替应用定。两个属性并用时，`ColorLevel::None` 之下翻转一次。
- 加 `render_to_rows(element, RenderOptions) -> Vec<Row>`，与 `render_to_string` 同一条路，结果是每个屏幕行的纯文字与软折行标记：`Row { text, soft: Vec<Soft> }`，`Soft { column, width, space }`。一条标记说：这一行从 `column` 起、宽 `width` 的那个文字盒子里的字，接着上一行同一个盒子里的字；`space` 是 `true` 时折行处吃掉了空白（接回去时补一个空格），是 `false` 时是把一个长词或没有空白的一串字切开（两行相接，中间不补字）。一行上有几个文字盒子续行时各有一条。
- 标记在离屏的这条路上收集；运行中的应用的帧不带它，差量输出不变。
- 函数式的 `Transform` 之下的文字不给标记（变换可以改行数）。截断的几种 `TextWrap` 每个源行一行，没有标记。
- 版本：两处是新增的 API，现有的签名不变，随 0.1.8 发布（记录 079）。

## 备选与取舍

- **让应用读运行中的帧：** 选区的文字来自屏幕。虚拟化的列表里屏幕之外的行没有帧，跨屏的选区要在滚动时一行行攒；离屏渲染对任何范围给出完整的行。先不加。
- **标记用 `Option<Soft>`，一行一条：** 两列并排的文字（表格）同一行上各自续行，一条装不下；库报告事实，怎样接由应用定。
- **高亮做成库里的“选区”概念：** 选区怎样随内容滚动、怎样复制是应用的事；库给换底色这一个画法。
- **`tint` 画在子节点之后：** 带 `tint` 的节点通常没有子节点，盖的是前面的兄弟节点画的格子；放在装饰里与底色、边框同一处。

## 方案

一个 Claude 子 agent（opus），worktree 在 `<scratchpad>/ink-wt-tint`，分支 `wt/tint-and-rows`。brief 见 [tint-and-rows](briefs/tint-and-rows.md)。验收：fmt；clippy 两组 feature；`cargo test --workspace` 两组 feature；新的测试覆盖换底色（保留字形与前景、宽字符、裁剪、无颜色时的反色）与行的标记（吃掉空白的折行、切开长词、`Hard`、两列并排、带左边距的续行、`Transform`、截断）。

主 agent 集成：review，合入 main，全量测试，`docs/design.md` 的绘制与文字两节。之后发 0.1.8（记录 079），bingo 升级依赖并换用这两处。

## 结果

- 三个提交在 worktree 里做完，rebase 到 main 之后快进合入。本地：fmt、两组 feature 的 clippy 通过；默认 feature 与 `--no-default-features` 的测试通过（新增 `tests/tint.rs` 13 个、`tests/render_to_rows.rs` 12 个、`src/text/wrap/tests.rs` 9 个）。
- 公开的 API：`Styled::tint_color`、`Styled::tint_inverse`、`render_to_rows`、`Row { text, soft }`、`Soft { column, width, space }`。
- 与 brief 不同或 brief 没有写的地方：
  - `tint_inverse` 在 worker 写换底色之前送到，与 `tint_color` 在一个提交里。
  - 换底色画在节点自己的底色与边框之后，边框的格子随之换。
  - `Soft::width` 是这一行上续接的文字画出的格数（行尾留下的分隔空格算在内），不是文字盒子的宽度：读的人用它判断行上的字在不在这一段之内。
  - 运行中的应用多付的不是一次 `Option` 的判断：折行的结果每行多一个字节记它怎样开头，布局与绘制各一次。折行的实现保持一份。
- 看到、没有改的：
  - 带样式的行尾空格不从 `Row::text` 里去掉（与 `render_to_string` 相同）；`ColorLevel::None` 之下没有带样式的格子。
  - 标记写的是文字画下去时的样子；后面的兄弟节点盖住这些格子时标记留着。
  - 祖先的裁剪边落在一个宽字符中间时，换底色取整个字符。
- bingo 的使用在它的决策 0194。

