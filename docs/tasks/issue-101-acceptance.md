# #101 批 C 验收报告（S6）

- 验收人：主代理**代行**（pi-subagents 车道回归 0.71.0 不可用——与批 A/B 同口径，偏离已登记）
- 日期：2026-09-24 · 基线：分支 `feat/101-net-keychain` HEAD `8420fb7`
- 裁定结果：**A− 90/100**（通过线 B−=75；准予进入 S7 PR 评审）

> **口径修订注记（ADR-018，2026-10-05）**：本报告验收时 `net.enabled` 缺省为 `false`。
> 业主 2026-10-05 裁定**方案 A**：缺省改为 `true`（开箱可用），并增 fail-loud 可感知信号
> 与托管强制关（`SOXBOT_NET_ENABLED`）。**审批闸门（C-2）与域名策略不变**，AC-1 的
> 「禁用不注册」改为「**显式**禁用不注册」。详见
> [ADR-018](../design/decisions/adr-018-net-tool-default-and-fail-loud.md)。本报告其余结论不受影响。

## 一、AC 逐条核验

| AC | 内容 | 证据 | 判定 |
| --- | --- | --- | --- |
| AC-1 | web/fetch 注册 + 外发默认审批（C-2）+ 域名策略二层 + 禁用不注册 | TC-C1-1（禁用拒）✓ TC-C1-2（策略+闸门+URL）✓ TC-C1-3 真网（#[ignore]，T1 实测 2/2 过）✓ TC-C1-4 禁网负向（#[ignore]，实测过）✓ | **PASS**（C-2 缺省语义已由 [ADR-019](../design/decisions/adr-019-net-outbound-no-approval.md) 修订为免审批，机制保留） |
| AC-2 | keychain 存取删闭环 fail-loud + ENV>keychain（C-1）+ M1a 不回退 | TC-C2-1 memory 往返/值域 ✓ + 真机 keychain 往返实测过（#[ignore]）✓ TC-C2-2 `env_over_keychain_priority` ✓ + T7 NotFound 只读实跑（44→Ok(None)）✓ | **PASS** |
| AC-3 | 全量 schema 化 + 非法拒启含字段路径 + 未知键容忍告警（F6） | TC-C3-1/2 ✓（T4：`json_schema()`/`--print-config-schema`/`from_json_with_warnings`）| **PASS** |
| AC-4 | SP5 cache hit/成本可量化落档（F8 真云探针前置） | TC-C4-1 真云实跑 14.7s ✓ + `bench/sp5-cache-hit-evidence.md`（机制层全通；命中率 0%=网关面不暴露缓存——**如实记录不粉饰**）| **PASS（带注记）** |
| AC-5 | cancel → 中止 + 活动数=0，N=20 中位数 ≤100ms（C-3 复验） | TC-C5-1 ✓（CancelRegistry watch 路由 + RunPermit 释放；B 落地后复验达成）| **PASS** |
| AC-6 | 背压：有界通道 + 策略可配 + 丢弃可观测（F7） | TC-C6-1 双测 ✓（慢消费者丢 42 保最新 FIFO/健康端并发读全量 9 送达/disconnect 摘除+计数；发布端 try_send 永不阻塞）| **PASS（F7 p99 基线对照未做——扣分在案）** |
| AC-7 | fetch 超时/重试/降级（F9） | TC-C7-1 本地服务器矩阵（≤2 重试仅传输层/状态异常即时降级/断言 accept 计数）✓ | **PASS** |
| AC-8 | coverage ≥95%（gate 判据） | gate all **10/0**：coverage **95.03%** ✓（R6 跨线）| **PASS（keychain/net "关键路径 100%" 口径未全达——扣分在案）** |

AC-10（daemon 全链路）维持 deferred → T13，smoke 槽位在案。

## 二、12 维度评分

