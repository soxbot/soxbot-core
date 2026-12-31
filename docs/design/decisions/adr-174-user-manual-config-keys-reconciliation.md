# ADR-174：`docs/user/config.md` 与 `known_keys` 对账——补 6 个漏写键

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=0`，`gates=ci-check,doc-flags`）
- 状态：accepted

## 1. 背景：手册是「照它写配置就能跑」的承诺面

`docs/user/config.md` 随二进制分发给用户。ADR-167/171/172/173 守住了**代码侧两份清单**
（`known_keys` ↔ `json_schema`）的一致性，但**手册**这一侧从没机械对过账。

ADR-167 §5 自己登记过一条边界：「`docs/user/config.md` 里还没写这 5 个键（手册是另一套，
本次未扩）」。本轮把它补掉，并把对账做成**可复跑的脚本口径**。

## 2. 机械对账的结果：手册漏 6 个顶层键

用一段一次性脚本把 `known_keys()` 的顶层键集与手册里被反引号包住的标识符对账：

| 顶层键 | 手册原状 |
| --- | --- |
| `fullscreenWheelScrollLines` | **缺**（ADR-167 补进 `known_keys` 了，手册没跟上） |
| `role` | **缺**（ADR-131 新增键） |
| `run`（整段 4 键） | **缺**：`idleTimeoutSecs` / `maxWallSecs` / `eventCapacity` / `eventBackpressure` |
| `jev` | **缺**（旧兼容迁移段，连说明都没有） |
| `compact.branchSummary` | 段落列了 7 个 `compact.*` 键，**漏这个** |
| `decision.approvalAssist` | 段落列了 9 个 `decision.*` 键，**漏这个** |

`schema_version` / `sessionDir` 在「必填项」的 JSON 模板里已出现（机械比对按「反引号标识符」
取景所以判为未提及，实际手册有）。

## 3. 改法

| 手册位置 | 补写内容 |
| --- | --- |
| 「界面与语言」表 | 新增 `fullscreenWheelScrollLines` 行（紧邻 `fullscreenScrollbar`，同族放一起） |
| 「上下文压缩」 | 键列表末补 `branchSummary`（并注明子键 `maxSummaryTokens` / `thinking`） |
| 「决策路由」 | 补 `approvalAssist` 子段（`enabled` / `threshold` / `timeoutMs`）+ 旧 `jev` 段迁移说明与指向 `docs/schema/config/decision.md` 的链接 |
| 新增「默认角色（`role`）」节 | 选填、来源 `<home>/roles/<name>.md`、缺省无角色、`--role` 与 `/role` 可覆盖、未知角色 fail-loud |
| 新增「父 Run 活性（`run`）」节 | 4 键表：`idleTimeoutSecs` 300 / `maxWallSecs` 0 / `eventCapacity` 256 / `eventBackpressure` `drop-oldest`（含两值语义） |

复跑同一脚本：**手册未提及的顶层键 = 0**（`schema_version` / `sessionDir` 仅因取景口径，实际在「必填项」模板里）。

## 4. 边界（诚实登记）

- **对账是一次性脚本**，没进 `check-doc-flags.sh`：判据需要「从 `config.rs` 抽 `known_keys`」
  + 「从 md 抽反引号标识符」，后者噪声大（枚举值 `CNY`/`auto`/`strict` 全被抽出来 ⇒ 需白名单），
  做成门禁的误报风险高于收益。
- 只对**顶层键**；嵌套子键靠人工读段落（`compact.branchSummary` 与
  `decision.approvalAssist` 这两处漏写就是这么发现的）。
- 手册补的键**没写 i18n**（手册是中文文档，不走 i18n 文案表）。

## 5. 同族第 14 批

「同一事实写两处、只改一处」——本轮是**第三份清单**（手册）与 `known_keys` 的对账。
至此 config 的四处表达（`Config` 结构 / `known_keys` / `json_schema` / 用户手册）里，
前三者已有机器判据，手册仍是人工 + 一次性脚本。
