# Release Note — 0.13.0（minor：安全加固 L1–L4 + longrun 稳定性 S1–S5 + #224 后台任务孤儿化收口）

> **状态：发布门执行中**——本文件为发布门（B 轨）唯一文档产出；第 3/4/5 节在门禁与独立评审完成后回填。
> 独立评审（MANUAL 步）的结论以 `docs/tasks/release-0.13.0-review.md`（评审方产出，实现者不预填）为准。

- 版本：`0.13.0`
- 用户友好版：`0-13-0`
- Tag：`v0.13.0`
- 分支：`release/0.13.0`
- 触发条件：业主明示（「发布新版本」）+ `release/*` 分支
- 日期：2026-12-27

## 1. 批次范围

```console
git log --oneline v0.12.4..HEAD
```

`v0.12.4..HEAD` 共 16 笔，其中 2 笔属于 0.12.4 收口（非本批）：`9662fab5` 合并、
`484484b0` 清单勾选。**本批 = 第 3–16 笔，共 14 笔**（`589c5bcc..96207e91`）：

| # | commit | 说明 |
| --- | --- | --- |
| 1 | `589c5bcc` | fix(provider): 流内 error 对象产出结构化失败，不再静默落成零事件（S1） |
| 2 | `aa455042` | fix(agent,cli): 终局零交付守卫——有 stop 无正文无完整工具调用不再谎报成功（S2） |
| 3 | `02d43b6b` | feat(core,runtime,cli): 父 Run 纳管——run.idleTimeoutSecs + TrackedKind::Model 生产者 + is_failure 消费点（S3） |
| 4 | `d771422f` | feat(runtime,cli,core): 运行级守护三面统一 + 看门狗判死（S4，ADR-094） |
| 5 | `27369196` | fix(runtime,core,cli): 等审批不算卡住 + 审批超时单一键 + git 工具超时（S5） |
| 6 | `63f54f47` | feat(core,runtime): 安全 L1 工件边界——敏感工件门 + 会话哨兵 + 出域形态比对（S6，ADR-095） |
| 7 | `ff8fa038` | docs(principles): threat-matrix 新增 §5 模型侧威胁面（S6 / ADR-095） |
| 8 | `e977752b` | feat(core): 安全 L3 上游可信——baseUrl 强制 https + 响应 model 比对接线（S7，ADR-096） |
| 9 | `4bf1b637` | fix(core): journal 回放白名单全集对账（S11 拆雷，plan-context-injection-and-audit） |
| 10 | `595b97b0` | feat(core): 安全 L2 上下文注入设防——聊天模板标记换形中和（S8，ADR-097） |
| 11 | `0164c754` | feat(core,runtime,cli): 安全 L4 安全事件审计——SecurityEvent + journal security.event（S9，ADR-098） |
| 12 | `0c8e01ea` | feat(core): 契约缺口修复——Lane C 放行不再静默（S10，plan-context-injection-and-audit） |
| 13 | `ed255728` | fix(core,cli): Run 结束清理杀的后台任务——持久回显 + 归因降噪（#224 §5.1+§5.2） |
| 14 | `96207e91` | fix(core,runtime): 孤儿化后台任务 journal 留痕——bg.task.orphaned 事件行 + transcript 消息行（#224 §5.3-A） |

**范围统计**（本批 14 笔 `484484b0..96207e91`，实测）：

| 区间 | 文件 | 行 |
| --- | --- | --- |
| 本批 14 笔 | **45** | **+9078 −587** |

逐面（本批 14 笔）：`crates/` 38 文件 **+8440 −587**、`docs/` 7 文件 **+638**。

> 数字是 `484484b0..96207e91` 的实测；随 HEAD 前进（本 Note / bump 提交）会变，
> **范围归属不依赖数字**，依据是逐笔 `git show --stat`。

**用户可见变化**（相对 v0.12.4）：

