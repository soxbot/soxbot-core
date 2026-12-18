# ADR-063：会话模型隔离（per-session model；`model.switch` 写会话行，不再写全局 config）

- **日期**：2026-12-26
- **状态**：已接受（业主指令「接下来解决一下会话模型隔离的问题……这是一个重要的基础功能，立刻修复」）
- **关联**：#171 T3（热切换族）、backlog-model-auto-toggle（auto/路由）、#149 P1（会话归属）

## 背景（缺陷）

`/model`、模型选择器、`CtrlP/CtrlShiftP` 循环与 `model.switch` RPC 全部经
`config_ops::set` 写**全局** `~/.soxbot/config.json` 的 `defaultProvider/defaultModel`：

1. 任一会话切换模型 ⇒ **所有**会话/进程的下一轮都跟着变（跨会话污染）；
2. 「在当前会话随时切换模型而不影响其他会话」无法表达；
3. 子代理指定模型只能靠 role sidecar `[model] preferred`（静态文件），无会话级/调用级通道。

## 决定

### 1. 模型选择的单一真源下移到会话行（DB schema v2→v3）

`sessions` 表新增 `model_provider` / `model_name` 两列（纯加列，迁移链 v1→v2→v3，
旧行 NULL = 未自选 ⇒ 跟随全局 config，旧会话语义逐字节不变）。
`SessionMeta` 相应新增 `model_provider: Option<String>` / `model_name: Option<String>`。

### 2. 选模优先级（`run_once` / `run_once_in_session` 共用 `resolve_model_spec`）

```
overrides.session_model（本会话自选） > overrides.model_spec（派生链 role preferred）
> config.defaultProvider/defaultModel（全局默认）
```

`run_once_in_session` 在调用方未注入 `session_model` 时按会话 DB 行**自读兜底**
（fail-open：库坏/会话不存在 ⇒ 回落旧链，不因存储抖动阻断会话）——旧调用面零改动
即获得隔离语义。

### 3. 写入口全部改落会话行

- **TUI** `/model <名>` / 模型选择器 / `CtrlP` 循环：`apply_session_model` 复验
  （`models.select` 同域）后 `SessionStore::set_model_override` 写当前会话行；
  **无活跃会话 ⇒ 诚实拒绝**（fail-loud，不静默回落全局——回落正是要消灭的行为）；
  `auto`（意图路由开关）仍走全局 config（路由是全局决策面，非会话模型）。
- **daemon** `model.switch` RPC：`ModelSwitch` 消息新增 `session_id = 3`（纯新增字段，
  旧字段 1/2 类型与名字均未变——wire 后向兼容）；空 ⇒ `DECODE_ERROR`，未知会话 ⇒
  `NOT_FOUND`，模型不可选 ⇒ `Error` + 会话行不动。**不再触碰全局 config**。
- **footer/状态区**：显示会话实际生效模型（`session_model_display`，显示与实跑一致）。

### 4. 兼容性

- proto：`ModelSwitch.session_id` 纯新增（reserved 3→4..15 顺延）；无删除/改型。
- DB：纯加列；`CURRENT_DB_SCHEMA_VERSION` 2→3，迁移链完整（v1→v2→v3 各一步）。
- 行为：旧会话（未自选）行为不变；全局 `defaultModel` 仍是**新会话与未自选会话**的
  回落基准（`/model auto` 关路由的回落基准语义保留）。

### 5. 已知语义变化（诚实登记）

- ~~`model_cycle` 的「当前位」在路由开启 + 会话已自选时仍取全局 `defaultModel`
  （循环序列基准未随会话自选移动）——后续切片可把「当前位」对齐会话生效模型。~~
  **已收口（ADR-063 §5 后续切片，fastlane 记账）**：`CtrlP/CtrlShiftP` 循环的
  「当前位」改为**会话实际生效模型**（`session_cycle_current`，与 footer 显示同源；
  无自选/无会话 ⇒ 回落全局 `defaultProvider/defaultModel`，旧会话语义不变）；
  `auto` 不再是循环候选位（路由开关是全局决策面，经 `/model auto` / `/settings`
  独立切换，与循环解耦）；循环不再顺手改写 `decision.enabled`。
- `switch.rs::switch_model`（全局写库的旧 RPC 路径）失去唯一生产调用方，保留为
  库函数（未删——删除属不可逆面，另案处理）。
- 随本收口退役（仅测试可达，`#[allow(dead_code)]` 标记，未删——同「另案处理」口径）：
  `apply_model_choice` / `apply_model_pick` / `turn_routing_off` /
  `routing_off_note`（全局落盘 + 顺手关路由旧路径；`/model auto` 生产路径改由
  `apply_session_model` 的会话臂承担——注：`auto` 本身仍是全局路由开关，见 §3）。
  注：`apply_auto_choice` 仍生产可达（经 `apply_session_model` 的 `auto` 臂），不在退役清单。
