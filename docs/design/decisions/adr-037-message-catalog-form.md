# ADR-037：消息目录形态（`enum Key` + `catalog!` 宏 + 棘轮门禁）

- 状态：`accepted`（#169 T1–T5 实施已落地；本文将已固化的决策与判例成文化）
- 日期：2026-10-26
- 关联：[ADR-035](adr-035-multilingual-locale-and-prompt-english.md)（本文是其 §2.4「第二刀」的形态决策记录）、
  [ADR-023](adr-023-tui-presentation-fidelity.md)（TUI 呈现层——TUI 文案由此经 `tui_style::lang()` 全局态取词）、
  Issue #169（T1–T8 任务源，本文记 T1/T2/T3/T4/T5 的形态结论）
- 记录人：liangbo-odn（liangbo@onedotnet.com）

## 1. 背景

ADR-035 第一刀（`7c8e2b3`）只做了 prompt 面。第二刀（#169）开工时的两个数字：

- ADR-035 §2.4 初稿记「947 行」——**早期人工粗测，未复核，错误**；
- 同一棵树（`7c8e2b3`）用 #169 T2 扫描器实测 **1285 行**（cli 524 / core 431 / runtime 264 / shell-tui 51 / protocol 6）。

这两个数字的差异本身就是立项依据：**没有机械口径，规模判断就是错的**。#169 实施全程（T1–T5）
的规模演进：

| 时点 | 树 | 口径 | total | 分crate |
| --- | --- | --- | --- | --- |
| 立案 | `7c8e2b3` | 扫描器 `2a95a98`（口径⑤：只计代码行 + 含 CJK 字面量） | **1285** / 74 文件 | cli 524 / core 431 / runtime 264 / shell-tui 51 / protocol 6 |
| 同口径复测 | `7c8e2b3` | 同上 | **1277** | 与 1285 差 8 行，系早期脚本细节差异（Issue §1.4 已登记，未逐行对齐） |
| T3–T5 完成 | `3649f67` | 扫描器 `3649f67` | **303** | cli 246 / shell-tui 51 / protocol 6 |

## 2. 决策

### 2.1 `enum Key` + `catalog!` 宏（否决 gettext / fluent / HashMap）

```rust
catalog! {
    // 键名: [zh 面, en 面, ja 面]
    SomeKey: ["中文", "English", "日本語"],
}
```

生成：`Key` 枚举 + `get(self, lang)` **穷尽 `match`**。三语缺一 ⇒ 编译失败（AC-2/AC-6 由编译器保证，
不靠测试覆盖）。

否决理由：gettext/`.po` 引入运行时依赖且与单二进制约束冲突；fluent 的复数/性别特性对 zh/en/ja
收益为零；`HashMap<String,String>` 拼错键只在运行时 panic。

### 2.2 `render(lang, &[&str])` 唯一取词入口 + arity panic

模板只支持 **`{}` 顺序占位符**（命名占位符 `{name}` **不支持**——T5-E 实施中曾批量误用
`{0}/{1}`，守卫当场全数拦截）。占位符数与实参数不符 ⇒ **运行时 panic**（fail-loud，
AC-6 形态）。代价：**调用点传几个参数没有任何编译期检查**——T4-D 实测踩中：`render(lang, &[])`
喂 1 占位符模板直接 panic，rc=101。这条代价是已知接受的，缓解手段是 AC-10 二进制 A/B。

### 2.3 双面分离判例（同一字符串两个语种要求相反时）

`journal`/交付契约③/`--export` JSON 等持久化与机器可读面**恒 zh**（`Display` / 显式 `Lang::Zh`），
**人类可读面**（TUI/CLI 输出/模型面）随 `lang`。判例族：`Plan.notices`（T4-A）、`ToolError`
（T4-E，serde 定制：`code` snake_case、`message` 按 lang 重建 JSON）、`SessionError`（T5-D）、
`RuntimeError`（T4-D）、`McpError`（T4-A）、`DecodeError`（T5-D）、`RuntimeWarning`（T4-B）。

### 2.4 棘轮门禁（AC-5 的机械判据）

`scripts/check-i18n-hardcoded.py` + `scripts/i18n-baseline.txt`：扫描面排除 `#[cfg(test)]`、
`crates/core/src/i18n/`（文案表本体）、`tracing`/`panic!`/`assert!` 诊断宏、`PROTOCOL_SENTINELS`
（ADR-030 哨兵逐字匹配）；baseline 只许**下调**。**self-test 的反向验证要求**：注入样本必须
`> baseline` 才判门禁非恒真——**基线高于实测时 self-test 必假**（#169 实施中因此强制下调基线 5 次，
判例：基线下调不是优化，是 self-test 有效性的前提）。

## 3. 规模口径演进（更正记录，T7 交付）

ADR-035 §2.4 的「947」已更正为上述 1285（修订提交），本文存档完整链：

| 数字 | 来源 | 判定 |
| --- | --- | --- |
| 947 | ADR-035 初稿（人工粗测） | ❌ 错误，已更正 |
| 1285 / 74 文件 | Issue #169 立案口径⑤（初版扫描器） | ✅ 立案采用值 |
| 1277 | Issue 同口径复测（`7c8e2b3` × 同脚本） | 与 1285 差 8 行，早期脚本细节差异（Issue §1.4 登记） |
| 1215 | 本 ADR 起草时复测（`7c8e2b3` 树 × 当前扫描器 `3649f67`） | 口径演进差异（扫描器豁免面多轮修订：诊断宏豁免、目录排除、哨兵），非错误 |
| **303** | 当前 HEAD `3649f67` | ✅ 当前值 |

## 4. 后果

- **正面**：三语缺一编译失败；取词单一入口；棘轮防回升；双面分离有成文判例可循。
- **负面（已知接受）**：arity 只能运行时 fail-loud（§2.2）；`Key::ALL.len()` 随键增长需同步
  `CATALOG_SIZE_FLOOR`（守卫存在，忘同步即红）；文案表本体 1900+ 行单文件。

## 5. 未竟事项（#169 剩余）

- `cli/tui_session.rs` 246 行：#112 走查后做（同文件热点协调）。
- `shell-tui` 51 + `protocol` 6：依赖方向阻塞（`ALLOWED_INTERNAL_DEPS=[protocol]`、`protocol = []`），
  需架构裁定，见 `tc_ac2_1_shell_tui_deps` 守卫。
