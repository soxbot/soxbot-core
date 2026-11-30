# TUI 对齐总账：pi / codex CLI ↔ soxbot

> **本文件是「呈现层对齐」的唯一总账**（业主 2026-10-20 指令：「输入输出、渲染全部朝 pi-agent 和
> codex cli 对齐，必须出一个好用的版本」）。ADR-023 / ADR-024 与
> [`cli-surface.md`](cli-surface.md) §6.3 描述**机制**，本文件描述**逐项差距与判定**。
>
> **判定口径**：
> - **对齐** = 行为与参照物等价（有依据）；
> - **有意偏离** = 与参照物不同且**已写明理由**（不是遗漏）；
> - **缺口** = 参照物有、我们无（或半成品）⇒ 进 §5 backlog；
> - **未验证** = 无本地源码/文档可核，不得当成「已对齐」。
>
> **参照物来源（可复核）**：
> - **pi 1.5.2**（2026-11-25 复核；原 1.3.0 已被升级覆盖，见 §0 注记）：本机
>   `~/.pi/agent/install/releases/1.5.2/node_modules/@earendil-works/`
>   （`pi-coding-agent/docs/*.md`；TUI 引擎真源 **`pi-tui/dist/*.js`（未压缩）** +
>   `pi-coding-agent/dist/modes/interactive/tui-renderer.js`）。
> - **codex-cli 0.146.0**：本机 `/Users/liangbo/.bun/bin/codex`（`codex --help`；`~/.codex/config.toml`）。
>   **TUI 内部实现无本地源码/文档 ⇒ 本文件里 codex 一栏只写可核实项，其余标「未验证」。**

---

## 0. 参照物版本注记（2026-11-25 核对）

> 本机 pi 已升级：`~/.pi/agent/install/releases/` 现为 **1.5.0 / 1.5.2**（总账正文引用的
> 1.3.0 目录已不存在）。下表 pi 列以 **1.5.2 本机源码/文档**复核，原 1.3.0 结论未被推翻。

## 1. 渲染模型与滚动

| 能力 | pi | codex | soxbot | 判定 |
| --- | --- | --- | --- | --- |
| 缺省模式 | `tuiMode` 缺省 **`fullscreen`**（备用屏 `?1049h`） | 备用屏；`--no-alt-screen` 切内联 | **`fullscreen`**（备用屏，自绘文档 + `leave_dump`）——**2026-10-21 翻转（ADR-024 D-60）** | **对齐** |
| 内联模式 | `tuiMode=regular` | `--no-alt-screen`（"preserving terminal scrollback history"） | `regular`（**显式 opt-in**：`--tui-mode regular` / `config.tuiMode`） | 对齐（三种入口都有内联档） |
| 内联档能力 | 输出进原生 scrollback；终端原生搜索/复制/回滚 | 同 | 同（`commit` + 活动区 `draw`；P0 已恢复） | 对齐 |
| 备用屏滚动 | 自绘文档 + 视口；`PageUp/Down`（留 4 行重叠）、`ctrl+home/end`、滚轮 | 未验证 | 同（`page_step`/`to_top`/`to_bottom`/滚轮） | 对齐 |
| 滚轮步长 | `WheelScrollAccelerator`：`auto` 档 `BURST_GAP_MS=5`/`GESTURE_GAP_MS=200`/`REFERENCE_GAP_MS=100`/`MAX_AUTO_LINES=6`；Alt ×5 | 未验证 | **逐参数 1:1 移植**（`scroll.rs`） | 对齐 |
| 「终端是否已加速」判据 | `macOS && !SSH` | 未验证 | **新增终端感知**：命知 kitty/Ghostty/VS Code/Alacritty/WezTerm/Hyper ⇒ 视为不加速（走自适应加速），其余保持 pi 原判据 | **有意偏离**（§4.2） |
| 滚动条 | `fullscreenScrollbar`：`auto`/`always`/`hidden`；`auto` = 溢出 && (**最近滚动过** \|\| **hover** \|\| **拖拽中**)；活动态（粗滑块）= hover \|\| 拖拽 | 未验证 | 同口径（P1 补齐 hover；`Moved` 上报改用 `Key::MouseMove`） | 对齐（P1） |
| 滚动条拖拽 / 点轨道 | `scrollScrollbarToPointer` + 拖拽抓握偏移 | 未验证 | 同（1:1 移植 `scrollbar_press`/`scrollbar_drag_scroll_top`） | 对齐 |
| 滚轮每事件成本（长文档） | — | — | **0.5–2.5 ms**（16075 行会话实测；P1 前 164 ms） | — |

