# spike(codemode): 验证 rquickjs 沙箱异步桥接与审批面复用的可行性

> **类型**：`spike`（技术验证）——按 feature 模板标准评审与批准（S2 评审 + 业主批准）
> **关联**：codemode 评估结论（本轮会话留痕）、`docs/design/product/vs-pi-agent.md` §2.1 codemode 形态、#173 M1（TOOL_TABLE 动态化）/ #174 T1（exposure 三档 + tool_search）已落地基建、`docs/design/product/roadmap.md` 挂起清单唤醒条件「#173 M1 + #174 落地后评估」已满足
> **产出决策载体**：**ADR-045**（下一个顺位编号，已核 `docs/design/decisions/` 至 adr-044）

## 0. 五项必填（spike 专用，缺一不受理）

- **假设**：`rquickjs`（QuickJS 绑定，当前 0.14.0）可支撑 codemode 两个硬骨头——① **异步桥接**：脚本内 `tools.<name>(args)` 调用 Rust 异步工具（tokio）能正确驱动 completion，含 `Promise.allSettled` 并行且无死锁；② **审批面复用**：沙箱内嵌套工具调用走与顶层调用完全相同的审批闸门（`ask` 模式下脚本调 `bash` 必须逐条弹审批），并可拦截 `Function` 构造器等逃逸面。
- **实验设计**：`spikes/codemode/` 独立 crate（`members = ["crates/*"]` 天然排除，不入 workspace 门禁）。三组实验，全部**确定性断言**（无性能阈值采样）：
  - **E1 异步桥接**：Rust 侧注册 `sleep_ms` / `echo` 两个异步工具；脚本 ① 串行 await 两次、② `Promise.allSettled` 并行 5×`sleep_ms(200)`。断言：completion 正确唤醒 JS executor、并行总耗时落在 200–600ms 宽区间（防死锁/串行化，非性能判定）、无 panic。
  - **E2 审批面复用**：spike 内复制 `crates/core` approval 判定语义快照作「审批代理」（不建 crate 依赖）；`ask` ⇒ pending 请求 + 脚本挂起、`deny` ⇒ 脚本收到工具错误可捕获继续、`auto` ⇒ 直接执行；负例：`Function` 构造器逃逸调用未授权工具 ⇒ 被拒（rquickjs 默认无 `Function` 全局注入自定义实现面，验证无内置逃逸路径）。
  - **E3 输出上限**：`max_output_chars` 超限截断 + 标注；console 输出不进返回值，只回脚本 return 值。
  - 固定环境：本机 macOS、`cargo test --release`、确定性断言、无随机种子依赖。
- **通过标准**：E1–E3 断言全绿，按 §4.3 机械规则定案（前置登记，缺失即 Fail）。
- **代码是否保留**：`spikes/codemode/` 一次性验证，**不合并进产品**；结论落 ADR-045 后代码保留作 ADR 证据（同 `spikes/media-render` 惯例）。
- **覆盖率豁免声明**：spike crate 在 workspace 外（`Cargo.toml` `members = ["crates/*"]`，已核 `Cargo.toml` L19），**不进 workspace 门禁与覆盖率统计**，无 workspace 覆盖率影响 ⇒ 无需 R6 豁免审批；spike 内以实验断言自身为测试面。

## 1. 背景与目标

- 现状：codemode 评估结论（roadmap 挂起清单唤醒条件已满足）判定「收益真实，成本集中在沙箱」——异步桥接与审批面复用是 P1 Epic 立案与否的前置技术问题。
- 问题：rquickjs 无原生事件循环，脚本调 Rust 异步工具的 completion 驱动方式未验证；沙箱内嵌套调用能否复用顶层审批闸门语义未验证。
- 目标（可量化）：E1–E3 断言全绿 + §4.3 规则定案，结论写入 ADR-045。
- 非目标：codemode 产品化（工具注册面/`@options` 解析/exposure 联动属 P1 Epic）；`models.*`/`store`/BM25；跨平台；性能基准。

## 2. 范围

**In scope**：`spikes/codemode/` crate；E1–E3 实验与断言；证据归档（README + 日志 → `docs/design/decisions/evidence/spike-codemode/`）；ADR-045 起草；roadmap 挂起清单登记。

