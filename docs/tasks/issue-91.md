# Issue #91 — Epic #3 真环境验收批次

> 状态：**done**（R1/R2 真云绿 + R3 业主 7 态走查确认通过 ⇒ 2026-09 收官关闭）；S3 依据 = 业主「使用 SOXAI_API_KEY」→ 后续裁定「不用 bigmodel.cn 直接用 jingyuan 的」（两轮留痕于 Issue 评论）

## 执行记录

| 项 | 结果 | 证据 |
| ---- | ------ | ------ |
| R2 smoke --real 第 1 跑（SOXAI_API_KEY 别名） | **fail-closed 401**（open.bigmodel.cn 拒绝：令牌过期/无效）；交付契约三项齐全 ⇒ AC-4 真云失败路径证据 | docs/tasks/evidence-issue-91/smoke-real-first-401.log |
| 凭证裁定 | 业主：不用 bigmodel.cn，直接用 jingyuan ⇒ 网关 `gateway.jingyuan.ai/v1`（openai-completions），钥匙=`JINGYUAN_API_KEY` | Issue 评论留痕 |
| 模板修正 1 | init.rs jingyuan：api→openai-completions、baseUrl→gateway、容量对齐 pi 实用配置；TC-AC7-1 断言演进 | `6c1424b` |
| 模板修正 2 | baseUrl 去 `/v1` 尾（soxbot 客户端自拼 `{base}/v1/chat/completions`；pi 的 /v1 是 pi 自身约定） | `f2818ca` |
| **缺陷 #92**（批次发现） | openai 流式解析 role-only 块假 Done 提前收尾 ⇒ finish_reason:"tool_calls" 被吞 ⇒ 工具不执行（假网关字节重放 + SSE 逐块插桩定位） | `42c3fa5`（含真实字节形状回归测试） |
| **R2 smoke --real 第 2 跑** | **五断言全绿**（32s 真往返、模型真改文件、diff 命中、rc=0） | docs/tasks/evidence-issue-91/smoke-real-green.log |
| **R1 e2e --real** | **全用例真云绿**（TC-AC7-2 init 可用 + file-edit-diff，53s） | docs/tasks/evidence-issue-91/e2e-real-green.log |
| R3 真机 TUI 7 态走查 | **待业主在场**（手册 docs/design/e2e-walkthrough.md） | — |

## 顺带登记
- smoke.sh 清理路径 `tmp: unbound variable`（set -u 下 trap 引用未初始化；不影响 rc 语义）——小缺陷，留待下轮或本 Issue 内顺手修。

## AC 核对
AC-1 ✅ / AC-2 ✅ / **AC-4 ✅**（401 契约三项齐全即真云失败路径实证）/ AC-5 部分（归档 ✅；fastlane 随 S8）/ **AC-3 ⏳（R3 待业主）**

## S6 验收记录（test-acceptor，2026-09-25，独立复跑）

- **#92 评级 A（92/100）**：根因声明独立反证属实（旧 `unwrap_or(Done{None})` 提前收尾确凿）；AC-1/2/3/4 全有直测（验收官另加 3 条精确序列断言 `crates/core/tests/issue92_stream_accept.rs`，对旧实现必红）；workspace 374/0、clippy 0、negative 193/0/0、gate all 10/0/0、coverage 95.24%。扣分 −8（D12 覆盖面 −5 已闭环 / 注释过誉 −3），无遗留隐患。
- **#91 R1/R2 独立复跑（真云）**：smoke --real 五断言绿（40s）✅、e2e --real 全用例绿 ✅——与实现台账双源一致。
- **AC-4 ✅**：401 fail-closed 契约三项（docs/tasks/evidence-issue-91/smoke-real-first-401.log 历史证据核对）。
- **AC-3（R3 真机 TUI 走查）⏳ 待业主在场**——本 Issue 不关闭，待 R3 完成后收口。
- 过程合规：7 笔提交身份合规；#91 范围修订与 #92 快通道留痕可追溯。