## 2. 鼠标与选中

| 能力 | pi | codex | soxbot | 判定 |
| --- | --- | --- | --- | --- |
| 鼠标上报档 | 非多路复用 `?1000/1002/1003/1004/1006`；tmux/zellij/screen 去 `1003` | 未验证 | 同（`screen.rs` 1:1） | 对齐 |
| 指针 hover | `updateScrollbarHover`（滚动条可见性/活动态） | 未验证 | P1 起支持 | 对齐（P1） |
| 选中复制 | `fullscreenCopyOnSelect` 缺省 **true**；释放即复制（OSC 52 / 原生剪贴板） | 未验证 | 同（缺省 true + OSC 52；走渲染线程写出） | 对齐 |
| 选区反显 / 高亮 | 区间内逐 SGR 重申 `7m` | 未验证 | 同 | 对齐 |
| 双击选词 / 三击选行 | 有 | 未验证 | 同（500ms 连击窗 + 同词判定 1→2→3→1；`selectionGranularity` 按粒度整段扩展；连击释放保留选区 + copyOnSelect 照常复制） | 对齐（2026-12-04 backlog#8） |
| 拖到边缘自动滚动 | 有 | 未验证 | 同（50ms 节拍 / 每行，`y≤top⇒−1`、`y≥bottom⇒+1`，滚不动即停；主循环 tick） | 对齐（2026-12-04 backlog#8） |
| 右键粘贴 | 仅 Windows 且非 VS Code | 未验证 | 无 | 不适用（macOS 为主） |

## 3. 输入编辑与键位

