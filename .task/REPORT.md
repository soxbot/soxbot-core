# M2 执行报告（subagent 等价形态 · m2-approval-strict）

- 分支/树: m2-approval-strict @ /Users/liangbo/Development/onedotnet/soxbot-m2
- 基线: main@80c1e30 (含 M1 base prompt v8)
- 提交: 48effb0 (11 files, +584/−77)
- 实际轮数/耗时: 单任务包一次交付, ~50 分钟, 未触及超时

## AC 达成
- [x] ApprovalMode + Auto/Strict 两变体; trait + approve_fs_read/approve_fs_write (默认 Allow 零扰动)
- [x] AutoFsGate: 读放行/写提问; bash/net 全放行 (Q1A); always-allow 短路
- [x] StrictGate: 读/写/bash/net 全提问; always-allow 短路 (Q5: 接受后本会话 always-allow)
- [x] LedgerGate fs 拒绝入台账 (对齐既有 bash/net 语义)
- [x] ToolErrorKind::FsReadDenied/FsWriteDenied + i18n TeMsg79/80 三语
- [x] registry fs_gate_check: 8 个 fs/search/git 工具读侧 + 3 个写侧全部挂闸门
- [x] runtime ApprovalMode/ApprovalPolicy: auto-mode/strict 新值 (parse/to_mode/from_mode/schema enum 同步)
- [x] /policy slash 命令: 无参显示当前档; 带参 hot-set + config 持久化 + reload
- [x] --approval-policy 新值 auto-mode/strict (老值 auto/ask/deny/deny-readonly 零变化)

## 字面值口径 (业主裁定 A 的落地形态, 收口时待确认)
- `auto` (CLI+config+slash): **保持旧语义 = bypass 全放行** (Q2 明示「维持 bypass」+ A 裁定「旧行为兼容」)
- `auto-mode`: 新 auto 档 (读放行, fs 写需同意)
- `strict`: 严格档 (读写全问)
- `bypass`: `auto` 的显式别名 (指向同一 AutoApprove)
- 即: **旧脚本/旧 config 零扰动; 用户改用新档位需显式 `/policy auto-mode` 或 `--approval-policy auto-mode`**

## 门禁
- unit PASS (workspace 28 目标全绿)
- coverage PASS (区域 94.20% ≥ 94%)
- ci-check PASS
- locale-robust PASS
- i18n hardcoded 0 行 == 基线 0 (self-test 过)

## 测试新增
- t196_m2_auto_fs_gate (auto 档: 读不问/写问/AlwaysAllow 短路)
- t196_m2_strict_gate (strict 档: 读问/Deny 带 reason/AllowOnce 不短路/AlwaysAllow 短路)
- t196_m2_stack_modes (bypass 零变化/auto 写拒/strict 读拒/label 可达)
- 既有 t178_settings_table + p3_slash_completion 2 处钉子同步

## 边界注记
- fs_gate_check 挂在 registry 层 (parse 之后、sandbox 之前) ⇒ strict 档的「读审批」先于沙盒拒绝;
  越界路径先问后拒属设计内 (提问文案含路径, 用户可判断)
- codemode 嵌套执行经 PendingGate 委托同一栈, fs 拒绝同样进入台账 (ADR 红线: 审批不因沙箱豁免)
