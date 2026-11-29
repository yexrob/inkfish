# 折行处的空格不移到下一行行首

- 日期：2026-11-29
- 状态：已实施
- 提交：`b17cf83` docs: add record 077 for the space at a wrap break；`8b95170` fix(text): a wrap break consumes the spaces at it
- Brief：[wrap-break-space](briefs/wrap-break-space.md)

## 背景

bingo 的界面里，`TextWrap::Wrap` 的文本在一行正好写满盒子宽度时，下一行以空格开头：

```
README.md has not been read in this session; Read it
 before changing it
```

（盒子 52 列，第一行正好 52 列。）没写满的行折行时没有这个空格：空格留在上一行行尾，看不见。

原因在 wrap-ansi，移植版照搬了它。Ink 的 `wrapText` 以 `{trim: false, hard: true}` 调用 wrap-ansi。wrap-ansi（8.1.0 的 `exec`，9.x 相同）在每个单词之前：

```js
if (rowLength >= columns && (options.wordWrap === false || options.trim === false)) {
    rows.push('');
    rowLength = 0;
}
if (rowLength > 0 || options.trim === false) {
    rows[rows.length - 1] += ' ';
    rowLength++;
}
```

行已写满时先开新行，再把分隔的空格写进新行，新行就以空格开头。行没写满时空格先写进当前行，单词放不下才开新行，空格留在上一行行尾。`src/text/wrap.rs` 的 `wrap_line` 逐条照此实现，所以这不是移植错误，是 Ink 的行为。Ink 的测试锁定了它：`test/wrap-text.tsx` 的 `wrapText("hello world", 5)` 期望 `"hello\n \nworld"`，[ink-tests.md](../ink-tests.md) 把它列在「Ink 期望中反直觉的行为」。

库的所有者授权：「一直推进 直到你觉得可以了。 遇到不合理的地方直接改」（2026-11-29，bingo 的主 agent 转达）。

## 决策

Claude 子 agent 按上面的授权决定：

- `TextWrap::Wrap` 偏离 Ink：在分隔符处折行时，空格不写进新行。一行写满后遇到的分隔空格被折行吃掉，延续行从单词开始。`wrapText("hello world", 5)` 的结果由 `"hello\n \nworld"` 改为 `"hello\nworld"`。
- 折行推迟到下一个有宽度的单词：写满的行之后的空格都被吃掉，连续多个空格落在折行处时一起吃掉，文本末尾落在折行处的空格不再单占一行。brief 写的是「吃掉分隔两个单词的那一个空格」，同时要求「延续行从单词开始」；两个空格落在折行处时只吃一个，延续行仍以空格开头，所以按后一条做。这与 CSS `white-space: pre-wrap` 一致：行尾保留的空格悬挂在行尾，不移到下一行。
- 不变的部分：没写满的行，空格仍写在上一行行尾（带它的样式）；行内连续的空格；文本第一行和硬换行之后的行首空格；超长单词的硬断；`Truncate*`；宽字符。
- `TextWrap::Hard`（wrap-ansi 的 `wordWrap: false`）不改。它按字符排满每一行，空格是普通字符，同终端自己折行的效果；brief 的范围也只有 `Wrap`。
- 改动放在一个提交里，连同 design.md 和 ink-tests.md 的说明，要回到 Ink 的行为时 revert 这一个提交。

## 备选与取舍

- **保持 Ink 的行为，由应用自己处理**：应用拿不到折行结果，只能自己折行再交给 `Text`，等于重写一遍 wrap；bingo 的每个文本都会遇到。
- **只吃掉一个空格**：brief 的字面要求。两个空格落在折行处时延续行仍以空格开头，同一个缺陷换个输入又出现，不取。
- **折行时立刻开新行，再丢掉空格**：文本以空格结尾、空格落在折行处时多出一个空行，测量高度也多一行。推迟到下一个有宽度的单词才开行，没有这个问题。
- **把空格留在上一行行尾**：写满的行再加一格会超出盒子宽度。
- **`Hard` 一起改**：`Hard` 是字符级折行，不按单词，没有「单词之间」的空格可言，不改。

## 方案

Claude 子 agent 自己实施，不派 worker。

- `wrap_line`：非 `Hard` 时，行宽达到列数遇到分隔符，跳过这个分隔符，不开新行；下一个有宽度的单词按现有规则发现放不下，开新行。
- 测试（`src/text/wrap/tests.rs`）：正好写满、差一列写满、折行处两个空格、单独带样式的空格落在折行处、中日韩文字写满后折行、超长单词硬断到行尾后折行、文本末尾的空格落在折行处；保持不变的行首空格、硬换行后的空格、行内连续空格、`Hard`。Ink 的 `wraps_text` 改期望，ink-tests.md 记差异。
- 检查同 CI（`.github/workflows`）：`cargo fmt --all --check`；`cargo clippy --workspace --all-targets [--no-default-features] -- -D warnings`；`cargo test --workspace --all-targets [--no-default-features]`。

## 结果

- `8b95170`：`wrap_line` 在行宽达到列数时跳过分隔符（`Hard` 除外），不开新行；下一个有宽度的单词按原规则开行。代码改动 7 行。
- 复现：改动前 `a_break_after_an_exactly_full_row_drops_the_space` 失败，输出 `"…Read it\n before changing it"`，与 bingo 看到的相同。
- 新测试 9 个，在 `src/text/wrap/tests.rs`，覆盖方案列出的情况。
- 移植的 Ink 测试改了 3 个期望，见 [ink-tests.md](../ink-tests.md) 的「折行处的空格」：`wrap-text.tsx` 的 `wraps text`、`border-backgrounds.tsx` 的 `vertical border background does not bleed into content rows`、`text.tsx` 的 `expanded tabs participate in text wrapping`。最后一个是制表符展开的空格落在折行处，按本记录的规则一起吃掉，第二行由 `   B` 变为 `B`。原来「Ink 期望中反直觉的行为」里单个空格那一行的说明删掉，[design.md](../design.md) 的断行一条写明偏离。
- 检查（同 CI）：`cargo fmt --all --check` 0；`cargo clippy --workspace --all-targets -- -D warnings` 0，加 `--no-default-features` 0；`cargo test --workspace --all-targets` 0（1366 通过，3 忽略），加 `--no-default-features` 0（1333 通过，3 忽略）；`cargo test --workspace --doc` 0。
- 偏离 brief：折行处有多个空格时全部吃掉，不只吃一个，理由见决策。没有推送，没有改版本。
