# ADR-056：0.9.0 发布批次的契约兼容说明

- 状态：Accepted（2026-12-07）
- 关联：`docs/tasks/release-0.9.0.md`、ADR-055（同判例先例）、Issue #197/#211/#209/#210/#202

## 背景

0.9.0 批次（`v0.8.1..release/0.9.0`，144 提交）触及契约类不可逆面
（`Cargo.toml` 版本号递增、`RunEvent` 新变体、journal 新 kind、config 新段），
按 L2 准入要求补本兼容说明。

## 契约面清单与兼容性

1. **版本号**：`workspace.package.version` 0.8.1 → 0.9.0（发布门语义，非 API 变更）。
2. **`config.decision` 段**（#197 → 三档 → #211）：`jev` 段废弃，新 `decision` 段
   （model/high/mid/low/midThreshold/threshold/timeoutMs/showInTui/approvalAssist）。
   兼容性：旧 `jev` 段 load 期自动迁移，两版后移除；缺段 = 逐字节零变化。
3. **`models.json` role 字段**（decision-model D1）：新增 `"role": "decision"` 可选字段，
   缺省 `execution`——旧 models.json 逐字节不变仍有效。
4. **`RunEvent` 新变体**：`IntentRouted`/`IntentRoutedDisabled`/`ApprovalAdvised`——
   只增不改；TUI/CLI match 全部显式处理。
5. **journal 新 kind**：`intent-route`/`approval-assist`/`delegate.verdict` 等
   （ADR-055 第 3 条）：只增不改，读取路径向后兼容，存结构不存渲染句。
6. **`PromptHook` 签名**（#211 A1）：`Fn(&str)` → `Fn(&ApprovalRequest)`——
   **内部 trait 面**（host/cli 内部消费，无外部 API 消费方），两桥零语义变化已由测试钉板。
7. **`/policy` 热切换语义修正**（#196-M2）：行为修正（热切换真正生效），非接口变更。

## 兼容性结论

全部为**只增不改**或**内部面修正**；旧配置（含旧 `jev` 段）自动迁移；
无字段级协议变更（L3 已核：无 .proto 改动）。L1 满足。
