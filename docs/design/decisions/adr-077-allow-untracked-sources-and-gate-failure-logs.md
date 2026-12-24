# ADR-077：`sync-standard.sh --allow-untracked-sources` 与门禁失败留痕

- 状态：Accepted（2026-12-24）
- 关联：ADR-076（登记了「`sync-standard.sh` 因 `docs/agents/` 被移出 Git 跟踪而永久 fail-closed」这个未修缺口）

## 背景

两处「有缺口但未修」在 0.12.3 发布后被业主选定为下一批：

1. **标准同步永久 fail-closed**：开源化提交（`4bffb17` / `d2addbd`）把 `docs/agents/**`
   与 `.pi/agents/**` 移出 Git 跟踪（`.gitignore:61` / `:22`）⇒ `scripts/standard-map.txt`
   的 15 条映射里有 **14 条**真源不在 `HEAD` 中（实测 `git cat-file -e HEAD:<src>` 全失败）。
   `sync-standard.sh` 的 `git cat-file -e "HEAD:$src"` 守卫（S6/F3「提交级溯源」）因此对
   14 条必然失败 ⇒ 实测 `PI_AGENT_DIR=<tmp> bash scripts/sync-standard.sh` 得 **rc=1**，
   整条同步只能手工 `cp`（无备份、无 Z9 差集清理、无 manifest）。
2. **门禁失败不留诊断**：`gate.sh` 的 `run_unit()` 原先裸跑 `cargo test --workspace`
   ——既没有 `gate_run` 的超时包装，也不写 `target/gate-logs/`；而 `release-gate.sh` 把
   `gate.sh all` 的输出捕获成 `GATE_OUT` 后只 grep `[PASS]/[FAIL]/GATE SUMMARY` 行，
   其余全部丢弃。后果是 0.12.3 发布门 round 1 的 `unit` FAIL **事后无法取证**
   （哪条测试红、为何红），只能复跑观察。

## 决定

### 1. `sync-standard.sh` 新增 `--allow-untracked-sources`（默认行为不变）

- **默认**（不带旗标）：仍 `ERROR: 真源不在 HEAD 中` 并 rc=1。负例 `TC-8-7` 测的就是这个默认。
- **带旗标**：真源在 `HEAD` 中 ⇒ 清单哈希仍取 `HEAD:<src>` 提交对象（与默认口径逐字一致）；
  不在 `HEAD` 中 ⇒ 哈希取**工作树**内容，该 manifest 行第 4 列标 `worktree`，
  头部记 `untracked_source_files=N`（当前 14）。
- 工作树侧的**符号链接检查**（`[ -L "$S" ]`）与 `[ -f "$S" ]` 存在性检查对两条路径**都仍然生效**。
- 不是默认放宽：把「无法溯源」变成**显式可见**（`worktree` 列 + 头部计数），而不是静默 cp。

### 2. 门禁失败留痕（不改任何判据）

- `run_unit()` 改为：`run-with-timeout.sh $GATE_CMD_TIMEOUT cargo test --workspace 2>&1 | tee <log>`
  ，rc 取 `PIPESTATUS[0]`（被包装命令自身，不从 `tee` 取）；失败时打印 `gate_log_tail`
  （末 20 行，含失败测试名与 panic 位置）并给出完整日志路径 `target/gate-logs/unit-run.log`。
- `release-gate.sh` 把 `GATE-ALL` 的全量输出写到 `target/gate-logs/release-gate-all.log`
  并在输出里打印该路径（`target/` 已被 `.gitignore`）。
- 只加留痕，**不改**任何门禁的通过/失败判据、阈值或三态语义。

## 兼容性

- 公开 API / 协议 / 环境变量：**零变化**（本轮只动 `scripts/**` 与文档）。
- `sync-standard.sh` 的**默认** CLI 行为不变；新旗标是增量开关。
- 威胁矩阵（`docs/principles/threat-matrix.md`）按 #63 方案 b 同提交重核：
  脚本 sha256 声明 → `d9f65b95…`，self-sha256 → `2d266974…`；37 条语义锚
  `MISMATCH=0 UNCOVERED=0 STALE=0 BASE=1`（实测，锚层未改，本次只重算两个必改点）。

## 验证

- `bash scripts/sync-standard.sh`（无旗标）→ rc=1（默认 fail-closed 保持）
- `bash scripts/sync-standard.sh --allow-untracked-sources` → rc=0、`已同步 15/15 个文件`、
  `untracked_source_files=14`、14 行带 `worktree` 列
- `bash scripts/gate.sh unit` → PASS，`target/gate-logs/unit-run.log` 220 KB / 32 条 `test result`
- 注入失败测试后 `gate.sh unit` → `[FAIL] unit`，日志尾部含 `injected_failure::injected` 与 panic 位置
- 威胁矩阵：`MISMATCH=0 UNCOVERED=0 STALE=0 BASE=1`、`mx_self` → `OK`

## 边界（未做）

- `--allow-untracked-sources` 下那 14 条 manifest 行的哈希取自**工作树**，不是提交对象
  ⇒ 不构成提交级溯源（这正是 `worktree` 列要说明的事）。这是本仓把标准真源移出跟踪的
  直接后果，不是本开关能消除的。
- `TC-8-7` 等标准同步负例组在开源检出下由 `INTERNAL_DOCS_PRESENT=0` 判为 **NA**
  （内部流程文档缺席）⇒ 新旗标的行为目前**无负例覆盖**，只在上面「验证」里手工实测。

  **后续（`28f18fa`）**：该缺口已由 `scripts/negative-tests.sh` 新增的 **TC-SU-1** 补上，
  且刻意放在开源守卫**之外**——它的判据不依赖 `docs/agents/**`，只依赖
  「HEAD 已跟踪目录 + 工作树里的未跟踪文件」，因此在开源检出下同样可跑、可复跑。
  四条断言（默认仍 fail-closed / 旗标放行且 manifest 标 `worktree` / 旗标不打开符号链接
  防线 / 全在 HEAD 内时计数为 0）**各做过一次反向验证**：逐条改坏实现后对应断言确实转红
  （把旗标变默认 ⇒ (i) 红；去掉 `worktree` 列 ⇒ (ii) 红；计数写死 0 ⇒ (ii) 红；
  让旗标旁路符号链接检查 ⇒ (iii) 红）。negative 由 92/0 变为 **96/0**。