| 能力 | pi | codex | soxbot | 判定 |
| --- | --- | --- | --- | --- |
| 键位可重绑定 | `~/.pi/agent/keybindings.json`（命名 action，如 `tui.altScreen.pageUp`）+ `/hotkeys`；1.5.2 全表 **90 项 action**（`docs/keybindings.md`），支持一键多绑（数组）与 `super` 修饰符 | 未验证 | **已实现（第一片）**（**#177 T2**，2026-11-09：`$SOXBOT_HOME/keybindings.json` **覆盖先行 + 默认表兜底**，键串 `ctrl+shift+f` 形态 → camelCase action **20 项**（转录/编辑器/滚动族），fail-closed 逐条定位到键串/动作名；两位一体见 `keymap.rs`/`keybindings.rs` + `docs/schema/config/keybindings-json.md`）；**残余**：① `/hotkeys` 是静态 `TuiHotkeys` 文案，不反映覆盖表；② action 面 20/90（聚焦主链路，其余族随功能扩展）；③ 无一键多绑/`super`；④ action 命名 camelCase（非 pi 点分）= 有意偏离 | **部分对齐（第一片；残余见 §6 backlog #1）** |
| 光标移动（左右/行首/行尾/上下历史） | `left/right`、`ctrl+b/f`、`ctrl+a/e`、`up/down` | 未验证 | 同（`ctrl+b/f` = 光标左右，pi `tui.editor.cursorLeft/Right` 的 emacs 别名） | 对齐 |
| 按词移动 | `alt+←/→`、`ctrl+←/→`、`alt+b/f` | 未验证 | **同**（`word_left_offset`/`word_right_offset`；词边界已升级 **UAX#29**（ASCII 面与 pi `Intl.Segmenter` 实测等价；汉字 run 归并成词——词典逐词单列后续 Issue，见 D-57 变更）） | 对齐（2026-12-04 backlog#9） |
| 删除：前向 / 按词 / 到行首行尾 | `delete`+`ctrl+d` / `ctrl+w`+`alt+backspace` / `alt+d`+`alt+delete` / `ctrl+u` / `ctrl+k` | 未验证 | **同**（`ctrl+u`/`ctrl+k` 是**逻辑行**口径，与 pi 一致；kill 连续按会**累积**进剪贴环） | 对齐 |
| yank / undo | `ctrl+y`（+`alt+y` 轮换）、`ctrl+-` | 未验证 | **同**（剪贴环上限 20；`yank_pop` 仅在紧接 yank 后生效；撤销栈上限 200，**连续字符输入合并为一个撤销单元**） | 对齐 |
| 换行 | `shift+enter`、`ctrl+j` | 未验证 | **同**（2026-10-20 backlog#1 收口） | 对齐（另见 §5.5：我们**主动启用**键盘协议以拿到它，pi 只被动解析 CSI-u） |
| 提交 / 打断 / 清空 / 退出 | `enter` / `esc` / `ctrl+c` 三态（复制选区→空=退出→非空=清空，即两步语义） / `ctrl+d`（空=退出、非空=前向删） | 未验证 | **同**（2026-10-22 M1：`ctrl+c` 两步语义 + `ctrl+d` 分流 `Key::CtrlD`；选区复制即清选区） | 对齐 |
| 挂起 / 外部编辑器 / 粘贴图片 | `ctrl+z` / `ctrl+g` / `ctrl+v` | 未验证 | **无**（图片走 `@<路径>` 附件） | 缺口（`ctrl+v` 中优先） |
| 折叠思考块 / 工具输出 | `ctrl+t` / `ctrl+o` | 未验证 | 同 | 对齐 |
| 思考档位循环 | `shift+tab` | 未验证 | 仅 `/thinking` 命令 | 缺口（低） |
| 模型选择 / 循环 | `ctrl+l` / `ctrl+p` / `shift+ctrl+p` | 未验证 | 仅 `/model`（`--models` 注释明示「暂无 Ctrl+P 循环」） | 缺口 |
| 排队追问 / 出队 | `alt+enter` / `alt+up` | 未验证 | 有排队机制；键位未见 | 部分缺口 |
| 复制消息 / 复制选区 | `ctrl+x`；`ctrl+c` 复制选区 | 未验证 | `/copy` + 选中即复制 | 部分缺口 |
| 跳转到上/下一条提问 | `ctrl+↑/↓`（`ctrl+shift+↑/↓`） | 未验证 | **无**（ADR-024 **D-31/D-32**） | 缺口（中优先） |
| **转录内搜索** | `ctrl+shift+f`（`tui.altScreen.search`）开框；`enter`/`ctrl+g` 下一个、`shift+enter`/`ctrl+shift+g` 上一个（均回绕）、`esc` 关；语料**跨行 + 空白折叠**、大小写不敏感；全部匹配 = 下划线 + `searchMatchBg`/`searchMatchText`，当前匹配 = 粗体+反显同色；选中项不在视口内 ⇒ 滚到「首行 − 视口高/3」 | 未验证 | **已实现（2026-10-20 backlog#2 第一片）**：`shell-tui/src/search.rs`（语料/匹配/索引缓存/高亮区间，纯逻辑）+ `tui_theme::search_sgr`（pi 同名 token）+ 会话层键路由与 3 行搜索框（覆盖文档窗口末 3 行） | **对齐（第一片）**；细节差异见 D-56 |
| 搜索框细节 | 框内**硬件光标**、`↑ Shift+Enter · ↓ Enter` 键位提示、可点击/hover 的上下按钮（鼠标导航） | 未验证 | **同**（2026-10-20 D-56 收口：光标进框、键位提示（窄框退化为裸 `↑/↓`）、按钮 hover 上色 + 点击导航；**按钮列区间与渲染同源**避免「看得到点不到」） | 对齐（残余见 D-56） |
| 搜索框的**查询字段编辑** | 完整 Input 组件（按词删/撤销/光标移动/placeholder） | 未验证 | **同**（2026-10-22 M2：查询字段换 `LineEditor` 同源——按词删/undo/kill ring/光标移动/框内反显光标（CJK 宽 2）/空查询 placeholder） | 对齐 |
| 半页 / 单行滚动绑定 | `tui.altScreen.halfPageUp/Down`、`lineUp/Down` | 未验证 | **无绑定**（仅 PageUp/Down、`ctrl+home/end`、滚轮） | 缺口（低） |

