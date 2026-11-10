# soxbot 0.5.0 发布门评审 — 分段 B（子 agent 委派 + 压缩参数化 + 工具暴露治理）

- 评审者：分段 B 独立评审（非实现者；仓库本体 `/Users/liangbo/Development/onedotnet/sox.bot`，工位 `/tmp/r050`）
- **评审基线说明**：`/tmp/r050/seg-b.md` 旧草稿基于 HEAD=`ce88f5e`（其 B1「委派面不存在」）；现行 HEAD=`d89ad1a`，commit `a7b8b0f`（2026-11-09，ADR-033 转 accepted）已落地 #173 M4——`delegate.rs`、`load_role_preferred` / `load_role_can_delegate`、`execute_delegate_subagent` 均已存在。**旧 B1 失效，本稿为基于现行 HEAD 的独立重评**；旧稿其余 finding 已逐条到 HEAD 复核。
- 范围：`crates/core/src/agent/delegate.rs`、`crates/core/src/prompt/roles.rs:225-318`、`crates/runtime/src/run.rs:393-497`（execute_delegate_subagent）+ delegate 接线段（817-1030）、`crates/core/src/agent/run.rs`（工具段注入 360-403 / 拦截臂 683-711 / tool_search 721-728）、`crates/core/src/agent/compact.rs` + `crates/runtime/src/config.rs` compact 段（#175）、`crates/core/src/exposure.rs`（#174）+ `crates/core/src/tools/registry.rs` 治理面
- **结论：有条件通过（本段）**——M4 委派面真实落地且设计正确，但有 1 项新 M（拦截臂绕过可用集过滤）+ 3 项旧 M 未修，建议合入前修

## Findings 表

