# Issue #101 — M1b 批次 C（web/fetch + keychain + config schema + SP5 量化 + daemon cancel/背压）

- 类型：feature
- 状态：**done**（T1–T7 全链闭环 · S6 验收 A− 90/100 · PR #104 合并 `a8cc8ee` · #101 已闭归档 · 分支已删；遗留 4 项显式登记于验收档 §四）
- 分支：`feat/101-net-keychain`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/101
- 设计文档：见 Issue 正文（§4，含 §4.5 失败/降级矩阵）+ ADR-012 M1b 行 + cli-surface §8（C-1 措辞同步）
- 版本：随 Epic #98 收口统一抬（M1a 惯例）
- 评级：-
- 评分：100/100

## 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 产出 |
| ---- | ---- | ---- | ---- | ------ | ---- |
| T1 | net_tools 新建：web/fetch 注册 + 外发审批闸门（approve_net fail-closed）+ 域名策略 + 禁用不注册（AC-1，F13） | - | done | 主 | net_tools.rs（fetch+web+NetConfig+pct 工具）+ ApprovalGate::approve_net 默认拒 + AllowAll/Interactive/Ledger 三覆写 + ToolContext.net + AgentLoop 禁用过滤 + TC-C1-1/2 + host_of/pct 测 |
| T2 | fetch 可靠性：超时/重试/降级矩阵 + 真网 e2e + 禁网负向（AC-7，F9，F14） | T1 | done | 主 | NetConfig.max_retries + 传输层重试环（状态/超限不重试）+ TC-C7-1 本地服务器矩阵（重试 2 次/404 不重试/超时 1+2/超限不重试/200 成功）+ TC-C1-3/4 真网门禁实测过（example.com + 不可路由降级） |
| T3 | keychain provider：trait + macOS 实现 + ENV>keychain 解析（C-1）+ 值域白名单（AC-2，F4） | - | done | 主 | keychain.rs（CredentialStore trait + Memory/Mac 双实现，security CLI 零依赖）+ select_with_store（ENV 非空命中即用/空值缺失回退/不可用 fail-loud Keychain 变体）+ F4 白名单 + TC-C2-1/2（3 测）+ 真机 keychain 往返实测过 |
| T4 | config schema：全量 schema 化 + 拒启字段定位 + 未知键容忍（AC-3，F6） | - | done | 主 | Config 扩展（net 段直嵌 core NetConfig serde camelCase + useKeychain）+ json_schema()/json_schema_pretty() 全量导出（--print-config-schema 旗标落地）+ from_json_with_warnings 未知键告警（F6 容忍不拒启）+ validate 补 net 段 fail-closed（timeout≥1/maxRetries≤2/denyDomains 值域）+ TC-C3-1/2 + 向后兼容测 |
| T5 | daemon cancel 路由 + 背压（有界通道 + 策略 + 丢弃可观测 + 量化判据）（AC-5/6，F7，C-3 复验） | - | done | 主 | cancel.rs（CancelRegistry watch 注册表）+ route_request RunCancel 臂（命中回执/未知 Unsupported）+ serve_connection/serve_until 签名扩展 + dispatch.rs 背压重构（ring+channel 双缓冲有界/发布端永不阻塞/drop-oldest 保最新 FIFO/disconnect 摘除/丢弃+断开计数可观测）+ config 背压段（capacity/policy kebab 枚举 + schema）+ TC-C5-1（N=20 中位数 ≤100ms）+ TC-C6-1 双测 + bench 容量适配（measure/throughput 零丢失意图大容量化） |
| T6 | SP5 量化：真云前置探针 + cache hit/成本 bench 落档（AC-4，F8） | T4 | done | 主 | sp5_cache_probe.rs（真云探针·非流式直调零生产面改动）+ 实测 14.7s 落档 bench/sp5-cache-hit-evidence.md：机制层全通（usage 解析/比率/变体对比）；命中率 0%=网关面不暴露缓存（provider 能力项如实记录）；设计纪律（工具段 suffix 追加）+ README 行 |
| T1-fix | 修正：registry 两测试硬编码 8 工具数 + TOOL_NAMES/defs 字典序错位（T1 提交 bd48ad3 复跑暴露） | T1 | done | 主 | 无计数耦合断言（对照 TOOL_NAMES.len()）+ 字典序复位 | | T7 | 门禁收口（gate all + coverage ≥95% + conformance） | T6 | done | 主 | gate all **10/0**（coverage **95.03%** ✓/conformance 6/0/smoke/perf/e2e/ci-check/standard/locale-robust/mapping 13AC 全映射）+ 补盖 9 测：serve_until socket 冒烟（accept/停机 select）+ net_tools web() 解析纯函数化 parse_ddg_results + GraphError Display 矩阵 + approval 三闸 net 分支（默认 fail-closed/Interactive 三态短路/Ledger）+ client wire 历史 tool_calls 映射/流中过早 EOF→Network/坏载荷终止 + keychain NotFound 只读实跑 + net_tools 助手矩阵（ddg_href/decode_entities/denies）。**插曲（已修）**：T7 补盖两次触发测试属性错锚（插入块吃掉原 #[test]/#[ignore] ⇒ tc_c7_1/tc_c2_1_mac 静默死码化、coverage 假跌 93.55%）——以 llvm-cov 测试名单对账发现并归位；教训：**插入测试必须以「#[test]+fn 整对」为锚** ||

> AC/设计/测试计划以 Issue 正文为真源（S4 定稿版）；三裁定 C-1..C-3 与 F1–F14 清零见 Issue S4 评论（2026-09-24）。
