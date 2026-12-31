# ADR-173：`known_keys` 与 `json_schema` 的类型漂移守卫

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=0`，`gates=scoped,ci-check,i18n,doc-flags`）
- 状态：accepted

## 1. 背景：ADR-171 §4 的最后一条顶层边界

ADR-171 守了**键集**（顶层 + 嵌套），ADR-172 守了 **`required` 与 `#[serde(default)]`**。
ADR-171 §4 还挂着一条：**两份清单的「类型」是否一致**（`known_keys` 里 `"integer"`、
schema 里 `"number"` 这类漂移）—— 本轮把它也做成判据。

## 2. 为什么需要归一：JSON Schema 的两种合法简写

直接比 `type` 字符串会误报，因为 schema 侧有两种**合法**写法：

| 写法 | 例子 | 归一 |
| --- | --- | --- |
| **只写 `enum`、不写 `type`** | `"lang": {"enum": ["zh","en","ja"]}`（5 个键如此：`lang` / `currency` / `priceSource` / `tuiMode` / `fullscreenScrollbar`） | 枚举值都是字符串 ⇒ 视作 `string` |
| **`type` 是数组** | `"fullscreenWheelScrollLines": {"type": ["string","integer"]}` | 折成集合 |

`known_keys` 侧同样有数组形态（`"type":["string","integer"]`），因此两侧**都**折成
`BTreeSet<String>` 再比。

## 3. 守卫的做法与实测

`known_keys_and_json_schema_types_agree`：对 `known_keys()` 每个顶层键，
取两侧的类型集合并断言相等；不等则打印 `{键}: known_keys={a:?} schema={b:?}`。

**当下实测通过**：32 个顶层键类型全部一致（含 `fullscreenWheelScrollLines` 的
`["string","integer"]` 双侧同形，与 5 个 enum-only 键归一后都是 `string`）。

**非恒真（回退验证）**：把 schema 里 `useKeychain` 的 `type` 从 `boolean` 改成 `string`
⇒ 立刻 FAILED；恢复后 75 passed。

## 4. 边界（诚实登记）

- **只查顶层**：嵌套段（`net.search.*` / `decision.approvalAssist.*` 的子属性）的类型
  未对账（键集已由 ADR-171 守）；
- 归一的两条规则是**语义近似**：`enum`-only 一律视作 `string`（若将来有 enum 含
  数字值，这条会误判 —— 当前 5 个 enum-only 键都是字符串枚举）；
- 不查 `minimum` / `maximum` / `default` 等约束字段的一致性。

## 5. 至此 config 两份清单的守卫覆盖

| 维度 | 判据 | ADR |
| --- | --- | --- |
| `Config` 字段 ⊂ `known_keys`（防误报未知键） | `known_keys_covers_all_config_fields` | 167 |
| 顶层键集两侧相等 | `known_keys_and_json_schema_top_level_sets_agree` | 171 |
| 嵌套 `properties` 键集两侧相等 | `known_keys_nested_props_are_consistent` | 171 |
| `required` == 无 `#[serde(default)]` 的字段 | `json_schema_required_matches_fields_without_serde_default` | 172 |
| 顶层类型两侧相等 | `known_keys_and_json_schema_types_agree` | 173 |

仍未守：三层嵌套、数值约束字段、`Config` 结构 ↔ `known_keys` 的**类型**（只对了两份清单之间）。