| # | 级别 | 文件:行 | 问题 | 证据 | 影响 | 建议 |
|---|------|---------|------|------|------|------|
| B1 | M | crates/core/src/agent/run.rs:683-686 vs 374-386 + 397-402 | **delegate 拦截臂不查可用集**：advisor 拦截前有 `advisor_active` 闸（397-401，判定该工具是否经 `active_tool_defs` 过滤存活），delegate 拦截只有 `name == DELEGATE_TOOL_NAME && seam.is_some()`（685-686）——角色裁减 / `-xt delegate` 只过滤了 prompt/request.tools（386 行），模型盲调 `delegate` 仍会命中拦截臂并**真实派生子 agent** | 374-376 行注释宣称「角色裁减/`-xt delegate` 经下方 active_tool_defs 同一过滤生效」，但过滤只影响工具段与 request.tools，不影响 685 行拦截；与 advisor 判例（D1①）及 registry.rs:721-726「三方共用一个判定点」口径不一致 | 角色策略明确不给 delegate 的会话可被模型盲调绕过（委派会获得父级 approval policy 的整套工具面）——M4 面唯一安全缺口 | 拦截臂补 `request.tools` 存在性判定（同 advisor_active 模式），或注释说明有意豁免并给出依据 |
| B2 | M（旧 M1 未修） | crates/core/src/tools/registry.rs:893-897 + 946-960 | promote 注入降级定义：`DeferredEntry` 只存 `name + description`（893-897），原 schema 丢弃；promote 重建 `parameters_schema: json!({"type":"object"})`（955-957） | HEAD 现状与旧稿一致，未修 | deferred 工具命中后模型看到的调用契约被静默削成空对象 | `DeferredEntry` 增 `parameters_schema` 字段原样回注 |
| B3 | M（旧 M2 未修） | crates/core/src/tools/registry.rs:697-716 | `execute` 仍只查 `role_policy`（702-707），无 Disabled/exposure 检查；Disabled 档仅从 `defs` 移除（913-915） | HEAD 现状一致；run.rs:730 分发位直调 `self.registry.execute` 无补充闸 | 被禁内建工具模型盲调仍真实执行，「执行 fail-closed」承诺落空 | `Registry::execute` 增 disabled 名单检查 ⇒ `ToolNotAllowed` |
| B4 | M（旧 M3 未修） | crates/runtime/src/config.rs:248-256 vs 222 | `params_for` rank match 仍无仅-model 臂：`(ov.model==Some(model))` 单真时落 `_ => 0`（255-256）；而 222 行文档明文承诺「provider 精确 > provider 通配 > **仅 model 精确**」 | fail-closed 矩阵（config.rs:901-962）依旧未覆盖该维度；validate 只拒双缺（589-598） | `modelOverrides: [{model:"x",...}]` 合法配置静默无效（死配置） | rank 增仅 model 臂，或 validate 拒仅 model 条目并改文档 |
| B5 | m（旧 m1 未修） | crates/runtime/src/config.rs:536-560 + crates/core/src/agent/compact.rs:110-117 | 数值域仍只查 `>= 0`，无上界：reserve/keepRecent 过大 ⇒ `trigger_line` 钳 `.max(1)` 每轮必触发、`compute_cut_seq_params` 保留全部消息 ⇒ 空压缩 + 超窗请求放行 | HEAD 现状一致 | 配置失当退化为静默空转 | validate 增上界或钳制时告警 |
| B6 | m（旧 m2 未修） | crates/runtime/src/run.rs:1159-1161 | 估算注释方向仍写反：「仅会使触发略早，安全」——不含 system ⇒ est 偏低 ⇒ 实际更晚触发 | 逐字复核仍在 | 注释误导边界推理 | 修正注释 |
| B7 | m | crates/runtime/src/run.rs:3835-3838 vs 3719 + 3732 | e2e 测试内注释与 fixture 自相矛盾：注释称「主模型回的正文恒『主线完成』（无 tool_calls）……真模型主动调 delegate 的行为面由 core 拦截臂单测钉板」，但桩（3719）明写「m1 第 1 轮：回 delegate 工具调用（真委派）」、3732 行 SSE 确有 delegate tool_call | 同一测试两段叙述互斥，至少一处过期 | 阅读测试者无法判断 e2e 到底验证接线路径还是行为面 | 按桩实际行为改注释（真委派已入 e2e） |
| B8 | m | crates/runtime/src/run.rs:3709-3712 vs 3899-3906 | e2e docstring 宣称「深度=1（子 run 无 delegate 工具段）」，但测试未断言子 run 请求的 `request.tools` 不含 delegate（仅断言子 role 装载成功 + preferred 解析） | 3899 行注释「深度=1 防环实证」下只有 `load_role_preferred/can_delegate` 断言，无防环行为断言 | 防环这一安全属性只有结构性论证（child role_name=None，436 行）无行为级守卫 | 测试加二级委派尝试断言（子 run 收到 delegate 调用 ⇒ UnknownTool/不派生） |
| B9 | m（旧 n3 升级说明） | crates/core/src/agent/run.rs:721-728 | tool_search 拦截仍绕过 role_policy 纵深闸（原 n3） | HEAD 现状一致；旧稿列 n，在 B1 成立后同为「拦截臂无可用集闸」家族，一并收敛 | 低风险（治理入口非能力），但口径破例 | 同 B1 一并修 |
| B10 | n（旧 n4 未修） | crates/runtime/src/config.rs:169-170 | `max_summary_tokens` 仍 `u64`（负值报行列号不定位字段，与 i64 方案不一致） | HEAD 现状一致 | 错误定位体验不一致 | 对齐 i64 |
| B11 | n | crates/runtime/src/run.rs:457-460 | 子会话 journal 落痕：`SessionStore::open` 失败被 `&& let Ok(...)` 静默吞掉，仅 append 失败才 `warn_line`（464-472） | open 与 append 两种失败口径不对称；open 失败连告警都没有 | 派生链留痕可观测面偶发全空且无信号 | open 失败也走 `warn_line`（fail-open 但不静默） |
| B12 | n(风格) | crates/runtime/src/run.rs:392 + 403-417 | `execute_delegate_subagent` 12 个位置参数（`#[allow(clippy::too_many_arguments)]` 自认） | 与分段 A8 同类：序错位编译器不可拦截 | 可读性/出错面 | 收拢 `ChildRunSpec` 结构体 |

## 面评

