# Issue #92 — provider openai 流式解析缺陷修复

> 根因/修法/AC 见 Issue 正文（真云批次 #91 发现；假网关字节重放 + SSE 逐块插桩定位）。

## 落地
- 修复：`parse_openai_payload` → `parse_openai_events`（返回全部事件按序）；`ChatStream.pending` 队列逐个交付；role-only/usage-only 空载荷 continue，不再制造假 Done；`[DONE]`/EOF 收尾语义不变。
- 回归测试：`openai_stream_role_only_chunk_must_not_terminate_early`（真实网关字节形状：role-only 提前收尾 / 同块 tool_calls+finish_reason / usage-only 跳过三合一）。
- 门禁：cargo test core 195/195、cli 9/9、workspace 无 FAILED、clippy 0 告警。
- 提交：`42c3fa5`（分支 chore/91-92-real-env）。

## 验收记录
（S6 填写）
