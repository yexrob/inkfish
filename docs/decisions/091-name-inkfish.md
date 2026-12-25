# 新名字：inkfish

- 日期：2026-12-25
- 状态：已实施
- 提交：`958b814` refactor!: rename the crate to inkfish
- Brief：无

## 背景

[081](081-streaming-framework.md) 决策 2 说合仓后改一个新名字，由用户选。Claude 先推荐 `scrollwork`，用户说「名字换一个有创意的」。第二批候选是 `riverrun`、`handscroll`、`inkfish`，用户选定：「Inkfish 可以」。

## 决策

用户定：名字是 `inkfish`。

Claude 定怎么改：

1. 包名和 crate 名都是 `inkfish`。没有旧名的别名，因为不考虑后向兼容。
2. 版本从 `0.1.0` 开始。0.1.8 是 ink-rs 的版本号，inkfish 还没有发布过。
3. 运行时能看到的名字一起改：读输入、收信号的线程叫 `inkfish-stdin`、`inkfish-signals`、`inkfish-resize`。Linux 的线程名最多 15 个字节，最长的一个正好 15。
4. `Cargo.toml` 的 `repository` 暂时仍指向 `ink-rs` 的仓库，因为 GitHub 上的仓库还没有改名，现在改了就是一个打不开的链接。仓库改名要另行请示，到时一起换。
5. 决策记录和 brief 里的旧名不改，它们记的是当时的事。标着移植自 Ink 的注释和 `LICENSE-INK` 也不动，那是出处。

## 备选与取舍

- **`riverrun`**：Claude 的首选，《芬尼根的守灵夜》的第一个词，贴合「文字不断流进来」。用户没有选。
- **`handscroll`**：长卷。偏长。
- **`inkfish`**：留着 ink 的来历，吉祥物现成。代价是名字看不出和长内容有关，也会让人想到 Ink，所以 README 第一句就得说清楚它是做什么的，状态一节说明它和 ink-rs 的关系。

撞名（2026-12-25 查）：crates.io 没有 `inkfish`。npm 上有同名的包，GitHub 上最多星的同名项目是一个 Go 写的转发代理，16 星；用户名 `inkfish` 也已被占。

## 方案

主 agent 自己改，一次提交，跑完整测试。

## 结果

`958b814`。带全部特性和不带特性的完整测试、各特性和 Windows 目标的 clippy、文档都通过。GitHub 仓库改名和在 crates.io 发布见 [092](092-release-0-1-0-alpha-1.md)。
