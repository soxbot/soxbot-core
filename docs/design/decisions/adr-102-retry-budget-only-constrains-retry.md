# ADR-102：重试预算只约束 Retry 类——Pause 终局判定不受 `retryMaxAttempts=0` 屏蔽

- 状态：Accepted（2026-12-28）
- 关联：修订 [ADR-041](adr-041-orchestrator-transient-retry.md) Amended §5 的判定顺序；轻轨

## 背景

排查「测试每次半小时以上」时（core 9 条测试各 ~325s，合计占串行时间 96%），
根因是测试 mock 脚本耗尽被归为 `Network` 错误，走生产重试退避 10 次共 303s。
修法之一是让测试构建缺省 `retryMaxAttempts=0`（关闭重试）。

落地时暴露出一个**生产语义边界缺陷**：`RetryPolicy::decide()` 把「预算耗尽」检查
放在变体匹配**之前**：

```rust
if attempts_used >= self.effective_max_attempts() { return Fail; }
match err { 401 | 403 => Pause(Credential), 402 => Pause(InsufficientBalance), … }
```

于是 `retryMaxAttempts=0`（用户显式关闭自动重试的合法配置）会把 401/403/402/
余额 429 一并降级为确定性 `Fail`——用户拿不到「API key 无效 / 余额不足」的行动指引，
只能看到一个裸的 HTTP 错误。这与 ADR-041 Amended §5「401/403 = Pause(Credential)：
**终局不重发**」矛盾：Pause 不是重试，是「告诉用户怎么办」，不应被重试预算约束。

## 决定

1. **判定顺序 = 先定性、后看预算**。`decide()` 入口只保留 `got_payload ⇒ Fail`
   的防御兜底；预算检查下沉到**三个真正返回 `Retry` 的出口**：
   - `_ =>` 瞬时类兜底分支（Network / 非总超时 / 坏载荷 / 空响应 / 5xx）；
   - `StreamErrorKind::Transient | RateLimit` 分支；
   - `decide_429` 的限流分支（余额词命中已先行返回 Pause，不受影响）。
2. **不变量**：对同一输入，`Pause` / `Fail` 的结论与 `max_attempts` 取值无关；
   `max_attempts` 只决定 `Retry` 是否退化为 `Fail`。
3. **`got_payload` 兜底优先级不变**：已收载荷时无论错误类别一律 `Fail`（AC-7b）。
4. 测试 `budget_never_masks_pause` 钉住上述不变量，并以 429 限流类作对照
   （同样输入下仍受预算约束）。

## 后果

- `retryMaxAttempts=0` 的用户在凭据/余额类错误下仍能拿到行动指引；关闭重试
  不再顺带关闭「告知」。
- 测试构建可安全缺省零重试：脚本耗尽立即 `Fail`，不再空等退避。
  core 单测 331s → 10s（1378 条非重试测试的本来耗时仅 ~42s）。
- 不改 `ProviderError` 变体面、不改 `RetryEffect` 形状、不改 journal/config 键；
  仅 `decide()` 内部判定顺序，属内部面修正。
- `is_retryable()` 接缝不受影响：它对 401/402/403 本就返回 false，与 `decide`
  仍一致（`seam_is_retryable_agrees_with_decide` 继续钉住）。
