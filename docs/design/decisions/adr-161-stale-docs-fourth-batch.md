# ADR-161：过时表述清理（第四批）—— 已生效的标成"暂未生效"

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=1`，`gates=scoped,ci-check,i18n,capability-matrix`）
- 状态：accepted

## 1. 背景

第三批（ADR-160）之后继续扫「阶段编号 + 未/暂未/后续/属 T<NN>」的表述。
本批的候选共 **157 条**，逐条核对后**绝大多数是准确的**：

- **issue 内任务编号**（`#176 T3`、`#108-T3`、`#169 T3`、`#232 M4`…）——是**出处标注**，
  不是路线图阶段理由，**不该改**（改了会丢 provenance）。
- **历史说明**（「此前『取锁即返回』是 T12 侦察确认的欠账」）——说的是**过去**的状态，准确。
- **计划指向**（「e2e 真云属 T13」）——不是「已实现」的声明。
- **可选注入语义**（`None` = 未接线 = fail-closed）——描述参数语义，与实现一致。

真正与实现相反的，本批找到 **4 处**，都在 `shell-tui` 与 `core::project` 的**模块头 / 常量文档**。

## 2. 本批处置（4 处）

### 2.1 `shell-tui/src/layout.rs`：两个常量标着「暂未生效」，其实**都在生产用**

| 常量 | 旧文档 | 事实 |
| --- | --- | --- |
| `LayoutSpec::BODY_MIN_LINES` | 「M4 折叠规则启用，**暂未生效**」/「M1 仅登记——不改行为」 | `render::build_frame` 在 reserved 把正文挤到低于此值时**折叠状态区**（`render.rs:970-974`，`render::fold_status_summary`） |
| `LayoutSpec::SHELL_TASK_RETAIN_SECS` | 「M3 启用，**暂未生效**」 | `cli::tui_session` 的 `ShellToolTracker` **按它收走**已完成节点（`tui_session.rs:1935-1938`） |

同一段还漏了 `SMALL_SCREEN_MIN = 14`（`render.rs:942` 在用、低于此值状态树/events/hint 让位）。
四处改为**指向使用点的实述**，并把该常量补进「数值口径」清单。

### 2.2 `shell-tui/src/slash.rs` 模块头：命令数写 12 / 23，实为 **53**；且说「其余 Action 交上层 handler（T9/T12 接线，M1a 未接线）」

- `COMMANDS: [&str; 53]`（编译期常量，补全真源）——12 / 23 是 M1a / M1c 时期的旧数。
- 上层 handler 早已接线：`cli::tui_session` 里 `SA::` 分派 **88 处**。
- 改为：写明命令数以 `COMMANDS` 为真源（53 条）、**本模块只做解析（无 IO）**、动作由上层分派。

> ADR-159 修过 `shell-tui/src/lib.rs` 的「斜杠命令 12 个」，**没扫到同文件家族里的 `slash.rs` 模块头** ——
> 这类「同一事实写两处、只改一处」是本轮系列缺陷的共同形态。

### 2.3 `core/src/project/mod.rs` 模块头：「后续：T10 CLI/TUI 最小表面（接线，见 #231）」

#231 早已关闭、接线面已落地：`soxbot project [status|policy]`（`cli::project_cmd` + `main.rs`
分派）、`/project` 斜杠命令、层 5 由 `plan_context` 驱动、`Hold → WakeRecord`、
`sweep_wait::Escalate → classify`、`resolve_policy` 接进 `agent::run`。改为列出**已落地**清单。

## 3. 核对后保留（准确，不动）

| 位置 | 为何准确 |
| --- | --- |
| `shell-tui/src/state.rs`「M1a 恰 7 态；queued/waiting-input 属 M1b」 | `TuiState` 确实 7 变体（Idle/Thinking/Tool/Approval/Producing/Done/Failed），无 queued/waiting-input；它们以**旁路提示**（`queued_notice`）实现 |
| `runtime/src/daemon.rs`「T10 `stop` 属后续」 | `lifecycle` 只有 `probe_socket` / `start`，**无 stop API**；`runtime stop` 仍 `exit EXIT_RUNTIME_NOT_WIRED` |
| `cli/src/init.rs`「`RuntimeError::Display` 的中文未迁（T5 面）」 | `Display` **恒 zh**（`error.rs:906-911` 明写），多语言走 `message(lang)`——结论成立 |
| 全部 `#NNN Tn` / `Tn-…` 形态 | issue 内任务编号 = 出处标注，非路线图理由 |
| 历史说明（「此前…是欠账」） | 描述过去状态，准确 |

## 4. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/classify-change.sh` | `files=3 track=light contract_check=1 gates=scoped,ci-check,i18n,capability-matrix` |
| `bash scripts/test-scoped.sh` | **PASS**（`shell-tui::slash` 22 passed 等） |
| `bash scripts/check-capability-matrix.sh` | `checked=11 violations=0 → PASS` |
| `python3 scripts/check-i18n-hardcoded.py` | **0 行 == 基线 0 行** |
| `bash scripts/gate.sh ci-check` | **PASS** |

## 5. 边界与老实说

- **零生产行为改动**：3 个文件全是注释 / 文档。
- **为什么这批只有 4 处**：157 条候选里 95%+ 是 issue 编号引用（该留）或准确的计划指向。
  「阶段编号用错当理由」这个根因的**存量**经过五批（ADR-152/153/158 §5/159/160/161）已基本见底：
  本批是从 157 条里筛出 4 条，命中率已从第一批的"满眼都是"降到个位数。
- **仍无法断言清零**：本仓注释量大（`crates/` 4 万行级），只能按关键字扫 + 人工判；
  「同文件家族只改一处」仍是这类缺陷的复发形态（见 §2.2 的 `slash.rs`）。
