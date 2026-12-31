# ADR-172：`json_schema.required` 与 `#[serde(default)]` 的对账守卫

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=0`，`gates=scoped,ci-check,i18n,doc-flags`）
- 状态：accepted

## 1. 背景：ADR-171 §4 挂着的边界

ADR-171 补了 `known_keys()` 与 `json_schema()` 的**键集**双向守卫，并在 §4 明写三条未查：
类型漂移 · `required` 与 `#[serde(default)]` 是否一致 · 三层以上嵌套。本轮做第二条。

## 2. `required` 是什么承诺

`json_schema()["required"]` 是给用户与工具看的「**这些键不写就解析失败**」承诺。
它与 `Config` 结构里字段有没有 `#[serde(default)]` 是**同一个事实的两处表达**：

| 结构 | schema | 含义 |
| --- | --- | --- |
| 无 `#[serde(default)]` | 必须在 `required` 里 | 缺键 ⇒ `from_json` 报错 |
| 有 `#[serde(default)]` | 必须在 `properties` 但**不在** `required` | 缺键 ⇒ 用缺省值 |

任一侧漂移，schema 就在说谎：照 schema 写配置的人会以为某键必填（实际可省），
或以为可省（实际解析失败）。

## 3. 守卫的做法与实测

`json_schema_required_matches_fields_without_serde_default`：

- **取景**：`include_str!("config.rs")` 切出 `pub struct Config { … }` 体
  （实测体内**无嵌套大括号**，只有首尾各一个，所以按首个 `{` 与 `\n}` 切即可）；
- **抽字段**：逐行扫，遇 `pub <ident>:` 定名；**向上回看属性块**里是否出现
  `serde(default`（注释行跳过，属性块结束即重置标志）；
- **归一**：`snake_case → camelCase`，`schema_version` 是显式 `rename` 的例外，原样保留；
- **断言**：与 `json_schema()["required"]` 的集合**相等**（差集两个方向都空）。

**当下实测通过**（结构体 8 个必填键 = `required` 8 项：`schema_version` / `defaultProvider` /
`defaultModel` / `defaultThinkingLevel` / `sessionDir` / `approval` / `concurrency` / `logging`）。

**非恒真（回退验证）**：把 `required` 里的 `logging` 删掉 ⇒ 立刻 FAILED，报
`仅 required=[] 仅结构=["logging"]`；恢复后 74 passed。

## 4. 边界（诚实登记）

- **只查顶层**：嵌套段（`net.search.*` / `decision.approvalAssist.*`）的 `required`
  与子结构 `#[serde(default)]` 未对账；
- **取景脆弱点**：若将来 `Config` 结构体体内出现嵌套大括号（例如内联默认值表达式），
  按 `\n}` 切的取景会截错 ⇒ 断言会因「字段少」而**误红**（fail-loud，不会静默放行）；
- 只认 `#[serde(default` 字面（`#[serde(default = "fn_name")]` 也含该前缀，故覆盖到了）；
- 仍**未合并成单一真源**（要 `schemars` 之类派生，成本高于收益，同 ADR-171 §4）。

## 5. 同族第 12 批

「同一事实写两处、只改一处」的形态（ADR-161 §2.2）。至此两份 config 清单的
**键集**（顶层 + 嵌套）与 **required 集**都有机器判据；剩下未守的只有**类型**漂移与
**三层嵌套**。
