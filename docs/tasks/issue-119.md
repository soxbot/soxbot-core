# Issue #119 — feat(tools)：web 搜索 provider 抽象

- 类型：feature（Epic #114 · M4）
- 状态：review
- 分支：`main`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/119
- 依赖：#115（已闭合）
- 父 Epic：#114
- 版本：0.3.0
- 评级：-
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | 默认 provider=ddg，开箱可用（零 API key） | ✅ |
| AC-2 | provider 可插拔：`searxng` 走实例 JSON API | ✅ |
| AC-3 | 未知 provider ⇒ 配置校验 fail-closed（列可用） | ✅ |
| AC-4 | provider 失败（5xx/超时）⇒ 明确 `ToolError`（不编造） | ✅ |
| AC-5 | 0 结果 ⇒ 明确「无结果」错误（非空成功） | ✅ |
| AC-6 | HTML/JSON 漂移 ⇒ 明确错误（不静默空） | ✅ |
| AC-7 | 凭据口径：仅 `$ENV_VAR` / `keychain://`（R13 禁明文） | ✅ |
| AC-8 | 门禁全绿；覆盖率 ≥ 95% | ✅ |

## 2. 依赖图

```mermaid
flowchart LR
    T51["T5.1 SearchProvider + SearchHit + registry"] --> T52["T5.2 DDG 迁移 + 摘要"]
    T51 --> T53["T5.3 searxng（JSON）"]
    T51 --> T54["T5.4 config.net.search + 校验 + http_get 统一"]
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T5.1 | `SearchProvider`/`SearchHit`/`provider_for`/`SEARCH_PROVIDERS` + `http_get` 统一防线 | #115 | ✅ | 主 Agent | `main` | `net_tools.rs` | 审批/策略一条路径 |
| T5.2 | `DuckDuckGoHtml`（迁移解析 + 摘要提取） | T5.1 | ✅ | 主 Agent | `main` | 默认 provider | 保留手写解析（零新增 HTML 依赖） |
| T5.3 | `SearxngJson`（实例 JSON API） | T5.1 | ✅ | 主 Agent | `main` | 第二 provider | 需 `baseUrl` |
| T5.4 | `SearchConfig` + config 校验/schema/已知键 + `web` 结构化输出 | T5.1 | ✅ | 主 Agent | `main` | `config.rs`/`net_tools.rs` | `topN` 上限 10 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1 | `t119_ac1_default_provider_and_ddg_parse` | 单元测试 | T5.2 | ✅ | 缺省 ddg + 摘要/实体解码 |
| AC-2 | `t119_ac2_searxng_json_structured` | API 集成（假服务器） | T5.3 | ✅ | 结构化 title/url/snippet |
| AC-3 | `t119_ac3_unknown_provider_rejected` / `t119_ac7_search_section_validation` | 单元测试 | T5.4 | ✅ | 列可用 + 配置校验 |
| AC-4 | `t119_ac4_provider_5xx_errors` | API 集成 | T5.1 | ✅ | `NetFailed` |
| AC-5 | `t119_ac5_zero_results_is_error` | API 集成 | T5.1 | ✅ | 「无结果」 |
| AC-6 | `t119_ac6_non_json_is_error` / `t119_ac6_ddg_drift_parses_zero` | 单元测试 | T5.2 | ✅ | 非 JSON / 选择器漂移 |
| AC-7 | `t119_ac7_search_section_validation`（明文拒 / `$ENV` 通过） | 单元测试 | T5.4 | ✅ | 配置校验 |
| AC-8 | `gate.sh unit/coverage/ci-check` | 门禁 | T5.4 | ✅ | 见 §5 |

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-10-04 | classify | `scripts/classify-change.sh` | `gates=unit,coverage,ci-check contract_check=0` | - | 主 Agent |
| 2026-10-04 | unit | `bash scripts/gate.sh unit` | PASS | - | 主 Agent |
| 2026-10-04 | coverage | `bash scripts/gate.sh coverage` | PASS | 行 95.16% | 主 Agent |
| 2026-10-04 | ci-check | `bash scripts/gate.sh ci-check` | PASS | - | 主 Agent |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| 独立评审（MANUAL） | - | - | - |
| 业主批准 | - | - | - |
| 验收测试 | - | 评级：- | |
| 发布门 | `release-gate.sh` | - | |

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| - | - | 无扣分 | 0 | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
|------|------|------|
| 2026-10-04 | 创建任务文档 | #114 Epic 子 Issue 开工 |
| 2026-10-04 | provider 抽象落地 + 三闸全绿 | T5.1–T5.4 完成 |

## 9. 备注

- **未新增 HTML 解析依赖**：DDG 保留既有手写解析（选择器漂移仍由「解析 0 条 ⇒ 明确错误」兜底）；业主批准的 HTML 解析库**暂未使用**，如后续 DDG 鲁棒性不足再引入。
- **`http_get` 统一防线**：`fetch` 与所有 provider 共用「域名策略 → 外发审批 → 重试 → 状态 → 限长读取」一条路径（审批不可绕过）。
- **输出结构**：`1. {title}` / `   {url}` / `   {snippet}`（摘要为空则省略该行）——消费方是模型，向后兼容放宽。
- **运行前提**：net 默认禁用（`net.enabled=false`），启用后仍需逐次外发审批（C-2 不变）。
- **searxng** 需实例开启 `format=json`；响应非 JSON ⇒ 明确错误并提示该原因。