**Out of scope**：产品化；workspace 门禁/覆盖率；性能调优；跨平台。

## 3. 验收标准（AC）

| AC | Given | When | Then |
|----|-------|------|------|
| AC-1 | `spikes/codemode/` crate 建成，rquickjs 0.14.x 依赖可编译（release） | `cargo test --release -p codemode-spike` 或目录内 `cargo test --release` | E1–E3 全部测试断言通过 |
| AC-2 | E1–E3 数据齐备 | 按 §4.3 机械规则执行判定 | 结论唯一且可追溯；命中规则 3 时**必须报业主**，禁止 Agent 自判 |
| AC-3 | 结论产出 | 更新设计文档 | **ADR-045** 写定决议（沙箱引擎选型 + 异步桥接模式 + 审批面复用模式），含证据链接 |
| AC-4 | 洁净环境复现 | 任何 clone/worktree 内按 README 从零复跑 | 复跑断言结果与原报告一致（确定性断言，数值无差异空间） |

## 4. 设计

### 4.1 实验流程

```mermaid
flowchart TD
    T0["T0 spike crate 搭建<br/>rquickjs 0.14 + tokio bridge"] --> T1["E1 异步桥接<br/>串行 + allSettled 并行"]
    T0 --> T2["E2 审批面复用<br/>ask/deny/auto + 逃逸负例"]
    T0 --> T3["E3 输出上限<br/>截断 + 标注"]
    T1 --> T4["T4 判定执行<br/>§4.3 机械规则"]
    T2 --> T4
    T3 --> T4
    T4 -->|规则1| R1["ADR-045 = rquickjs 可行, P1 可立案"]
    T4 -->|规则2| R2["ADR-045 = rquickjs 不可行, 报业主换向"]
    T4 -->|规则3| R3["报业主判定<br/>禁止 Agent 自判"]
```

### 4.2 测量规格（登记后不得静默变更）

| # | 类型 | 规格项 | 内容 |
|---|------|--------|------|
| MR-1 | A | E1 工具集 | `sleep_ms(u64)->String` / `echo(String)->String`，Rust `async fn`，tokio multi-thread runtime |
| MR-2 | A | E1 脚本 | ① 串行：`await tools.echo(await tools.sleep_ms(200))`；② 并行：`Promise.allSettled([5 × tools.sleep_ms(200)])` |
| MR-3 | A | E1 耗时断言 | 并行总耗时 ∈ [200, 600)ms 宽区间（防死锁/防串行化），非性能判定 |
| MR-4 | A | E2 审批代理 | spike 内复制 core approval 判定语义快照（`ask`/`deny`/`auto` 三档）；不建 crate 依赖 |
| MR-5 | A | E2 三档断言 | `ask` ⇒ pending 请求 + 脚本挂起至裁决；`deny` ⇒ 工具错误可捕获、脚本继续；`auto` ⇒ 直接执行 |
| MR-6 | A | E2 逃逸负例 | 脚本经 `Function` 构造器/原型链访问未授权工具 ⇒ 拒绝（验证无内置逃逸路径） |
| MR-7 | A | E3 截断 | `max_output_chars` 超限 ⇒ 截断 + 标注；console 不进返回值 |
| MR-8 | A | 构建 | 全部 `--release`；rquickjs 锁 0.14.x；tokio multi-thread |

（A = 全部为跨实验确定性规格，无对照组采样。）

### 4.3 ★ 判定规则（前置登记、机械穷尽）

| # | 条件 | 结论 |
|---|------|------|
| 1 | E1 ∧ E2 ∧ E3 全部断言通过 | **ADR-045 = rquickjs 可行**，P1 Epic 可立案 |
| 2 | E1 或 E2 有断言失败（E3 失败不计入，属实现细节） | **ADR-045 = rquickjs 不可行**，报业主换向（备选：自研 JS 子集解释器 / Wasmtime-JS 引擎 / 放弃 codemode） |
| 3 | **其余一切情形**（断言缺失、无法确立、E1/E2 结果矛盾、环境异常） | **提交业主判定**；严禁 Agent 自行判定/调阈值/降级 |

