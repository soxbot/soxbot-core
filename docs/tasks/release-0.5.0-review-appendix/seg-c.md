# soxbot 0.5.0 发布门评审 — 分段 C（TUI/模板/键位/契约文档面）

- 评审者：分段 C 独立评审（非实现者）
- 范围：`crates/shell-tui/src/keymap.rs` + `crates/cli/src/keybindings.rs`（#177）、`crates/core/src/templates.rs`（#177 T1）、`crates/cli/src/tui_session.rs` 模板分发第四级与补全面（#173 M2 + #177）、`crates/core/src/agent/contract.rs`（#179/#180）+ `docs/schema/protocol/` 抽查
- **结论：有条件通过**（无 B 级；2 项 M 建议合入前修——契约文档失真与歧义遮蔽，其余 m/n 可随批）

## Findings 表

| # | 级别 | 文件:行 | 问题 | 证据 | 影响 | 建议 |
|---|------|---------|------|------|------|------|
| C1 | M | docs/schema/protocol/messages.md:123 | `last_run_state` 文档值域与实现不一致 | 文档：`{running, succeeded, failed, cancelled, interrupted}`；实现 `run_state_to_wire`（runtime/src/state.rs:44-50）复用 `RunState::as_str`（core/src/session/model.rs:81）产出 **`"completed"`**，且可能产出文档未列的 **`"queued"`**（model.rs:79） | 按 `proto RunStatus::SUCCEEDED` 语义阅读文档的集成方永远等不到 `succeeded`；机器判定字段文档失真。协议文档自称「真相源=.proto；本文给集成方语义」，此节恰是集成判定面 | 二选一对齐：改文档为 `completed`+`queued`，或 wire 层做 `completed→succeeded` 映射；发布门前必须消除 |
| C2 | M | crates/cli/src/tui_session.rs:4598-4603 | 模板 `Ambiguous` 被原技能错误遮蔽 | 第四级 `Err(_)` 臂只回显技能错误 `e.message(...)`；`templates.find` 的 `Ambiguous{candidates}`（templates.rs:114-117，注释承诺「不猜、不静默」）被整体丢弃 | user+workspace 同名模板（注册告警 2656-2666 行只查内建/技能/自定义，不查模板跨层重名）⇒ 模板彻底不可用且报错误导为「技能未命中」，违反 templates.rs 自钉的「歧义报错」契约 | `Err(TemplateLookupError::Ambiguous{..})` 单独成臂回显 candidates；或注册期补模板跨层重名告警 |
| C3 | m | crates/cli/src/tui_session.rs:4594-4597 | 模板填输入框走 `clear()` + 逐字符 `insert()`，绕不开两个既有过滤 | ① IME 启发式（shell-tui/src/input.rs:483-491）：紧密循环内 <80ms 的连续空格被判「IME 重复」**静默吞掉**——模板含双空格即被压成单空格；② 控制字符过滤（input.rs:481-482）——模板中 `\t` 被静默丢弃；③ `clear()` 不压撤销快照（input.rs:580-586），填充前的草稿 undo 不可恢复 | 填入内容与模板正文不一致且无提示（违反本项目「不静默」总基调） | 改用现成的 `set_text()`（input.rs:596，整体替换、无启发式），或为程序化填充加 bypass 参数 |
| C4 | m | crates/cli/src/tui_session.rs:5484-5495 | 测试自称「经 core 单一真源」实为假：生产路径 0 调用 `expand_args` | 分发臂实际用 `expand_custom_template`（4591 行，trim 参数 + 无占位追加）；`core::templates::expand_args`（templates.rs:131-133）全仓仅测试引用 = **死代码**；两套实现语义分叉（`expand_args` 不 trim、`None→""`）无测试守护 | 「单一真源」注释失真；未来改 core 版 cli 不跟随 | 分发臂改调 `expand_args`（或删 core 版并在文档写明 cli 版为真源）；测试改测真实调用路径 |
| C5 | m | crates/shell-tui/src/keymap.rs:219 | 哨兵 `Char('\0')` 与用户可绑键同键空间 | `from_crossterm` 把集外码（F(1)/BackTab…）归一为 `Char('\0')`（219 行）；而 `KeySpec::parse` 接受单字符 NUL（193 行 `(Some(ch), "")` 分支）⇒ 用户可声明绑定 `"\u{0}"`，此后**所有**集外物理键都命中该动作 | fail-closed 缺口（构造面唯一但组合可达）；测试 tc_t2_8 反而把哨兵当行为钉板 | 哨兵改用 `KeyCodeSpec` 新变体（如 `Unmapped`）或 lookup 前过滤；parse 拒绝 NUL |
| C6 | m | crates/shell-tui/src/keymap.rs:173 vs 204-205 | `shift+<字母>` 绑定在多数终端永不匹配 | parse 侧码 `to_ascii_lowercase`（173 行 → `Char('f')`）；from_crossterm 原样保留事件字符（205 行）。legacy 终端 shift+f 报 `Char('F')`（常无 SHIFT 位）⇒ 精确三元组匹配失败；kitty 协议终端才报 `Char('f')+SHIFT` 可命中 | 默认表里 `newLine = shift+enter` 已注明「仅区分型终端可达」（backend.rs:216-219），但字母 shift 绑定无任何文档/归一说明 | 文档注明终端前提，或匹配侧做大小写归一（仅当 SHIFT 位存在时） |
| C7 | m | crates/core/src/agent/contract.rs:73-80 | #180 B3 降档台账行在本层零测试 | `CtrDegradeSummary` 渲染分支的唯一保护是编译期可达性；contract.rs 两个测试构造器 `degrade_count` 恒 0（376、502 行），无断言「降档 1 次 ⇒ 契约含 ↻ 行」的用例（run.rs:4144 等只测 report 字段） | 契约呈现面回归（文案键改名/分支反转）无红灯 | 补一条 `degrade_count=1` 的 build_contract 断言 + 一条 `retry_elapsed_ms>0` 的 CtrRetryElapsed 断言（62-69 行同样裸奔） |
| C8 | n | crates/cli/src/tui_session.rs:5486-5490 | 断言判据写错成恒真 | `assert!(v3.iter().all(|c| c.insert != "/model2"), "内建 model 占位后模板不再注入同名候选")` ——应为 `!= "/model"`。且直调 `commands_for` 绕过 `complete_with` 的 insert 去重（slash.rs:573-576），模板 `model` 候选实际**在** v3 中（生产靠 complete_with 兜住） | 「内建占位挡重」在该测试内未被验证；挡重真源只剩 complete_with 一道，测试给了虚假信心 | 改判据为 `!= "/model"` 并改为经 `complete_with` 走全链路 |
| C9 | n | crates/cli/src/keybindings.rs:52-54 | `bindings` 非对象复用 `KbReasonRootNotObject`，定位文案误导 | 错误在 `bindings` 字段而非顶层，文案却按「顶层非对象」渲染；测试 164-165 行默认了这条文案 | 用户排障指向错误层级 | 新增 `KbReasonBindingsNotObject` 文案键 |
| C10 | n | docs/schema/config/keybindings-json.md:29 | 「JSON 对象语义下键天然唯一，无重复面」不准确 | `KeySpec::parse` 对修饰符与码做大小写归一（keymap.rs:166、173）⇒ `"CTRL+F"` 与 `"ctrl+f"` 是两个 JSON 键、同一 `KeySpec`，后条静默替换前条 | 文档与代码镜像不一致（按文档自定规则「不一致须修镜像」） | 文档补一句「大小写变体视为同键，后条胜」 |
| C11 | n | crates/core/src/templates.rs:53、68、86 | 发现错误文案硬编码 `Lang::Zh` | TUI 错误面其他输出统一走 `tui_style::lang()`（tui_session.rs:2652 消费时也不经 lang 层） | 与全仓 i18n 口径不一致（contract 恒 zh 有判例背书，templates 无） | 错误延迟渲染（存 Key+args）或经 `resolve_lang` |