## 4. 呈现（块 / markdown / 主题 / 图片）

| 能力 | pi | codex | soxbot | 判定 |
| --- | --- | --- | --- | --- |
| 块驱动 + badge + 折叠 | 有（user/assistant/thinking/tool 块） | 未验证 | 有（`tui_document` + `tui_style`；`ctrl+o`/`ctrl+t` 折叠） | 对齐 |
| markdown 渲染 | 有（标题/列表/表格/引用/行内码/代码块 + 语法着色） | 未验证 | 有（含表格容错、CJK 不劈字、软折行） | 对齐 |
| markdown **结构口径**（2026-10-20 对齐） | H1 = 粗 + **下划线**、无前缀；H2 = 粗、无前缀；**H3+ 保留 `### ` 前缀**；引用 = `mdQuote` + **斜体**；`hr` **封顶 80 列** | 未验证 | **同**（旧实现按层级缩进 1/2/3 空格、H1 无下划线、引用无斜体、hr 满宽 ⇒ 本轮全部改 pi 口径） | 对齐 |
| **块间距**（段落/块后空行；2026-10-20 对齐） | `heading`/`paragraph`/`code`/`blockquote`/`hr` 之后补一空行，但下一个 token 是 `space`（源文本空行）时不补 ⇒ 不叠双空行 | 未验证 | **同**（结构块后置位 `pending_blank`，遇下一个非空行才落空行；源自带空行则清标志；`list`/`table` 后不补） | 对齐（普通**段落**的「段后空行」仍依赖源文本，见 D-58 附注） |
| 主题名 | `theme`：`dark`/`light`/`system` + 自定义 | 未验证 | 同（`dark`/`light`/`system`/`themes/<名>.json`） | 对齐 |
| 主题 token 面（**2026-10-20 机械复核**） | pi `dark.json` / `light.json` 全表 = **56 token + 8 vars**（含 `vars` 别名层） | 未验证 | **逐 token 一致**：`crates/cli/src/pi_theme.rs` vendor 两张表（别名按 `vars` 展开后 **0 差异**）；滚动条/搜索匹配色（`scrollbarTrack`/`scrollbarThumb`/`searchMatchBg`/`searchMatchText`）已在 P1/backlog#2 落地 | **对齐**（新增机械断言） |
| **配色漂移守卫**（2026-10-20 新增） | —（pi 是配色真源） | — | `scripts/check-pi-theme-drift.sh`：把 vendor 表与**已安装 pi** 的 `dark.json`/`light.json` 逐 token（展开别名后）比对；缺/多/值不一致 ⇒ **rc=1 fail-closed**；未装 pi ⇒ 打印 SKIP（不造假绿）。**变异验证**：改一个色值 ⇒ rc=1；还原 ⇒ rc=0 | 对齐 |
| **块 idiom（块的形态）**（2026-10-20 收口） | 无边框**背景盒**：`Box(paddingX=1, paddingY=1, bgFn)`（tool 块按 pending/success/error 换 `tool*Bg`）+ 块间 `Spacer(1)`；user 块 = `Markdown(padX=1, padY=1, {fg:userMessageText, bg:userMessageBg})`；thinking = `Markdown({color:thinkingText, italic:true})`（**无 bg**） | 未验证 | **同**：user = 背景盒（左 1 列 padding + 上下各 1 行块体空行 + 满宽 `userMessageBg`，**无 `❯`**）；thinking = 斜体 + `thinkingText`、**无 bg/无 badge**；tool 块 #136 TUI-4 起即 `Box(1,1,bg)` + `bold(toolTitle)`（无 badge）；流式（未提交）块同步去 badge | 对齐（D-58 收口）。**保留差异**：思考**时长**只在 `ctrl+t` 折叠标签显示（pi 无）、标签文案本地化 `思考`；`NO_COLOR` 降级档回落 badge 形态 |
| **超宽行折行义务**（2026-10-21 缺陷修复；Epic #112） | pi 的 `Markdown` 组件自行按宽度折行；fullscreen 另有 `?7l`（禁自动换行）兜底 | 未验证 | **同**：`render_committed_block_colored` 的两条**文本保真**分支（非 markdown 普通行、代码块行）改为 `wrap_if_overwide`——行宽合规 ⇒ **逐字节原样**，超宽 ⇒ SGR-aware `wrap_ansi` 折行；已着色/预铺满 bg 的行**不动** | 对齐（D-59）。**缺陷根因**：`is_markdown_line`/`has_inline_marker` 对「前导空格 + 无标记的普通行」均 false ⇒ 旧兜底分支原样 `push` ⇒ 超宽行在 **regular（autowrap 开）由终端自己折行**：行尾多出换行 + 内容错位 + 块间幻影行 |
| 终端原生配色探测 | OSC 10/11/4 + DA1（`theme=system`） | 未验证 | 同 | 对齐 |
| 图片呈现 | `terminal.showImages`、`terminal.imageWidthCells`、`terminal.images`（kitty/iterm2/auto/false） | 未验证 | **无内联图片**（输入侧支持 `@图片`，呈现侧未做） | **缺口（中）** |
| 退出转写 | `fullscreenExitOutput`：`transcript`（缺省）/`resume-hint` | 未验证 | 备用屏 `leave_dump` dump transcript（≈ `transcript`）；**无 `resume-hint` 档** | 部分缺口（低） |