- ~~模型选择器「当前」标记仍取全局（`open_model_picker` 入参未会话化）。~~
  **已收口（ADR-063 §5 后续切片二，fastlane 记账）**：`open_model_picker` 改收
  `cur_provider/cur_model`（弃用旧 `provider/model` 形参），三个打开点（`CtrlL`、
  `/model` 无参 ×2）经 `session_effective_pair` 传入**会话实际生效模型**——
  「当前」标记与光标随会话移动，打开回显的模型名同源；无自选/无会话/读库失败 ⇒
  回落全局（旧 picker 语义不变）。picker 的 Enter 派发本就落会话行（§3），
  标记与落点自此一致（无假闸）。单一真相源函数：`session_effective_model`
  （串形）/ `session_effective_pair`（provider/model 两段），`session_cycle_current`
  与 footer 的 `session_model_display` 与其同口径。

## 后果

- 多会话并发各用各的模型成为可能（隔离是选模链层面的，与并发模型无关）。
- 「会话里指定模型跑子代理」的后续通道：调用级 `RunOverrides::session_model`
  已就位（本次只接了会话行自读；spawn 级显式指定属后续切片）。
## §6 会话自选 ⇒ 本会话不路由（2026-12-26 业主实测缺陷修复）

**缺陷**：业主在会话里选了 `deepseek-flash`，下一轮却被意图路由改判成 `glm-5.4`。
根因：`apply_intent_routing` / `route_cache_eligible` 的「不路由」条件只认派生链
（`overrides.model_spec`），不认会话自选（`overrides.session_model`）——全局
`decision.enabled=true` 时路由照常改判。旧实现之所以没暴露，是因为选具体模型
会顺手**关掉全局路由**（§5 已退役的耦合）；解耦后 runtime 缺少对应语义。

**决定**：
1. runtime：`session_model` 非空 ⇒ `apply_intent_routing` 原样返回、不进缓存面
   （与派生链同口径）。用户点了名，路由不得替用户改主意。
2. 呈现：`intent_footer_parts` 加 `session_pinned` ⇒ 会话自选时 intent 段隐藏
   （D4：路由没在工作，状态栏不得声称它在工作）。
3. 回落语义不变：清除自选（`set_model_override(.., None, None)`）⇒ 路由恢复；
   `/model auto` 仍是全局开关（不是会话模型）。

**判据**：`t197_session_pinned_model_skips_routing_even_when_enabled`
（cheap 端口零请求 / 生效模型 = 自选 / journal 不新增 `intent-route` 行）、
`t197_session_unpinned_restores_routing`、`mat_4_3_session_pinned_hides_intent_segment`。
反向校验：去掉 runtime 判据 ⇒ 正向测试红。

## §7 auto 臂热重绑 + 文案更正（2026-12-26 picker/auto 文案核查）

**缺陷①（真 bug）**：`apply_session_model` 的 `auto` 臂把**局部克隆副本**交给
`apply_auto_choice`——盘上 `decision.enabled` 翻了，但 TUI 回环内存 `config` 从不
重绑（`reload_config` 只在 `config_set_key` 路径里调用，auto 臂绕过了它）。后果：
选 auto 后 picker 的「当前=auto」标记、footer intent 段、CtrlP 基准当帧全部停留
旧值，显示与实跑不一致（重启前不收敛）——违反 #112-P1「所有切换立即生效」。

**缺陷②（文案）**：`TuiAutoSelected` 三语均写「再选具体模型即关闭路由」——会话
隔离后该语义已死（选具体模型只写会话 DB 行，全局路由不动），会误导用户。

**决定**：
1. `apply_session_model` 签名改 `&mut Arc<Config>`，auto 臂直接走
   `apply_auto_choice`（内部经 `config_set_key` = 盘写 + 热重绑，与其余 set 同口径）；
   会话臂仍不触碰 config。5 处调用点 + 5 处测试调用点同步 `&mut`。
2. `TuiAutoSelected` 文案更正：自选模型只作用当前会话（路由不动）；关闭全局
   路由经 `/model auto` 再按 / `/settings`。`TuiAutoDetail`（描述全局路由状态）
   核对无误不改。
3. `mat_5_5` 结构断言注释的旧前提（「选具体模型写 decision.enabled=false」）
   更新为 ADR-063 口径；断言本身（`run_tui_round` 不重放 `--model auto`）仍成立。

**判据**：`apply_session_model_auto_arm_routes_globally` 新增内存重绑断言
（`config.decision.enabled == true`，与盘上同翻）。反向校验：还原「克隆副本丢弃」
旧行为 ⇒ 测试红；恢复 ⇒ 绿。
