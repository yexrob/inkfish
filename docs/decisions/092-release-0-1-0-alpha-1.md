# 发布 inkfish 0.1.0-alpha.1，GitHub 仓库改名

- 日期：2026-12-25
- 状态：已实施
- 提交：`d48e1ab` chore: release 0.1.0-alpha.1
- Brief：无，主 agent 自己做

## 背景

[091](091-name-inkfish.md) 定了名字。crates.io 上的名字先到先得，占名要真的发布一个版本。Claude 建议把当前代码发成 `0.1.0-alpha.1`，并把 GitHub 上的 `ink-rs` 仓库改名为 `inkfish`。用户答复：「占住吧 改名」。

## 决策

用户定：发布，仓库改名。

Claude 定怎么做：

1. 发的是当前的真代码，不是空包。`"0.1"` 这样的要求选不中预发布版本。不过在有正式版本之前，`cargo add inkfish` 会选中它，写下的 `"0.1.0-alpha.1"` 又会接受以后的 0.1 各版，所以 README 建议用 `=` 钉住。
2. 先改仓库名，再发布，这样包里的 `repository` 从一开始就打得开。
3. 不推送分支，也不打标签：用户的答复没有说到推送。代价是 crates.io 页面上指向 `docs/` 的链接看到的是 `main` 上的旧文档，等 `next` 推上去并合进 `main` 才对。
4. ink-rs 与 eink-rs 已发布的版本不动，不撤回，也不标弃用。

## 备选与取舍

- **发一个空包占名：** crates.io 不欢迎只占名的包，对看到它的人也没有用。
- **直接发 0.1.0：** API 还在变，正式版本号会让人以为可以依赖它。
- **新建仓库：** 历史、issue 和旧链接都要另外处理。改名之后 GitHub 会把旧地址跳转过来。

## 方案

1. 改版本号、`repository` 和 README 的状态一节，单独提交。
2. `cargo publish --dry-run`。代码从上一次完整测试以来没有改动，不重跑。
3. `gh repo rename inkfish`，更新本地的 `origin`。
4. `cargo publish`，然后从 crates.io 拉下来编译一次。

## 结果

- `d48e1ab` 改版本号、`repository` 和 README。`cargo publish --dry-run` 通过。
- GitHub 仓库改名为 `inkfish`，旧地址 301 跳转到新地址；本地的 `origin` 已更新，两个 worktree 共用。
- `cargo publish` 成功。在一个新项目里从 crates.io 装下来，开全部特性，编译 README 里的例子通过。
- 没有推送分支，没有打标签。