## 5. 有意偏离清单（≠ 缺口，需在建档处写明）

### 5.1 缺省模式取值（**已裁定：2026-10-21 翻转为 `fullscreen`**）

**事实**：pi / codex 缺省都是备用屏（pi `tuiMode` 缺省 `fullscreen`；codex 缺省备用屏 + `--no-alt-screen` 切内联）。
soxbot 曾长期缺省 `regular`（业主 2026-10-08 / 2026-10-18 两次裁定，理由：「备用屏无原生回滚 + 自绘滚动不跟手 + 无法检索转录」）。

**裁定（2026-10-21，业主「开始 A」⇒ 翻转，ADR-024 **D-60**）**：**缺省翻成 `fullscreen`**（与 pi / codex 一致）；
`regular` 降为**显式 opt-in**（`--tui-mode regular` / `config.tuiMode`，终端原生 scrollback 能力仍在）。依据（原定为翻转触发点的两条**均已满足**）：

1. **屏内搜索已落地**：`ctrl+shift+f` + `enter`/`shift+enter` 跳转 + 框内光标/可点按钮（D-31/D-56）⇒
   「备用屏无法检索转录」不再是事实（旧口径里的「净损失」消失）。
2. **滚动已跟手**：滚轮每事件 **0.5–2.5 ms**（P1 后；PTY 8/8 有反应）——原 164 ms。
3. **选中即复制**（OSC 52，缺省 true）与 **退出 dump transcript**（`leave_dump`）均已对齐 ⇒ 退出后终端原生搜索/复制照常可用。

**未知值口径（D-60 裁定 A）**：`config.tuiMode` 的未知值**落缺省值**（不再特判回 `regular`）；`--tui-mode 乱写` 仍解析期 fail-loud。

**回退**：`args.rs::TUI_MODE_DEFAULT` 改回一行；或用户单次用 `--tui-mode regular` / `config.tuiMode`。

**已知残余**（不阻塞本裁定）：~~空文档（无任何块）时 `ctrl+shift+f` 的搜索框**画不出来**~~
——**2026-10-22 M1 已修复**（窗口不足时尾部补空行至 `box_lines.len()`；守卫 + 变异验证，见总账 §6 backlog#10 销项）。

### 5.2 终端感知的滚轮加速判据