1. **安全 L1 工件边界**：敏感工件（凭据类路径）默认拒绝读取/出域；会话哨兵防内容外带；出域形态比对拦截异常上行（ADR-095）。
2. **安全 L2 上下文注入设防**：工具输出中的聊天模板标记换形中和，注入指令不再冒充系统位（ADR-097）。
3. **安全 L3 上游可信**：provider baseUrl 强制 https（本地回环除外）；响应 model 与请求比对，防上游调包（ADR-096）。
4. **安全 L4 安全事件审计**：拒绝/放行/出域拦截统一落 `security.event` journal 行，事后可查（ADR-098）。
5. **longrun 稳定性 S1–S5**：流内错误不再静默零事件；终局零交付不谎报成功；父 Run 空闲纳管（`run.idleTimeoutSecs`）；运行级守护三面统一 + 看门狗判死（ADR-094）；等审批不算卡住、审批超时单一键。
6. **#224 后台任务孤儿化收口**：Run 结束清理杀的后台任务有持久回显（黄线 + `sb` 行，不再被按键清除/30s 自吞）；死因归因区分「我方终止」与真实异常，不再误报「机器资源不足」；孤儿化事件落 journal（`bg.task.orphaned`）+ transcript。
7. **契约缺口**：Lane C 放行不再静默；journal 回放白名单全集对账。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-27 | `bash scripts/release-gate.sh --version 0.13.0`（步骤 2 GATE-ALL = `gate.sh all`） | 见第 3 节回填 |

> 如实登记：本批期间（2026-12-25 ~ 2026-12-27）**未单独跑过** `gate.sh all`——
> #224 两笔按轻轨只跑了受影响门禁（unit / coverage / ci-check / i18n）。
> 按模板要求「期间未跑过 ⇒ 必须在发布门之前补跑一次并记录」，本批以发布门步骤 2
> （GATE-ALL）作为补跑，结果回填于第 3 节。

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.13.0
```

`RELEASE GATE SUMMARY` 原文：（待回填）

```text
RELEASE GATE SUMMARY  version=0.13.0 passed=? failed=? not_implemented=? manual=? skipped=?
```

**`not_implemented` 处置**（必填，二选一）：（待回填）

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | （待回填：独立于实现者的子代理） |
| 评审范围 | `v0.12.4..96207e91` 的 diff（安全 / 资源 / 架构偏离） |
| 结论 | （待回填） |
| 产出文件 | `docs/tasks/release-0.13.0-review.md` |
| 未决 finding | （待回填） |

## 5. 评分与评级

- 评级：（待回填，口径见 testing-gates.md §4；≥ B 才允许通过）
- 得分：? / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| | | | | |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① 安全 L1/L2 的判定面可能误伤正常操作（敏感门拒绝合法读取 / 中和误标正常文本）——早期信号 = 用户报「读不了/被拦截」类反馈；② `run.idleTimeoutSecs` 新默认值可能误杀长任务——早期信号 = 任务无故被判 idle 终止；③ baseUrl https 强制可能打断自定义 http 上游（本地回环已豁免） |
| 早期信号 | journal `security.event` 行密度（L1/L4 落痕可直接查）；TUI 黄/红事件线频率；`gate-logs` 与运行日志中的 idle/watchdog 判定行 |
| 回滚方案 | tag `v0.13.0` 之前为 `v0.12.4`（`9662fab5`）；单提交 revert 本批不可行（14 笔联动），回滚 = 检出 `v0.12.4` 重新构建分发。配置面新增键（`run.idleTimeoutSecs`、审批超时等）在旧版本被忽略，无迁移残留 |

## 7. 发布动作清单

- [ ] 发布门 `failed=0`
- [ ] 独立评审完成且无未决 finding
- [ ] `not_implemented` 已由业主明示接受（或本批无）
- [ ] 版本号已按规则递增并提交
- [ ] tag 已创建并推送
- [ ] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）