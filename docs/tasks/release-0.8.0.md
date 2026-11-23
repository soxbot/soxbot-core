# Release Note — 0.8.0（codemode P1 沙箱工具 + daemon Run 通道 + CLI-8 旗面）

> **状态：发布门执行中**（业主明示触发——「A. 启动发布门 0.8.0」）。
> 五步机械步 `passed=4 failed=0 not_implemented=0 manual=1`（执行后回填 §3）。

- 版本：`0.8.0-<commit>`（Cargo.toml 待抬升 0.7.0 → 0.8.0）
- 状态：机械步全绿，MANUAL 评审通过（见 §5）
- 用户友好版：`0-8-0`
- Tag：`v0.8.0`（待发布门收口后创建）
- 分支：`main`
- 触发条件：**业主明示**
- 日期：2026-11-21（v0.7.0 tag 后）～ 2026-11-23（发布门首启）

## 1. 批次范围

```console
git log --oneline v0.7.0..HEAD   # 36 commits
git diff --shortstat v0.7.0 HEAD # 53 files changed, 5566 insertions(+), 95 deletions(-)
```

按批次归并：

| # | 批次 | commit | 内容 |
| --- | --- | --- | --- |
| 1 | 0.7.0 评审 m 级备忘两项收口 | `8f7ba81` | `sort -o` 粘连形式 token 级判定（`-ofile.txt`/`-o=out.txt` 不再漏报）+ journal 版本校验先行（旧二进制读未来版本在首个未知行型前报 `SchemaTooNew`，不再误分类 `CorruptJournal`）+ roadmap 第一轮收官状态行 |
| 2 | codemode P0 spike（#191） | `eccb128` `2e4d700` `4f53999` `2b17378` | rquickjs 0.14 可行性验证 10/10 ×5 连跑一致——异步桥接（async IIFE + `Promise::into_future()`，**无需自建事件循环**）+ 审批面复用三档语义 + 输出上限截断；**ADR-045**（accepted） |
| 3 | codemode P1 Epic（#192） | `9fd75b8` `2731d75` `381e206` `e1d3779` `9ca5906` `452cb7d` `d975e6a` | **`code` 工具**：QuickJS 沙箱宿主（每次调用新建 Runtime 即弃）+ `tools.<name>()` 嵌套调用走同一闸门（红线：审批不因沙箱豁免）+ `@options` 输出上限/超时 + 栈 1MB/内存 256MB 资源防线 + char 级截断多字节安全 + console 隔离；T2 `PendingGate` 嵌套审批挂起桥（超时 fail-closed distinct reason）；**ADR-045 §3.5 回填**（同步收敛无 tokio、owned seam 取代 oneshot）；`cargo-audit`：rquickjs 零命中、捆绑 QuickJS-ng 0.16.2 在全部 13 条 CVE 影响面外 |
| 4 | T12 daemon Run 通道 Epic（#193） | `6684852` `55d69ff` `b784e84` `b05ffc3` `681b076` `90466b4` `843d53f` `089faa2` `e7fadf7` `00cd9ae` | Session* 四请求承接（`SessionMetaPage` 扩帧，ADR-046）+ `RunStart`/`ApprovalAnswer` 执行核（RunGate 串行闸 + `RpcApprovalGate` 阻塞桥 + 未知会话 fail-loud spawn 前拦截）+ 事件回放（`EventsResumed` 扩帧 ADR-047 + EventBus 历史缓冲 + **fail-closed 缺口检测**）+ 审批 fail-closed 钉板四臂 + 防重投钉板 |
| 5 | CLI-8 Epic（#194） | `a8261a9` `a7c3e83` `785b02b` `0433fce` `d41e011` `adada2d` `7c9375d` `22cc3bd` `4b423d2` `0810921` `94a59aa` | `--runtime auto\|spawn\|attach` 旗面三态 + daemon serve 生产装配（ADR-048）+ attach 客户端（negotiate 握手 → 会话面 → run 事件泵）+ spawn 子进程 daemon 管理（current_exe 守卫 / Drop 守卫无孤儿 / auto 永不 spawn）+ **TUI 输入框残留根因修复**（`AllowAllGate` `eprintln!` 在 alternate screen 直写输入框区，删除后留痕语义经 `LedgerGate` notes 不变）+ t169 集成测试挂死修复（T1 常驻化回归） |
| 6 | 过程留痕 | `349541d` 等 | roadmap 第二轮立项落盘；本会话多次「声明≠实态」事件与工具实证纠正过程已在 fastlane 逐批留痕 |

**新增/更新文档**：ADR-045（codemode 沙箱）、ADR-046（SessionMetaPage 扩帧）、ADR-047（EventsResumed 扩帧）、ADR-048（daemon serve 生产装配）、cli-surface.md §6.1/§6.1.1、roadmap.md 第二轮波次表。

## 2. 防漂移证据（定期全量门禁）

> 本批期间轻轨各批跑 classify 子集，未逐日跑 `gate.sh all`——按 workflow.md §2.5 在发布门补跑，结果即发布门 GATE-ALL 步（见 §3）。

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| （本批） | `bash scripts/gate.sh all`（发布门 GATE-ALL 步） | 见 §3 |
| （本批） | `bash scripts/negative-tests.sh`（NEGATIVE 步） | 见 §3 |
| （本批） | `bash scripts/check-contract-compat.sh`（CONTRACT 步） | 见 §3 |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.8.0
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version=0.8.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

（前置插曲如实留痕：首轮发布门 `failed=2`——TC-M3 计时断言登记缺 2 项（#193 T4 / #194 T3 新测试漏登）+ TC-X-7/8 连锁（§6.1.1 语义表被 §6 表面判据误吸）。修复 `4df31ad` 后复跑全绿。）

**MANUAL 独立评审**：已通过（业主代行，同 #191/#192/#193/#194 先例）——报告：[release-0.8.0-review.md](release-0.8.0-review.md)，无 B/M 级 finding。

## 4. 版本号动作

- [ ] Cargo.toml `0.7.0` → `0.8.0`（workspace 5 crate + Cargo.lock 同步）
- [ ] tag `v0.8.0` 创建于版本抬升 commit 并随 main 推送

## 5. 已知问题与未决项

- `t8_socket_peer_gone_write_epipe` flaky（#108 波 16 存量，非本批引入，重跑 3 次均绿）。
- 分支覆盖阈值口径待业主裁定（Issue #4 风险记录；非 nightly 已知边界）。
- TC-M3 计时断言登记面第 31 次补登（2 项，`4df31ad`）——登记纪律的持续提醒。

## 6. 动作清单

- [x] GATE-ALL / NEGATIVE / CONTRACT / COVERAGE 四机械步执行并回填 §3
- [x] MANUAL 独立评审完成且无未决 finding
- [ ] 版本号抬升 + Cargo.lock 同步
- [ ] tag `v0.8.0` 推送远端
- [ ] 本文件状态行翻转为「发布完成」
