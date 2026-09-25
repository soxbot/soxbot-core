# SP5 cache-hit/成本量化证据（TC-C4-1 · #101 AC-4/F8）

- 执行：`cargo test -p soxbot-core --test sp5_cache_probe -- --ignored --nocapture`（真云门禁）
- 日期：2026-09-24 · 耗时 14.72s · 探针：crates/core/tests/sp5_cache_probe.rs
- 前置：`JINGYUAN_API_KEY` @ gateway.jingyuan.ai/v1 · 模型 `glm-5.3` · 非流式直调（`stream:false` ⇒ usage 直读；不触碰 M1a 流式 client 的「省略 usage」裁定面）

## 量化结果

| 变体 | prompt_tokens | cached_tokens | 命中率 |
| --- | --- | --- | --- |
| ① 预热（写缓存） | 8630 | 0 | — |
| ② 同前缀复用（byte-identical） | 8630 | 0 | **0.0%** |
| ③ 能力变体·工具段 suffix 追加 | 8846 | 0 | 0.0% |
| ④ 能力变体·工具段 prefix 前插 | 8846 | 0 | 0.0% |

## 结论（如实）

1. **量化机制层 ✅**：`usage.prompt_tokens` / `prompt_tokens_details.cached_tokens` 解析、比率计算、变体对比全部可执行（AC-4「可量化落档」的机制面成立）。
2. **命中率面：provider 面不可观测**——8630 token（远超常见 1024 缓存阈值）byte-identical 复用仍 `cached=0`。判定：**网关/glm-5.3 服务面未暴露 prompt 缓存（或需未文档化的显式开关）**——属 provider 能力项，非 soxbot 侧缺陷。
3. **设计含义（对任意 cache-bearing provider 仍成立）**：能力块/工具段应 **suffix 追加**（保 byte-identical 前缀），**prefix 前插即全量重算**——prompt 组装纪律（`core::prompt::assembly`）维持「稳定段在前、变化段在后」。
4. **成本量化口径**：cached=0 ⇒ token 成本无折扣差；量化公式（`cached/prompt`）已由探针固化，provider 支持缓存后零改动生效。

## 后续

- 若切换/新增支持缓存的 provider：直接以本探针复测（`--ignored`），命中率自动落档。
- 流式面 usage 解析（计费/预算 M1c 面）：独立任务（M1a「流式省略 usage」裁定延续）。
