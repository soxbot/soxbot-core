# Release Note — 0.2.0（M1b「可靠干活」收官）

- 版本：`0.2.0`（workspace Cargo 版本；完整版 `0.2.0-<commit>` 以构建产物为准）
- 用户友好版：`0-2-0`
- Tag：`v0.2.0`（**未打**——沿用 M1a 惯例：版本以 Cargo + 本 Release Note 为准，业主明示时补 tag）
- 分支：`main`（合并即发布；无独立 `release/*` 分支——与 M1a 同口径）
- 触发条件：**业主明示**（Epic #98 收口指令）
- 日期：2026-09-24

## 1. 批次范围

```console
git log --oneline 4f4f91e..HEAD   # 37 commits（M1a 收官点 → 本版）
```

三次批次合并（merge commit）：

| # | commit | 批次 | 内容 |
| --- | --- | --- | --- |
| 1 | `d8f0eb7`（PR #102） | 批 A #99 | queued/waiting-input 九态 + `--approval-policy` + bash 越界检测 + 技能热重载 `/reload`（方案 b） |
| 2 | `caebc0c`（PR #103） | 批 B #100 | Run 图编排（拓扑驱动/非法图校验）+ Artifact 库（D-3 方案 C）+ journal 重放续跑（指纹裁决）+ TUI 节点计数 |
| 3 | `a8cc8ee`（PR #104） | 批 C #101 | web/fetch（零新依赖）+ 审批闸门（C-2 fail-closed）+ keychain（C-1 ENV>keychain）+ config schema（F6 容忍）+ SP5 量化落档 + daemon cancel（≤100ms）+ EventBus 背压（F7 机制面） |

验收：A− 92 / A− 91 / A− 90（`docs/tasks/issue-99-acceptance.md`、`issue-100-acceptance.md`、`issue-101-acceptance.md`）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-09-24（批 C T5/T6 时点） | `bash scripts/gate.sh all` | workspace 462/0 · clippy 0（commit `0ec6945`/`b9af61a` 申报） |
| 2026-09-24（批 C T7） | `bash scripts/gate.sh all` | **10/0** · coverage **95.03%** ≥95% R6 跨线（commit `8420fb7`） |
| 2026-09-24（S6 验收基线） | 全量计数 | workspace **476/0**（`cargo test --workspace`） |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.2.0
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version=0.2.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

GATE-ALL 内含：unit 1/0 · coverage **95.03%** ✓ · conformance/smoke/perf/e2e/ci-check/standard/locale-robust/mapping 全绿；CONTRACT 2/0；NEGATIVE **193/0**。

> 插曲（已修复入账）：首次发布门运行暴露两处盲区——① cli→soxbot-core 组合根边未登记白名单（M1a #94 即存在；gate.sh all 不回放负例，首次全量回放暴露）⇒ 白名单登记 + cli 侧 TC-AC2-1 镜像四元对齐；② 五 crate 骨架身份测试冻结版本字面量 `0.1.0-dev` ⇒ 全量解冻改 `env!(CARGO_PKG_VERSION)` 自同步（24643eb + e18b6af）。

## 4. MANUAL 步（独立评审登记）

- 执行方式：主代理代行（pi-subagents 0.71.0 车道回归不可用——三批一致偏离，已登记）。
- 结论：批 A/B/C 独立验收全部通过（A− 92/91/90），无未决 finding；机械断言（R1 无 CI/身份单一/无 Co-authored-by/依赖白名单/零 unsafe/零 dbg!·todo!）三轮 PR 终审全绿。
- 真机走查：#[ignore] 套件 6/6 过（keychain 真机往返/真网 fetch/禁网负向/SP5 探针 15s/throughput_30s 零丢失）+ 真云回归 `e2e --real` 与 `smoke --real` 全过（glm-5.3）。
- **结论落盘产出**：`docs/tasks/issue-99-acceptance.md`（A− 92）· `issue-100-acceptance.md`（A− 91）· `issue-101-acceptance.md`（A− 90）· 本文件（发布门 + 真机走查记录）——MANUAL 完成。

## 5. 遗留（不阻塞本版）

1. F7 p99 基线对照 bench → M1c（生产 serve_until caller 落地后）。
2. SP5 命中率 0%（网关面不暴露缓存——provider 能力项）；更换支持缓存的 provider 后 `sp5_cache_probe --ignored` 复测。
3. 流式 usage 解析 → M1c 计费/预算面。
4. `events.resume` 协议面 UNSUPPORTED 至 M7（业主裁定 D-4）。
5. #2 media-render spike 维持原状（业主裁定）。
