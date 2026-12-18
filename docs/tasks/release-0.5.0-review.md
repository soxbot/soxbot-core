# 0.5.0 发布门 — MANUAL 独立评审报告（汇编）

- **评审方式**：按 0.4.0 判例「评审者 = 独立子代理（非实现者）」——`soxbot -p` 真实模型独立会话 × 3 段并行（A: provider/重试/降档｜B: 委派/压缩/工具治理｜C: TUI/模板/键位/契约文档）。
- **评审基线**：HEAD = `d89ad1a`（批次 `v0.4.0..HEAD`）。
- **分段报告原文**：评审会话产出 `seg-a.md` / `seg-b.md` / `seg-c.md`（评审者独立撰写，本文只汇编结论与跨段归并，原文以 /tmp/r050/ 归档为准）。
- **汇编者**：实现者侧（逐条转写，未删改 finding 内容与级别）。

## 总结论

**有条件通过——无 B 级；8 项 M 建议合入前修**（A 段 2、B 段 4、C 段 2），另有 m/n 级约 20 项可随批或进 backlog。抽查测试真实性：A 段 3/3 真实、B 段 4 项中 2 项本轮复核 + 2 项沿用旧稿结论、C 段 4 项中 3 真实 1 半真（C8 恒真断言）。

> 发布门判据「MANUAL 步完成且无未决 finding」**尚未满足**——8 项 M 需修复并复核后方可进入版本抬升 + tag。

## M 级 finding 汇总（合入前修）

| # | 段 | 一句话 | 位置 |
|---|---|--------|------|
| A1 | A | `saw_reasoning` run 级跨轮不清零 ⇒ 后续轮零载荷截断被误判「仅推理」触发无效降档 | core/agent/run.rs:599 |
| A2 | A | `use_reasoning=false` 时降档链空转（请求恒 Off，重发结果相同） | core/agent/run.rs:600 |
| B1 | B | **delegate 拦截臂不查可用集**：角色裁减/`-xt` 只过滤 prompt/tools，盲调 `delegate` 仍真实派生（advisor 判例是先查 `advisor_active`） | core/agent/run.rs:683-686 |
| B2 | B | promote 注入降级定义（DeferredEntry 丢 parameters_schema，promote 回注空 schema） | core/tools/registry.rs:893-960 |
| B3 | B | Disabled 档执行面无检查（盲调被禁内建工具仍真实执行） | core/tools/registry.rs:697-716 |
| B4 | B | `params_for` 仅-model 精确条目永不命中（合法配置静默无效，文档承诺 ≠ 实现） | runtime/config.rs:248-256 |
| C1 | C | 协议文档 `last_run_state` 值域失真（文档 succeeded/无 queued；wire 实发 completed/queued） | docs/schema/protocol/messages.md:123 |
| C2 | C | 模板 `Ambiguous` 被技能错误遮蔽（违反 templates.rs 自钉「歧义报错」契约） | cli/tui_session.rs:4598-4603 |

**跨段系统性家族**（B 段指出，建议一次收敛）：「拦截臂无可用集闸」——B1（delegate）与 B9（tool_search，旧 n3 升级）同 pattern。

## m/n 级要点（随批 / backlog）

- **m 级**（12 项）：A3 azure URL 未百分号编码；A8 `finish()` 15 个位置参数收拢结构体；B5 compact 数值域无上界（空压缩退化）；B6 估算注释方向写反；B7 e2e 注释与桩自相矛盾；B8 深度=1 无行为级断言；C3 模板填入走 IME 启发式路径（双空格吞字，建议改 `set_text`）；C4 core/cli 两套 `$ARGS` 展开分叉（core 版死代码）；C5 keymap NUL 哨兵碰撞；C6 shift+字母终端依赖；C7 降档/退避耗时契约行零测试。
- **n 级**（约 10 项）：A4 apiVersion 未 trim、A5 降档不重置 attempt、A6 final_answer 半截回滚、A7 api-key 缺失静默、B10 u64 错误定位不一致、B11 子 journal open 失败静默、B12 12 参收拢、C8 测试断言恒真（`!= "/model2"` 应为 `!= "/model"`）、C9/C10 文案与文档镜像、C11 templates.rs 硬编码 zh。

## 正面确认（评审者独立给出）

- #179 重试语义「本批次质量最高」：fail-closed 双闸门、退避诚实计量、零退避不伪造耗时行。
- #180 降档链设计正确（A1/A2 为边界漏网非主路径缺陷）。
- #176 Azure transport 同构复用策略值得肯定，无敏感数据泄漏路径。
- M4 委派面真实落地（旧 B1「不存在」系评审基线漂移误判，已撤销），结构性防环 + 零配置 AC-6 成立。
- 键位面「本段质量最高」，动作集封闭枚举 ⇒ 键位注入面不存在；模板无自动发送；M1b 事件契约双侧同闸。

## 流程留痕

1. 首轮整单任务 900s 超时（读码量过大）→ 拆三段。
2. 三段首轮同形态挂死：**bash_bg 未加大 timeout（默认 120s）整组终止**——实现者侧失误，改前台大超时串行重跑。
3. B 段首次评审**基线漂移**：评审者自行 `cd /tmp/t178-clone`（#178 遗留旧 clone，停在 ce88f5e）误判「委派面不存在」→ 更新 clone 至 origin/main 后带硬预算限制重评，旧 B1 撤销。
4. B 段第二轮跑 101 轮未收敛 → 提示词追加硬预算（25 轮/8 文件）后收敛。
5. C 段评审期间遇 provider 网关 transient 重试（`流载荷无效` ×10 重试退避 15.8s 后成功）——#179 重试链在评审会话上实证生效。
6. 结论：三段评审完成；MANUAL 步状态由「待定」更新为「有条件通过，8 项 M 未决」。