| # | 维度 | 分 | 依据 |
| --- | --- | --- | --- |
| 1 | 设计完整性 | 9 | 三裁定（C-1/2/3）全落地；§4.5 降级矩阵兑现 |
| 2 | 可测性 | 9 | 26 新测（批 C）+ bench 探针可复跑 |
| 3 | 代码质量 | 9 | 纯函数重构（parse_ddg_results）、ring-first FIFO 统一路径、fail-closed 同构 DenyBashGate |
| 4 | 测试真实性 | 8 | **−2**：T7 属性错锚两起（tc_c7_1/tc_c2_1_mac 静默死码化 ⇒ coverage 假跌）——T7 内以 llvm-cov 名单对账**自纠**，未虚假申报 |
| 5 | 安全与资源 | 9 | 外发默认拒、值域白名单、body 上限、重试上限、有界内存 ≤2×cap |
| 6 | 架构一致性 | 9 | 依赖白名单零破（core=[host]；cli 零新依赖）；SP5 探针零生产面改动 |
| 7 | AC 覆盖 | 9 | 8/8 PASS（两项带注记）；AC-10 维持 deferred |
| 8 | 文档与留痕 | 9 | 台账 T1–T7 全 done、bench 证据落档、lesson 入账 |
| 9 | 纪律遵守 | 9 | gate all 10/0；台账逐 T 记账；全量计数申报（476/0） |
| 10 | 语义精确 | 9 | FIFO 保序语义、缓存 0% 如实、降级语义明确 |
| 11 | 风险管理 | 8 | **−1**：F7 p99 基线对照未做（机制+计数已达标）；Mac set/delete 真机路径 ignored（裁定延续） |
| 12 | 总体完成度 | 9 | T1–T7 全链闭环；4 项遗留显式登记 |

**合计：90/100 → A−**

## 三、扣分台账

| 项 | 扣分 | 说明 |
| --- | --- | --- |
| 主代理代行（S6/S7 全程） | −5 | 子代理车道回归（pi-subagents 0.71.0）；与批 A/B 同口径偏离登记 |
| T7 属性错锚插曲 | −2 | 两起插入块吞原属性 ⇒ 测试静默死码化、coverage 假跌 93.55%；T7 内自纠 + 教训入账（锚定改「#[test]+fn 整对」） |
| AC-6 F7 量化判据部分实现 | −2 | 有界/策略/丢弃计数/永不阻塞全达；「p99 转发延迟增幅基线对照」未建 bench——登记遗留 |
| AC-8 关键路径 100% 口径 | −1 | net_tools 85.59%；keychain Mac set/delete 真机路径 #[ignore]（T3 裁定延续：不为一时覆盖数字翻转真机门禁裁定） |

## 四、遗留与移交

1. **F7 p99 基线对照 bench**（AC-6 注记）→ 建议 M1c daemon 计费/预算批次一并做（生产 serve_until caller 落地后才有真基线）。
2. **SP5 命中率 0%**（provider 能力项）→ 更换/新增支持缓存的 provider 后以 `sp5_cache_probe --ignored` 复测，公式零改动。
3. **流式 usage 解析**（M1a「流式省略 usage」裁定延续）→ M1c 计费/预算面。
4. **真机批走查**（keychain 往返/真网 TC）→ Epic #98 收口前统一走查（与批 A 遗留合并）。

## 五、结论

批 C（#101）实现面 T1–T7 全链闭环，8/8 AC 判 PASS（两项带注记 + 扣分在案），gate all 10/0、workspace 476/0、clippy 0、coverage 95.03%。**A− 90/100，准予进入 S7 PR 终审。**

## 六、后续变更（口径修订）

| 日期 | 变更 | 依据 |
| --- | --- | --- |
| 2026-10-05 | `net.enabled` 缺省 `false` → **`true`**；新增 `SOXBOT_NET_ENABLED` 托管强制关（env > config）；能力段注记 + `/status` 联网行（fail-loud） | [ADR-018](../design/decisions/adr-018-net-tool-default-and-fail-loud.md)（业主裁定方案 A） |
| 2026-10-05 | **C-2 缺省语义推翻**：外发**缺省免审批**（新增 `net.requireApproval`，缺省 `false`）——`denyDomains` 仍**始终**生效，成为缺省姿态下的唯一防线；`requireApproval=true` 可恢复 C-2。工具描述/产品文档同步 | [ADR-019](../design/decisions/adr-019-net-outbound-no-approval.md)（业主裁定：「搜索是最基本的工具，不需要权限」） |
