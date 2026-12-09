# Plan — 决策模型通用化（decision-model）

> 产出自 socratic-plan 访谈（2026-07-25），业主 shorthand：1A 2A 3A 4A，已确认。
> 拆解台账：`docs/tasks/backlog-decision-model.md`。

## 背景

0.8.1 已发布的意图路由（Issue #197）把 Jev 实现为特殊渠道：独立 `apiKeyRef`、独立配置段 `jev.intentRouting`、装配期 fail-loud。业主要求将其通用化为普通能力：provider/endpoint/key 统一走 `models.json`，config 只做决策面选型，失败不阻断会话。

## 决策记录

- **D1（1A）· models.json 登记形态**：模型条目加 `"role": "decision"` 能力标记（如 `jingyuan/jev-latest`、`aliyun/qwen-decision`）；endpoint/baseUrl/key 沿用 provider 段，零新概念。装配时校验 decision 模型 role 标记。
- **D2（2A）· config.decision 段**：
  ```jsonc
  "decision": {
    "model": "jingyuan/jev-latest",  // 决策模型（role=decision）
    "high": null,                    // 缺省 = 现役主力
    "mid": null,                     // 预留，首版不实现消费面
    "low": "jingyuan/qwen-flash",    // 即原 cheapModel
    "threshold": 0.7,
    "timeoutMs": 800,
    "showInTui": true
  }
  ```
  `jev.intentRouting` 整段废弃。
- **D3（3A）· 全链路 fail-open**：装配期失败（key 缺失/模型不存在/role 未标）不再启动报错——journal+TUI 一次性 warning → 路由禁用、主力照跑；运行期失败维持现有 fail-open。唯一后果 = 路由不生效，永不阻断会话。
- **D4（4A）· 旧段兼容**：读到旧 `jev` 段 → journal 警告 + 自动映射（`cheapModel`→`decision.low`，threshold/timeoutMs/showInTui 平移，`apiKeyRef` 因 provider 化弃用），两个版本后移除。

## 改动面

config/schema（decision 段 + 旧段迁移）、`provider/jev.rs`（凭据改由 provider 段解析）、`runtime/router.rs`（fail-open 化 + role 校验）、`run.rs`（换键）、models.json 加载（role 字段）、wire 测试、`docs/schema/config/jev.md`→`decision.md`。

## 未决项（backlog 拆解时定）

- `mid` 档首版只存不用（已定：不实现消费面）；
- `decision.model` 与 `low` 跨 provider 混搭Allowed，无校验。

## 关联

- #197 意图路由（上游，已发布）
- #211 审批辅助（消费面另行切片；其配置面按 D2 落：复用 `decision.model`，另加 `approval` 开关）
