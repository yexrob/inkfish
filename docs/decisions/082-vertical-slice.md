# 竖切：新内核能不能撑起十万行会话

- 日期：2026-12-25
- 状态：已实施
- 提交：`57a34be` 至 `296f605`，在分支 `next`
- Brief：[next-chat-critique.md](briefs/next-chat-critique.md)

## 背景

[081](081-streaming-framework.md) 的第一步。Claude 提出的条件是：竖切若不比现状明显更好，就停下重写，改走增量。用户答复「都按照建议」。

## 决策

以下由 Claude 按用户的授权（「都按照建议」）决定。

1. 新内核先放在本仓库 `src/next/`，由不默认开启的 feature `next` 隔开。文本宽度表、输入解析、终端驱动直接用现有模块。竖切成立后随合仓搬进自己的 crate，不成立就删掉这个目录。
2. 范围五项：十万行会话、流式 Markdown、跨屏选择与复制、搜索、运行中切换 inline 与全屏。键位表、焦点作用域、浮层管理、主题只在设计里写明，竖切不做。
3. 验收按能力和帧时间，不重跑旧内核：
   - 五项能力各有测试，测试用终端模拟器读屏，不只看内部状态。
   - 应用代码里不出现高度估算、开窗、选择坐标换算。
   - 十万行会话在 200×50 的终端里，滚动一屏、流式追加一段的单帧（提交、布局、绘制、差分）p99 低于 8 ms。旧内核同类数字见 068：300 行表格 p50 4.58 ms。

## 备选与取舍

- 先拆出 text、terminal 两个 crate 再写内核：最终要这样拆，但竖切失败时白拆，还会把已获批准的 Windows FFI 文件挪位置。
- 复制现有模块到新 crate：两份宽度表和解析器会走样。
- 每个节点缓存画好的格子（Claude 在方案里提过的做法）：十万行 × 100 列 × 16 字节是 160 MB，滚动时还要处理跨页的格子。改为缓存每段文本的断行结果，可见行现画。

## 方案

主 agent 自己写，按层分提交：文本与格子 → 节点树与 hooks → 虚拟列表 → 选择与搜索 → 屏幕输出与 inline/全屏切换 → 驱动与示例。每层带测试。最后跑一次帧时间测量，请一个没有上下文的子 agent 挑示例的毛病，改完再收尾。

## 结果

**竖切成立，建议继续重写。** 五项能力都有读终端屏幕的测试：

| 能力 | 测试（`tests/next.rs`，另注明的除外） |
|---|---|
| 十万行会话 | `a_long_feed_opens_at_its_end_and_mounts_only_what_shows`、`only_the_end_of_a_long_feed_is_written_at_the_start` |
| 流式输出 | `text_streams_in_at_the_end_and_holds_still_when_read_above_it`；流式 Markdown 在 `tests/next_pty.rs` 里跑示例 |
| 跨屏选择与复制 | `a_selection_spans_screens_and_copies_the_source`、`text_at_the_edge_of_the_screen_can_be_selected_or_dragged_past`、`a_list_holds_still_under_a_pressed_button`、`a_long_selection_is_collected_in_steps`、`tables_are_copied_with_tabs` |
| 搜索 | `search_goes_up_from_the_window_and_wraps`、`matches_are_highlighted_across_a_wrap` |
| 运行中切换 | `final_items_enter_the_history_once_across_mode_switches`、`tests/next_pty.rs`、`tests/next_tmux.rs` |

示例的应用代码里没有高度估算、开窗和选择坐标换算。

**偏离方案。** 节点树、列表、选择、搜索和屏幕输出互相依赖，合成了一个提交，没有按层分开。评审后的改动见 [084](084-critique-fixes.md)。

**迁移 bingo 之前要先定的**：一个条目能不能先封存一部分。现在应用要把一条长回答拆成多个条目。

**没有验证的**：只在 tmux 3.6b 里用过，没有试 Ghostty、kitty、iTerm2、WezTerm、xterm 和 Windows Terminal；`tests/next_tmux.rs` 在没有 tmux 的机器上会跳过。

**帧耗时达标（在 084 之前测的）。** `cargo bench --bench next_frames --features next`，200×50，18,928 个条目（不少于 10 万行），各 2,000 帧。机器当时很忙，所以同时记墙上时间和本线程的运行时间：

| 场景 | 墙上 p50 / p99 | 线程 p50 / p99 |
|---|---|---|
| 向上滚一屏 | 0.231 / 0.703 ms | 0.230 / 0.412 ms |
| 流式追加四个字符 | 0.116 / 0.361 ms | 0.114 / 0.198 ms |

最早一次只记墙上时间，p99 为 10.8 和 13.2 ms，超过 8 ms；慢帧的位置每次都不同，线程时间里没有，是别的程序占了 CPU。

**流式输出时把 inline 窗口改窄会弄坏内容。** 在 tmux 里会多留或丢掉几行，原因和修复见 [083](083-inline-resize.md)。
