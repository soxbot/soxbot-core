# ADR-119：预存问题与覆盖率欠账清理（`sha256_hex` 名副其实 + 三处补测）

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #229 收口后的清债批次（上一轮选项 D）；ADR-110 §3、ADR-114 §4、ADR-118 §3

## 1. 背景

Epic #229 收口（判定层 + 落盘面 + 接线面 + 诊断读库）之后，账上还剩四笔小债：

| # | 债 | 出处 | 性质 |
| --- | --- | --- | --- |
| 1 | `project::model::sha256_hex` **名不副实**（名字叫 sha256，实算 FNV-1a 64 bit） | ADR-114 §4「预存问题」 | 正确性 + 可误读（安全类） |
| 2 | `provider/retry.rs` 新增生产区域 88.89%（< 90） | 上一轮 coverage 输出 | 覆盖率 |
| 3 | `agent/run.rs` 新增生产区域 97.26% | 同上 | 覆盖率 |
| 4 | `tui_session.rs` 运行中 `/project` 分派臂新增区域 0.00% | ADR-118 §3「诚实登记未做」 | 覆盖率 |

## 2. 裁定与改法

### 2.1 `sha256_hex` 名副其实（**不是改名，是改实现**）

ADR-114 §4 当时把这条列为「改名会触及 T3 公开面，另开 Issue」。本轮复核后**推翻「改名」这个方案**：
问题不在名字，在**实现**——名字是对的，算的东西是错的。

- **改法**：`project::model::sha256_hex` 的函数体换成 `crate::encoding::sha256_hex(text.as_bytes())`
  （真 SHA-256，FIPS 180-4，小写十六进制 64 字符）。**名字保留**，公开面零变化。
- **同一事实只有一处**：`project::model::sha256_hex` 现在是 `encoding::sha256_hex` 的 `&str` 入口，
  不再有第二份摘要实现。这与 #230 已做的「`version_token` 换真 SHA-256」收敛到同一实现。
- **判据**：新增 `sha256_hex_is_really_sha256` —— 取 FIPS 已知向量（`abc` 的标准值）+
  与 `encoding::sha256_hex` 相等断言 + 1 字节差分改变摘要。任何非 SHA-256 实现都会立刻红。
- **影响面**：`resolve_intent` 的 `text_sha256` 比对、`ContextItem::source_version`（上下文项版本）
  都随之变成 64 hex 真摘要。**无落盘数据依赖**：`text_sha256` 是 `Option`（`None` = 不校验），
  `source_version` 未进库（`grep` 确认 `session/` 与 `project/store.rs` 都不存它），故无兼容迁移。
- **文档同步**：`memory.rs` 的 `version_token` 注释改写（不再说「model 的 sha256 实为 FNV-1a」，
  改为历史说明 + 指向本 ADR）。

### 2.2 `provider/retry.rs`：补预算耗尽分支测试

未覆盖的是 `StreamError` 的 Transient / RateLimit 共用一个出口里的
`if attempts_used >= self.effective_max_attempts() { return Fail }`。

- 新增 `stream_transient_and_rate_limit_fail_when_budget_exhausted`：两类各跑一遍，
  **两侧都断言**（未耗尽 ⇒ `Retry`，耗尽 ⇒ `Fail`）——只断言 Fail 一侧会被「恒 Fail」蒙过。

### 2.3 `agent/run.rs`：补 `text_round_is_delivery` 两个出口

未覆盖的是编号识别的两个 `continue`：`n` 不在 `1..=4`（如 `5.`）与行首小数（`.` 后紧跟数字）。

- 在既有 `text_round_is_delivery_recognizes_four_section_contract_only` 里补三条断言：
  `5.–8.` 不算契约、`1.5 …` 不算编号、`1)5 …` 仍算编号（对照：小数判据只对 `.` 生效）。

### 2.4 `tui_session.rs`：补运行中 `/project` 分派臂测试

ADR-118 §3 登记的那条 0.00%：`#231 W4` 的 `SA::Project` 有**两处**分派面，Mock 单屏只走了非运行态那处。

- 新增 `project_during_run_prints_diagnostics_instead_of_queueing`：runner 睡 300ms ⇒ `/project status`
  提交时 running 仍为 `Some`（走运行态臂）；断言诊断行进帧 + **无**「（排队第」回显
  （与既有 `quit_during_run_exits_instead_of_queueing` 同款口径）。

## 3. 诚实边界

- **不承诺**：本轮只清这四笔债，不新增功能、不改行为。
- `tui_session.rs` 的运行态臂覆盖率由 0% 提到有覆盖，但该文件基数大（3 万+ 行），
  整体区域覆盖不由这条显著变化——判据看的是「新增生产区域」，这条改动把新增区域覆盖率拉回。
- 两笔 coverage 债的「新增区域」口径随 HEAD 移动而变化：它们是 `origin/main..HEAD` 的 diff 算出来的。
  本轮之后若再改这两文件，新 diff 会重新计算（属机制正常行为）。

## 4. 后果

- `project::model::sha256_hex` 名实相符，`version_token` / `source_version` / `text_sha256` 三处
  同源同一个 SHA-256 实现。
- 上一轮 coverage 输出的两笔 < 90 欠账与一处 0% 盲区全部清零。
- 预存问题清单（ADR-114 §4）里「`sha256_hex` 改名」一条**关闭**（以改实现代替改名）。