> **缺失即 Fail**：任一断言数据缺失或无法确立，按规则 3 报业主。

### 4.4 边界与异常

| 场景 | 处理 |
|------|------|
| rquickjs 0.14 API 与预期不符 | 按 §4.3 规则 3 报业主；不得静默换版本或换引擎 |
| 并行桥接死锁（timeout >10s 视为死锁） | E1 断言失败 → 规则 2；不得静默加超时绕过 |
| 审批代理语义与 core 实际实现偏差 | 以 spike 快照为准做实验，**偏差记录进 ADR-045**，P1 立案时以真实面重验 |

## 5. 测试计划

| TC | 对应 AC | 门禁类型 | 前置条件 | 步骤 | 期望结果 |
|----|---------|----------|----------|------|----------|
| TC-CM-AC1-1 | AC-1 | 功能（spike 内 cargo test） | spike crate 编译通过 | 跑 E1 串行/并行断言 | 全绿 |
| TC-CM-AC1-2 | AC-1 | 功能 | 同上 | 跑 E2 三档 + 逃逸负例 | 全绿 |
| TC-CM-AC1-3 | AC-1 | 功能 | 同上 | 跑 E3 截断断言 | 全绿 |
| TC-CM-AC2-1 | AC-2 | 判定执行 | E1–E3 数据齐备 | 按 §4.3 规则执行 | 结论唯一 |
| TC-CM-AC3-1 | AC-3 | 文档 | 判定完成 | ADR-045 落盘 | 决议明确 + 证据链接 |
| TC-CM-AC4-1 | AC-4 | 复现 | 洁净环境 | 按 README 复跑 | 断言结果一致 |

**证据归档策略**：实验日志/输出 → `docs/design/decisions/evidence/spike-codemode/`（入 git）；spike 代码保留 `spikes/codemode/`（入 git，不入 workspace）。

## 6. 任务拆分

| Task | 内容 | 依赖 | 验收人 | 产出 |
|------|------|------|--------|------|
| T1 | spike crate 搭建（rquickjs 0.14 + tokio 桥接骨架） | — | 业主 | `spikes/codemode/` 可编译 |
| T2 | E1 异步桥接实验 | T1 | 业主 | 断言全绿 + 日志归档 |
| T3 | E2 审批面复用实验（含逃逸负例） | T1 | 业主 | 断言全绿 + 日志归档 |
| T4 | E3 输出上限实验 | T1 | 业主 | 断言全绿 |
| T5 | 判定执行 + ADR-045 起草 + roadmap 登记 | T2–T4 | 业主 | ADR-045 + 判定记录 |

```mermaid
flowchart LR
    T1 --> T2 & T3 & T4 --> T5
```

## 7. 风险与回滚

| 风险 | 概率/影响 | 缓解 | 回滚 |
|------|-----------|------|------|
| rquickjs 异步桥接需自建驱动层，工作量超预期 | 中/高——E1 失败即规则 2 | E1 用最小工具面先行探路 | 报业主换向（Wasmtime-JS / 自研解释器 / 放弃） |
| rquickjs 存在沙箱逃逸（unsafe C 依赖） | 低/高 | E2 逃逸负例 + 依赖审计记录进 ADR | 不采用，报业主 |
| 审批代理快照与 core 真实面偏差 | 中/中 | 偏差显式记录进 ADR-045 | P1 立案时以真实面重验审批集成 |

## 8. 评分与 Checklist

- 基线分：100
- 扣分台账：（空）

**门禁豁免声明**：无需豁免——spike crate 不入 workspace `members`（`Cargo.toml` L19 `members = ["crates/*"]`），不进 workspace 门禁/覆盖率统计，无 R6 审批事项。

**Checklist**

- [ ] spike crate 搭建（T1）
- [ ] E1–E3 实验断言（T2–T4）
- [x] issue-reviewer 评审（**业主代行**——本会话无子代理工具，2026-11-08 业主明示批准，后续如补 glm-5.3 评审以补评留痕）
- [x] 业主批准（S3，2026-11-08）
- [ ] 判定执行 + ADR-045 落盘（T5）
- [ ] 结论与证据落文档后关闭 Issue（R7）
