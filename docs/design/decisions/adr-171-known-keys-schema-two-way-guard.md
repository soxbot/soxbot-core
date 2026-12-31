# ADR-171：`known_keys` 与 `json_schema` 两份清单双向守卫（补 8 个漏登记键）

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=0`，`gates=scoped,ci-check,i18n`）
- 状态：accepted

## 1. 背景：两份手写清单，谁也不知道谁漏了

`Config` 有**两份**键清单，都是手写、没有共同真源：

| 清单 | 消费者 | 漏登记的后果 |
| --- | --- | --- |
| `Config::known_keys()` | `config set/get` 的点路径校验；`from_json_with_warnings` 的未知键告警 | 用户写**合法**键 ⇒ 误报 `ConfigUnknownKey` |
| `Config::json_schema()` | `--print-config-schema` | 用户照 schema 写配置 ⇒ **写不出**这个键 |

ADR-167 已经补过一次「`known_keys` 漏 5 个顶层字段」（`tuiMode` / `fullscreenScrollbar` /
`fullscreenWheelScrollLines` / `fullscreenCopyOnSelect` / `classifierModel`），并加了
`known_keys_covers_all_config_fields` 守卫 —— 但那只守**一个方向**（`Config` 字段 ⊂ `known_keys`），
两份清单之间的差异仍然没人管。

## 2. 本轮补的两条守卫 + 抓到的 8 个漏登记键

### 2.1 顶层键集一致（双向）

`known_keys_and_json_schema_top_level_sets_agree`：`known_keys().keys()` 与
`json_schema()["properties"]` 的键集必须相等（差集两个方向都为空）。

**第一次跑就红**，报 7 个键只在 `known_keys`、不在 schema：

| 键 | 真字段 | 说明 |
| --- | --- | --- |
| `timeoutTotalSecs` / `timeoutFirstByteSecs` / `retryMaxAttempts` | `Config` 顶层 `Option<u64>/Option<u32>` | 早就在 `known_keys` 里，schema 从未列 |
| `tools` | `ToolsExposureConfig`（`exposure`/`promptCharsLimit`） | 同上 |
| `delegate` | `DelegateConfig`（8 个子键） | 同上 |
| `compact` | `CompactConfig`（8 个子键，含 `branchSummary`） | 同上 |
| `bgTasks` | `BgTasksConfig`（`maxRssMb`/`maxCpuSeconds`） | 同上 |

**修法**：把 7 个键按 `known_keys()` 的同一形状补进 `json_schema()`（位置放在 `run` 之前，
并在注释里写明为什么这 7 个是后补的）。

### 2.2 嵌套 `properties` 一致

`known_keys_nested_props_are_consistent`：对 `known_keys()` 里带 `properties` 的每个顶层键，
两侧 `properties` 的键集必须相等（`exposure` / `intercom` / `modelOverrides` 这类自由形对象两侧都无
`properties`，跳过）。

**第一次跑就红**，报 `decision: 仅 schema=["approvalAssist"]` —— `DecisionConfig.approval_assist`
是**真实字段**（`config.rs:331`，#211 D5），schema 里早就登记了，`known_keys` 里没有
⇒ `config set decision.approvalAssist.enabled true` 会被点路径校验拒掉。

**修法**：`known_keys()` 的 `decision.properties` 补 `("approvalAssist","object")`。

## 3. 判据不是恒真（实测）

两条守卫都做了**回退验证**：

| 守卫 | 人为注入 | 结果 |
| --- | --- | --- |
| 顶层键集 | 从 `json_schema()` 删掉 `bgTasks` | 立刻 FAILED，报 `仅 known_keys=["bgTasks"]` |
| 嵌套属性 | 从 `known_keys()` 删掉 `("approvalAssist","object")` | 立刻 FAILED，报 `decision: 仅 schema=["approvalAssist"]` |

恢复后 `config::tests` **73 passed / 0 failed**（含 ADR-167 的 `known_keys_covers_all_config_fields`
与反向对照 `truly_unknown_key_is_still_reported`）。

## 4. 边界（诚实登记）

- **不查**：两份清单的**类型**是否一致（`"integer"` vs `"number"` 这类漂移仍靠人工）；
  `json_schema` 里 `required` 列表是否与 `Config` 的 `#[serde(default)]` 一致；
  三层以上嵌套（`net.search.*` / `decision.approvalAssist.*` 的子属性）。
- **仍未合并成单一真源**：两份清单还是手写。要合并得从 `Config` 的 serde 结构反射派生
  （需 `schemars` 之类新依赖，或手写宏），成本高于收益 ⇒ 用双向守卫替代。
- `json_schema()` 新增的 7 个键**没有 `description`**（对应的 `SchemaDoc*` i18n key 不存在）——
  schema 里已有若干子属性同样无描述，不阻塞；要补描述需另加 ~15 个三语 key。

## 5. 教训（同族第 11 批）

「同一个事实写两处、只改一处」是本轮系列缺陷的**共同形态**（ADR-161 §2.2 已记）。
本轮把「两处清单的键集必须相等」做成机器判据，**这一支从此不会再复发**；
代价是：以后每次给 `Config` 加字段，要同时改 3 处（字段 / `known_keys` / `json_schema`），
守卫会在漏改时立刻报红 —— 这正是想要的效果。
