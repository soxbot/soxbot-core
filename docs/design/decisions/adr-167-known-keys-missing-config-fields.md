# ADR-167：`known_keys()` 漏登记 5 个真实配置键（写合法键被误报「未知键」）

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=0`，`gates=scoped,ci-check,i18n`）
- 状态：accepted

## 1. 发现路径

第九轮自查换维度：**从 `docs/user/*.md` 反查**（用户手册提到的配置键是否真在代码里）。
机械对账发现手册里有 4 个键**不在 `Config::known_keys()`**：`tuiMode`、`fullscreenScrollbar`、
`fullscreenCopyOnSelect`、`classifierModel`。追下去发现是真缺陷。

## 2. 缺陷

`Config` 结构有 **32 个顶层字段**，`known_keys()` 只登记了 **27 个**。缺的 5 个：

| 键 | 在 `Config` 结构 | 在 `json_schema()` | 在 `known_keys()` |
| --- | --- | --- | --- |
| `tuiMode` | ✓ `pub tui_mode` | ✓ | **✗** |
| `fullscreenScrollbar` | ✓ `pub fullscreen_scrollbar` | ✓ | **✗** |
| `classifierModel` | ✓ `pub classifier_model` | ✓ | **✗** |
| `fullscreenWheelScrollLines` | ✓ `pub fullscreen_wheel_scroll_lines` | **✗** | **✗** |
| `fullscreenCopyOnSelect` | ✓ `pub fullscreen_copy_on_select` | **✗** | **✗** |

**后果**：`from_json_with_warnings` 用 `known_keys()` 判未知键 ⇒ 用户在 `config.json`
写这 5 个**合法**键会得到 `RuntimeWarning::ConfigUnknownKey`（「未知键」告警）。
`docs/schema/config/tui-presentation.md` 自己就写着「写这两个键会触发 F6 未知键告警」
——那是 #178 修 schema 面时留下的**一半**修复（只补了 `json_schema`，没补 `known_keys`）。

## 3. 修法

1. `known_keys()` 补 5 个键（`tuiMode` / `fullscreenScrollbar` / `fullscreenWheelScrollLines` /
   `fullscreenCopyOnSelect` / `classifierModel`），类型对齐真实字段
   （`fullscreenWheelScrollLines` 是 `string | integer`，其余 string / boolean）。
2. `json_schema()` 补 2 个缺的键（`fullscreenWheelScrollLines` / `fullscreenCopyOnSelect`）
   + 两个新 i18n key `SchemaDocFullscreenWheelScrollLines` / `SchemaDocFullscreenCopyOnSelect`（三语）。
3. **守卫（双向）**：
   - `known_keys_covers_all_config_fields`：给一份**含全部 32 个键**的 config JSON，
     断言**零 `ConfigUnknownKey` 告警**；
   - `truly_unknown_key_is_still_reported`：写 `noSuchKeyXyz` ⇒ 断言**仍被报出**
     （防上条恒真——否则「把 known_keys 全填满」也能过）。
   - 实测**非恒真**：把 §3.1 的 5 行改动回退 ⇒ 正向守卫立刻红（`FAILED`），恢复后 95 passed。
4. `docs/schema/config/tui-presentation.md` 补键面表 + §2 防漂移说明。

## 4. 验证

| 命令 | 结果 |
| --- | --- |
| `cargo test -p soxbot-runtime --lib config` | **95 passed / 0 failed**（含新增 2 条） |
| 反向验证（回退修复） | `known_keys_covers_all_config_fields` **FAILED**（守卫有效） |
| `bash scripts/test-scoped.sh` | PASS |
| `python3 scripts/check-i18n-hardcoded.py` | 0 行 == 基线 0 行 |
| `bash scripts/classify-change.sh` | `files=2 track=light contract_check=0 gates=scoped,ci-check,i18n` |

## 5. 边界

- **只修「已知缺项」**：`known_keys` 与 `json_schema` 的**嵌套**属性（`approval.*`、`net.search.*`
  等）未逐个对账；守卫也只覆盖**顶层**字段。
- **`known_keys` 与 `json_schema` 仍是两份手写清单**（27→32 与 23→25）：本次没有把它们合并成
  「从 `Config` 派生」的单一真源——那要改 serde 反射或加依赖，成本高；本轮用**守卫测试**
  替代（双向断言，实测非恒真）。
- `docs/user/config.md` 里还没写这 5 个键（手册是另一套，本次未扩）。