1. **#173 M4 委派面：真实落地，设计主干正确（旧 B1 撤销）**。`delegate.rs` 与 advisor 同构（工具段注入 377-379 + 主环拦截 683-711，不进 TOOL_TABLE ⇒ 零配置 AC-6 逐字节不变）；深度=1 用「child 的 role_name 恒 None ⇒ run_once 不构造 seam」做结构性防环（run.rs:436 + docstring 9-10 行），比运行时计数器更难绕过；`parse_args`（delegate.rs:58-75）goal 必填非空 fail-closed；`load_role_preferred`（roles.rs:235-285）对 `"/m"`/`"p/"`/多段形状 fail-loud，`load_role_can_delegate`（292-318）缺省 false ⇒ 默认不可派生。e2e（run.rs:3714-3906）是真 TCP 桩双请求按模型名分流（m1 主 / m2 子），断言父 journal `delegate.finished`、子 journal `delegate.spawned` + goal 落盘、子结果经 tool_result 回主模型（3866-3897）——**非恒真，真实性通过**。缺口在拦截臂过滤（B1）与测试叙述自洽（B7/B8）。
2. **#175 压缩参数化：取参单一真源依旧成立，但旧 M3/m1 两处配置域漏网未修**。`params_for`（config.rs:226-270）仍是 auto/manual/snapshot 三处取参点唯一来源；fail-closed 矩阵五例断言到字段路径属实（901-962）。222 行文档与 255-256 行实现的「仅 model 精确」缺口在 HEAD 完好存在——文档先行、实现欠账，属「承诺≠实现」。
3. **#174 工具暴露治理：exposure.rs 纯函数面旧稿结论维持，Registry 两处承诺缺口（B2/B3）在 HEAD 未修**。`promote` 仍注空 schema、`execute` 仍无 disabled 闸，均系 commit 196f620 引入的本批次缺陷。另 B1/B9 使「拦截臂无可用集闸」成为本批次一个系统性家族（delegate / tool_search 两处），建议一次收敛。

## 抽查测试真实性

| 测试 | 位置 | 结论 |
|------|------|------|
| M4 delegate e2e（双 journal 留痕） | crates/runtime/src/run.rs:3714 | **真实**。真 TCP 桩按请求体模型名分流（m1/m2），父/子 journal 双向独立断言 + 子结果回传断言（3866-3897）；唯 docstring 的「深度=1」宣称无行为级断言（B8）、注释自相矛盾（B7） |
| compact fail-closed 矩阵 `compact_validate_fail_closed_matrix` | crates/runtime/src/config.rs:901 | **真实**。五构造均断言错误文案含精确字段路径；但取样维度仍漏「仅 model 条目」（B4）与上界（B5）——与旧稿结论一致，HEAD 未补 |
| `run_once_in_session_triggers_compaction`（#175 T3） | crates/runtime/src/run.rs:4106 | 旧稿已核真实（Compacted 事件 + journal `compact.params` 三重断言）；本轮预算内未复读，结论沿用 |
| `t174_ac4_multi_mcp_section_size_measured` | crates/runtime/src/run.rs:2533 附近 | 旧稿已核真实（36 条真子进程 fixture）；本轮预算内未复读，结论沿用 |

## 未决与发布建议

- **合入前修 4 项 M**：B1（delegate 拦截臂补可用集闸——M4 面唯一安全缺口）、B2（promote 丢 schema）、B3（Disabled 执行漏）、B4（仅 model 死配置）；B1+B9 建议同 pattern 一次修。
- 可随批修：B5-B12。
- 旧稿遗留说明：旧 m3（preferred/can_delegate 静默 no-op）已随 M4 落地解决（roles.rs:235/292 均已消费）；旧 n5（exposure 测试 wrapper）本轮预算内未复读，暂沿用旧稿、标注未复核。
- 流程提醒：本段曾出现「评审基线漂移」（旧稿判 B1 不通过、HEAD 前进后 M4 落地）——发布门归档时应以本稿（HEAD=`d89ad1a`）为准，并确认 `26089f8` 五步通过记录所引代码与最终 HEAD 一致。