## 面评（TUI/模板/键位/契约面）

1. **键位面（#177 T2）整体是本段质量最高的部分**：覆盖先行、默认表兜底的单点接入（backend.rs:144-158，只对键事件生效、鼠标/paste 不参与）；精确三元组匹配语义与 `translate_event` 臂序一致；keybindings.rs fail-closed 矩阵完整（坏 JSON/顶层/bindings/键串/动作名/值类型逐条定位、多错并存全量回显，main.rs:1384-1392 exit 1 不静默回默认表）。动作集是封闭枚举 → **键位注入面不存在**（绑不出任意命令执行）。keymap 穷举测试（tc_t2_7：20 动作 parse↔to_key 回环逐臂；tc_t2_8/9：命名键 + 集外回落）是真穷举非抽样。遗留缺口是 C5 哨兵碰撞与 C6 shift+字母环境依赖。
2. **模板面（#177 T1）安全设计正确，呈现面有暗坑**：命中后**填输入框不自动发送**（4589-4597 注释与实现一致）是与 M2 注入语义的正确分界——工作区级恶意模板最多污染输入框，无代码执行、无自动外发；`valid_command_name` 值域收紧 + 重名四级挡重 + 注册期冲突告警齐备。但「填入」实现走了带 IME 启发式的逐字符路径（C3，双空格吞字），且 core/cli 两套 `$ARGS` 展开实现分叉、「单一真源」名不副实（C4）；跨层同名模板的 Ambiguous 在分发臂被静默遮蔽（C2），是本段唯一一处违反「不猜、不静默」自钉契约的点。
3. **分发第四级优先级与测试**：skill→custom→template 三级 fallback 顺序正确；`custom_fallback_lookup` 对技能 `Ambiguous` 不落 custom（不静默换源）有专测。但补全面模板候选只挡了技能/自定义两层（tui_session.rs:1213-1219），内建占位靠 `complete_with` 的 insert 去重兜底——链路成立，只是对应的「挡重」测试断言写错成恒真（C8），等于无守护。
4. **contract.rs（#179/#180）呈现语义诚实**：重试台账含成功轮（不静默「重试出来的成功」）、`retry_elapsed_ms` 0 不写行、降档与重试分列（ADR-041「换参≠重发」在呈现面落地）、#134 回归测试钉死 `final_answer` 不取 `final_text`。M1b 事件契约 `to_journal`/`from_journal` 构造/解码**双侧同闸**（写侧校验 + 读侧回环 `ev.to_journal()?` 再验）是教科书式 fail-closed，负例覆盖 position=0/空白问/4 问/未知 kind/缺字段/非字符串项。缺口仅在降档与退避耗时两条新行的呈现测试（C7）。
5. **协议文档抽查（messages.md）**：抽 StateSnapshot 一条即发现值域失真（C1）；同节其余断言（`session_status` 未知值按 active、两臂深度、`next_cursor` 空页语义、GetMessages limit 0⇒100/上限 500——runtime/src/state.rs:19-21、78-80）与实现逐条相符，`AgentSpawned/AgentMessage/AgentCompleted`「只定义不产生」与 proto reserved 位及 negotiate.rs:549 白名单一致，未再发现第二处失真——但 C1 恰落在机器判定字段上，权重需按发布门标准放大。

