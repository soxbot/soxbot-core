# ADR-003：Agent 抽象采用正交能力组合（放弃继承链）

- 状态：`accepted`
- 日期：2026-09-12
- 关联：adr-001、adr-004、adr-012

## 背景

初始设想是一条继承链：

```text
agent-base（对话 / LLM API / instruction·system·user prompt）
  └─ agent-basic（按平台实现工具：bash websearch fetch grep dir find ping ssh；移动端仅 websearch/fetch）
      └─ generic-agent（聊天 / 生图 / 生视频 / skill / MCP）
          └─ 角色 agent（coding / 导演 / 绘画 / 音乐 / 法律 / 知识库 / 客服）
```

该链条把**三个正交维度**压进了一条继承关系：

| 维度 | 内容 | 变化原因 |
| ------ | ------ | ---------- |
| ① 循环与会话 | agent loop、session、compaction、prompt 装配 | 基本不变（稳定内核） |
| ② 宿主能力 | bash/ssh/fs/grep vs 移动端仅网络工具 | **按平台变** |
| ③ 领域能力 | chat / image / video / audio / skill / mcp | **按产品形态变** |

且 Rust **没有继承**，只有 trait/泛型/组合。

## 决策

> **决策**：采用正交组合 + 能力清单数据化，放弃继承链。

```rust
struct Agent {
    loop_:  AgentLoop,          // ① 稳定内核
    host:   Arc<dyn Host>,      // ② 平台能力：Local / Mobile / Remote / Server
    caps:   CapabilitySet,      // ③ 领域能力：Chat/Image/Video/Audio/Skill/Mcp
    policy: Policy,             // 权限、工具白名单、预算、审批
    preset: RolePreset,         // 角色：prompt + 工具白名单 + skill 集合（数据）
}
```

规则：

1. **平台差异是数据**，不是散落在 agent 逻辑里的条件分支。宿主申报能力，agent 申报需求，启动时校验（fail fast）。
2. **角色定义是数据**（`role.toml` + `prompt.md` + skill 集合 + 工具白名单），可热加载，不编译进代码。
3. **工具 schema 全平台一致**，只有"可用性"不同（见下）。

```rust
struct Capabilities {
    bash: bool, ssh: bool, ping: bool,
    fs_scope: FsScope,             // 可访问路径范围
    net_egress: EgressPolicy,      // 网络出口策略
    mcp_transports: &[Transport],  // 移动端无 stdio，仅 http/sse
}
// 例：iOS 启动 coding-agent → 校验失败 → 明确报错并建议远端 runner
// 而不是"悄悄少了几个工具，模型瞎猜"
```

## 理由

- **避免意外特性继承**：继承链会让法律顾问 agent 继承生图能力，只能靠"关掉"来纠正。
- **平台差异可测试**：能力清单是数据，可对每个平台组合做单测，而非依赖条件分支。
- **角色扩展零编译**：新增行业/角色 agent 只是新增数据。
- **prompt cache 稳定性**：若工具 schema 随平台变化，system prompt 前缀随之变化，会导致 prompt cache 全面失效（成本与延迟双杀）并造成模型行为漂移。故 schema 只维护一份，运行时按 `Capabilities` 过滤可用集合。

## 后果

### 正面

- 组合自由：任意"宿主 × 能力 × 角色"组合，无需为每个组合写类。
- 角色与行业的扩展成本从"改代码发版"降为"加数据"。
- 平台矩阵可被枚举测试（符合测试门禁要求）。

### 负面

- 需要显式定义能力清单、校验规则与失败语义（前期设计成本上升）。
- 组合数量增长需要工具约束（防止产生"无法测试的隐式组合"）。
- 角色数据的 schema 需要版本化（与协议同源，adr-005）。

## 替代方案

| 方案 | 未采纳原因 |
| ------ | ------------ |
| 继承链（原设想） | 累积意外特性、平台差异入逻辑、无法独立测试、角色扩展需改代码；且 Rust 无继承 |
| 单一巨型 Agent + 大量 if/else 开关 | 不可测试，配置爆炸 |
| 每角色一个独立二进制 | 重复实现循环与工具，维护成本线性增长 |

## 待验证

- `RolePreset` 的 schema 设计（与协议 IDL 的关系）。
- 能力校验失败的用户可见语义（尤其移动端引导至远端 runner）。
- ~~prompt 装配的前缀稳定性（SP5）~~ **已验证（M1a，2026-09-20）**：同配置/跨能力变体前缀 byte-identical（黄金快照机测钉死），实测结论见 [adr-012「M1a 实测证据」](adr-012-phasing-and-verification-gates.md)；cache hit 率与成本量化 → M1b。
