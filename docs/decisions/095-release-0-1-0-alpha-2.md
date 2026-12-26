# 发布 inkfish 0.1.0-alpha.2

- 日期：2026-12-26
- 状态：已实施
- 提交：`3dc9621` chore: release 0.1.0-alpha.2
- Brief：无，主 agent 自己做

## 背景

crates.io 上的 `0.1.0-alpha.1` 有一个 bug：Windows 上全屏应用结束后，终端还在上报鼠标，见 [093](093-next-becomes-main.md)。README 也有了动图，见 [094](094-readme-recordings.md)。Claude 建议发 `0.1.0-alpha.2`。

`a7330f1`（动图那次改动）的 CI 有 7 个任务，过了 6 个。`test (macos-latest)` 重跑到第三次还是没分到机器，一步都没执行。这一组在本机（macOS arm64）上跑过，测试和 clippy 都通过。Claude 把这些告诉用户，问 `main` 要不要快进、新版要不要发。用户答复：「快进 发」。

## 决策

用户定：不等缺的那个任务，`main` 快进到 `a7330f1`；发布 `0.1.0-alpha.2`。

Claude 定怎么做：

1. 先快进 `main`，再发布。crates.io 页面上的动图取自仓库的默认分支，`main` 上得先有。
2. 改版本号的提交在发布成功之后才推，免得首页让人安装一个还不存在的版本。
3. `0.1.0-alpha.1` 不撤回。撤回会让已经锁定它的新项目装不上，用户也没有说到这件事。
4. 不打标签，和上次一样。

## 备选与取舍

- **等 macOS 任务通过再发：** 更稳，但不知道要等多久。从 `alpha.1` 到现在，库的代码只有 `5be7079` 和 `80922eb` 两处改动，都在 CI 的三个系统上通过了。

## 方案

1. `main` 快进到 `a7330f1`，确认首页的两张图。
2. 改版本号和 README 里的版本，单独提交。
3. `cargo publish --dry-run`，看打包的文件。代码从上一次完整测试以来没有改动，不重跑。
4. `cargo publish`，然后从 crates.io 拉下来编译一次。
5. 推送 `next`，快进 `main`。

## 结果

- `main` 快进到 `a7330f1`，首页的两张图都能完整取到。
- `3dc9621` 改版本号和 README。`cargo publish --dry-run` 通过，开全部特性。
- 试发时提示 `Cargo.lock` 里的 `serde` 1.0.229 已被撤回，它是 `syntect` 带来的。用这个库的项目不看我们的 `Cargo.lock`，会解析到 1.0.230，编译通过。锁文件这次没有动。
- `cargo publish` 成功。在一个新项目里从 crates.io 装下来，开全部特性，编译 README 里的例子通过。
- crates.io 页面上的图片地址指向默认分支。GitHub 偶尔对它们返回 503，再取就好。