## 抽查测试真实性结论

| 测试 | 位置 | 结论 |
|---|---|---|
| keymap 穷举（tc_t2_7/8/9） | keymap.rs:393-507 | **真实**：20 动作逐臂回环 + 14 命名键归一 + 集外哨兵，非抽样；但哨兵本身被当行为钉板（C5），穷举反而锁死了错误语义 |
| keybindings fail-closed（tc_t2_9/10/11） | keybindings.rs:113-178 | **真实**：六类非法形态 + 读盘双路径（合法/目录占位）+ 多错全量；唯 `bindings` 非对象的定位文案断言沿用了误导键（C9） |
| 模板分发测试（t177_template_candidates_behind_all_three_levels / custom_template_args_expansion / custom_fallback_lookup_semantics） | tui_session.rs:5417-5512 | **半真**：四级优先级前两个断言真实有效；第三断言恒真（C8）；`custom_template_args_expansion` 测的是生产真函数（expand_custom_template）✅，但 `t177_template_expand_via_core` 名为钉板 core 真源、实为死代码测试（C4） |
| contract 台账（tc_ac8_*/tc_t5_*） | contract.rs:348-470 | **真实但欠新行**：重试/风险注记/失败定性覆盖扎实；#180 降档行与 #179 退避耗时行零断言（C7） |

## 结论与建议

- **合入前修**：C1（协议文档值域二选一对齐）、C2（Ambiguous 显臂）。两项都是「契约说了 A、系统做 B」形态，正是发布门要拦的类型。
- **建议随批**：C3（改 `set_text` 一行级修复）、C4、C7、C8；n 项可进 backlog。
- 正面确认：键位注入面不存在、模板无自动发送、M1b 事件契约双侧同闸、keymap 穷举测试真实——本段无安全级问题，问题集中在「呈现/文档与实现的一致性」。