pi 的 `terminalAcceleratesWheel()` 只判 `macOS && !SSH`，隐含「本地 macOS 终端会替应用加速滚轮」。
该假设对 Terminal.app / iTerm2 成立，但对 **kitty / Ghostty / VS Code / Alacritty / WezTerm / Hyper**
不成立——它们在鼠标上报模式下每个档位只发一个事件，于是 `auto` 档恒 1 行/事件。
soxbot 因此**有意扩展**判据：命知上述终端 ⇒ 走 pi 的自适应加速器（孤立一格仍 1 行，快速连滚最多
6 行/事件，参数与 pi 同）；**其余终端行为与 pi 完全一致**。依据见 §1 与 2026-10-20 P1 台账。
> 保留 pi 原判据的理由：pi 的语义是「终端已加速」⇒ 我们再加一遍会双倍加速、手感发飘；
> 只有**确定终端不加速**时才启用，避免回归。

### 5.3 内联档不做自绘滚动

`regular` 档不参与文档视口/滚动条/选区（键落 `apply_key` ⇒ 无动作），回滚交给终端原生机制。
这与 pi `tuiMode=regular` 的口径一致（pi 的内联档同样没有自绘视口）。

### 5.4 其它

- 无 GitHub Actions / CI pipeline（铁律 R1）；门禁一律本地脚本（`scripts/gate.sh`）。
- 提交身份固定，禁止 Co-authored-by（铁律 R2）。

### 5.5 主动启用键盘协议（拿 `shift+enter`；pi 只被动解析）

pi 的 `pi-tui/dist/keys.js` **解析** CSI-u（含注释「When Kitty protocol is active, alt+enter comes as CSI u」），
但 grep 不到它推送键盘增强标志（`CSI > 1 u`）的地方 ⇒ 它只**被动**容忍。传统编码下 `shift+enter` 与 `enter`
都是 `\r` ⇒ 不启用协议就无法区分。

**所以本仓进屏主动推送 `KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES`**（`CSI > 1 u`）、退屏弹出（`CSI < 1 u`）：

- **只开 disambiguate**（不开事件类型、不把全键转义）：普通 `enter` 仍是 `\r`；`esc` 变 `CSI 27u`、`ctrl+字母` 变
  `CSI {cp};5u`——crossterm 0.29 **全部解回原 `KeyCode` + modifier**（已有单测守卫 `backlog1_shift_enter_is_newline_not_submit`）。
- **不查询终端能力**：crossterm 的 `supports_keyboard_enhancement()` 要写查询串并读应答，会与输入线程抢 stdin
  （P0 刚根除的那类竞争）⇒ 直接推送，不支持的终端忽略未知 CSI。
- **逃生开关** `SOXBOT_NO_ENHANCED_KEYS=1`（一键回退旧行为），已 PTY 验证。
- PTY 实测：启动出现 `CSI > 1 u`、退出出现 `CSI < 1 u`；`ESC[13;2u` ⇒ 输入框长高一行（插换行、**不提交**）；
  传统 `ab`/`\r` 与 CSI-u 形式 `ESC[99;5u`（Ctrl+C）均正常。

## 6. backlog（按优先级；每项进 Issue 后单独走轨道）

