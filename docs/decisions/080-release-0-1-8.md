# 发布 0.1.8

- 日期：2026-11-29
- 状态：已实施
- 提交：`3c0de78` chore: release 0.1.8
- Brief：无，主 agent 自己做

## 背景

[077](077-wrap-break-space.md) 修了折行处多出的空格，[078](078-tint-and-rows.md) 加了格子的底色覆盖与带折行标记的行，[079](079-state-offtree-controls.md) 加了 `State` 的同一性、渲染当中的树外渲染、context 快照、文字里控制字节的拆分。bingo 的选区（它的决策 0194）与 eink-rs 0.4.0 等着 crates.io 上的这一版。

用户在 2026-11-29 给了两句授权：「ink-rs  eink-rs 都可以随时改+发版」，以及「eink-rs和ink-rs 如果有不合理的 你也可以顺便发版， 以及如果你有觉得应该加的feature」。

## 决策

- 用户定：这两个库可以随时改、随时发版（上面两句）。本仓库 CLAUDE.md 里“推送要用户同意”由这两句覆盖到这一次的推送、标签与 `cargo publish`。
- 以下由 Claude 按这份授权和 [076](076-release-0-1-7.md) 的先例定：
  - 发 `ink-rs` 0.1.8。`ink-rs-macros` 自 v0.1.7 没有改动，维持 0.1.1。
  - 升补丁版本：公开 API 的改动是新增（`Styled::tint_color`、`Styled::tint_inverse`，`render_to_rows`、`Row`、`Soft`，`State` 的 `PartialEq`、`Eq`、`Hash`、`Debug` 与 `try_get`，`Scope::contexts`、`ContextSnapshot`），现有的签名不变。
  - 行为的两处变化写进这条记录，下游升级时对照：折行处的续行不以空格开头（077）；legacy 文字里的每个控制字节是单独的按键事件（079）。
  - 发布之前用本地的 main 跑 eink-rs 的全量测试，看这两处变化打到哪里。
  - 顺序同 076：本地全量、`cargo publish --dry-run`、推送 main、等 CI、打 `v0.1.8` 标签、`cargo publish -p ink-rs`。

## 备选与取舍

- **升到 0.2.0：** 两处行为变化是修正；0.x 下新增 API 不要求升次版本，升了的话下游不改依赖要求拿不到这一版。
- **控制字节的拆分放到下一个次版本：** bingo 为它写了四十多行绕路的代码，eink-rs 的 `Composer` 的测试在新行为下通过；不等。

## 方案

主 agent 自己执行：

1. 升版本号和 `Cargo.lock`，单独提交。
2. fmt、两套 feature 的 clippy、全量测试、`cargo doc`、`cargo publish --dry-run -p ink-rs`。
3. 推送 main，等 CI。
4. 打 `v0.1.8` 标签并推送，`cargo publish -p ink-rs`。
5. eink-rs 的依赖升级放在它的发布记录 038 里。

## 结果

- `3c0de78` 升版本号，排在本记录之后。
- 发布之前用本地的 main 跑了 eink-rs `--workspace --all-features` 的测试：一个失败，`tests/select.rs` 的 `row_markers_keep_their_gaps_beside_wrapped_labels`，它的期望值记着 077 修掉的续行行首空格；`Composer` 的测试在控制字节拆开之后通过。
- 本地（`3c0de78`）：fmt、两套 feature 的 clippy 通过；默认 feature 1421 个、`--no-default-features` 1386 个测试通过；`cargo doc` 带 `-D warnings` 通过；`cargo publish --dry-run` 通过。
- 推送 main（`432c5ed..3c0de78`），CI 运行 46215166037 的 7 个 job 通过。
- `v0.1.8` 轻量标签打在 `3c0de78` 并推送。
- `cargo publish -p ink-rs` 第一次没有成功：crates.io 答 `403 Forbidden: authentication failed`，带代理与不带代理各试一次，结果相同。`~/.cargo/credentials.toml` 里的 token 写于 2026-08-26，0.1.7 用它发布成功；主 agent 的推断是它过期了。用户给了新的 token，`cargo login` 之后在 `3c0de78` 的检出（一个临时的 worktree）上 `cargo publish -p ink-rs` 发布 0.1.8。`ink-rs-macros` 维持 0.1.1。
- eink-rs 升级依赖放在它的记录 038 里。