1. ~~**键位可重绑定**~~（**#177 T2 已落地（2026-11-09）**：`$SOXBOT_HOME/keybindings.json` 覆盖先行 + 默认表兜底、20 项 action、fail-closed——见 §3 键位行；ADR-024 **D-64**）。**残余**：① `/hotkeys` 显示面仍是静态文案（`TuiHotkeys`），未按覆盖表如实显示（pi 的 `/hotkeys` 语义 = 列出**当前生效**快捷键）；② 覆盖面差距——pi 1.5.2 键位表 **90 项 action**（含 `app.*` 应用族 / `tui.select.*` 选择器族 / 会话族 / 树导航族，pi `docs/keybindings.md` 全表），本仓 20 项聚焦转录/编辑器/滚动族，新增 action 随功能扩展逐批登记；③ pi 支持一键多绑（数组，如 `["ctrl+shift+t","alt+shift+t"]`）与 `super` 修饰符，本仓单值。待小批收口。
2. ~~**转录内搜索**~~（2026-10-20 已落地；含 D-56 的框内光标/键位提示/可点 hover 按钮）；~~查询字段编辑能力~~（**2026-10-22 M2 已落地**：查询字段换 `LineEditor` 同源，见 §3 搜索框行）。
3. ~~编辑能力补齐：按词移动/删除、`ctrl+u`/`ctrl+k`、yank/undo~~（**2026-10-20 已落地**，见 §3）；~~`ctrl+c` 两步语义、`ctrl+d` 空编辑器退出~~（**2026-10-22 M1 已落地**）。
4. 主题 token 补齐：~~滚动条色走主题~~（已落地）、~~自定义主题 `vars` 别名层~~（**2026-10-22 M3 已落地**：与内建表同走 `resolve_var`，链式 + 环检测，fail-loud；短名路径值域仍严格 6 位 hex，未定义引用统一报 `BadColorValue`）。
5. ~~模型选择/循环键位（`ctrl+l`/`ctrl+p`）、思考档位 `shift+tab`~~（**2026-12-06 已落地**：`ctrl+l`=选择器（/model 同路径）、`ctrl+p`/`ctrl+shift+p`=循环（models.json 字典序稳定 + wrap + 全量校验落盘）、`shift+tab`=思考七档循环；提交 `ed4de30`）。
6. ~~提问跳转（`ctrl+↑/↓`，ADR-024 D-32）~~（**2026-12-06 已落地**：渲染期 User 块锚点 + 严格前/后最近定位，含 `ctrl+shift+↑/↓` 变体；提交 `ed4de30`）；半页/单行滚动绑定——**动作槽已开**（`halfPageUp/Down`、`lineUp/Down` 四 action 可经 keybindings.json 绑定；pi 缺省同为 None，键位待业主定）。
7. 内联图片呈现（`terminal.images` 等价物）；`fullscreenExitOutput=resume-hint` 档。
8. ~~双击选词/三击选行、拖到边缘自动滚动（ADR-024 D-41/D-42）~~（**2026-12-04 已落地**：ClickTrack 连击 500ms + 粒度扩展 + 连击释放保留选区/复制 + 50ms 自动滚动；提交 `b992bf2`）。
9. 中文**按词**切分——**2026-12-04 部分收口**（业主裁定 A）：按词切分升级 **UAX#29**（ASCII 面与 pi 逐字节等价、汉字 run 归并成词；提交 `b992bf2`）；**按词典逐词**（pi `Intl.Segmenter` 的 ICU 词典）单列后续 Issue。

10. ~~**空文档时搜索框画不出来**~~（**2026-10-22 M1 已修复**：窗口不足时尾部补空行至
    `box_lines.len()`，doc 区屏幕高度 ≥3 恒成立 ⇒ 空文档 `ctrl+shift+f` 必见搜索框；守卫
    `f1_search_box_renders_on_empty_document` + 变异验证）。

## 7. 验收口径（本域改动一律照此）

- **单测守卫**：纯逻辑（滚动步长/加速/滚动条几何/可见性/主题解析）必须有单测；**回归类改动必须
  做变异验证**（把修复掐掉 ⇒ 守卫变红）并在台账写明。
- **PTY 端到端**：涉及终端行为的改动（鼠标/滚动/渲染模式）必须用 PTY 跑真机二进制对比
  「改前/改后」或「参照物/我方」的量化差异（如 P1 的 164ms → 0.5–2.5ms、1.0 行 vs 3.0 行）。
- **文档同步**：机制变化更新 ADR-023/024 + `cli-surface.md` §6.3；差距判定更新本文件。
- **长文档性能实测（backlog#2 教训）**：涉及「全文档扫描」的新功能必须用**真实规模**（≥16k 行）测一次：
  搜索首版每个匹配都从头扫 `spans` ⇒ 单字符查询 release **4.6s**（`e` 7.4s）；改单调游标后 **1.8ms**、
  端到端单键延迟 **9.8ms**。守卫 `search::tests::many_matches_stay_linear`（极宽松 2s 上限，专抓二次复杂度回归）。