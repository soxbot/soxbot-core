# Issue #198 台账：footer token 成本显示（priceSource + currency）

> 状态：**S3 完成（T1–T5 全部落地 + AC-1..AC-7 全覆盖）**；待 Issue 评论留痕 + close #198
> 分支：`feat/198-footer-cost`
> Issue：<https://github.com/soxbot/soxbot-core/issues/198>
> 轨道：轻轨（A）——日常 feature 改动，不新增门禁

## 0. 业主裁定（S2 留置项闭环）

| 项 | 裁定 | 落地 |
| --- | --- | --- |
| P2 断层（`Lang` 仅 Zh/En/Ja ⇒ 8 币种中 5 种无法成为缺省） | **A**：新增独立 `locale → Currency` 原始串映射（复用 `detect_platform_locale()` 原始串，不经 `Lang::parse`），与 `Lang` 解耦 | `crates/core/src/i18n/mod.rs::currency_for_locale` + 单测表 18 臂 |
| 映射覆盖口径 | 7 条 + fallback USD：`zh→CNY` / `ja→JPY` / `ko→KRW` / `en-GB→GBP` / `en-AU→AUD` / `en-SG→SGD` / `de,f r,es,it→EUR` / 其余 → USD | 同上（`_` 与 `-` 两种分隔符都接受，region 小写归一） |

## 1. 任务编号对照（★ 两套编号已对调，防误读）

Issue §6 原表与 S3 实施地图（Issue 评论）的 T 编号**不一致**，本台账以 **S3 地图**为准，对照如下：

| S3 地图（本台账执行口径） | Issue §6 原表 | 内容 |
| --- | --- | --- |
| **T1** 配置链 | T1 | `priceSource` / `currency`：known_keys / schema / validate / SETTINGS_TABLE / 热生效 |
| **T2** usage 缓存分项贯通（五层） | ~~T3~~ | `StreamUsage` + `RunEvent::Usage` + `TuiEvent::Usage` + `tui_bridge` + footer |
| **T3** 价格源客户端 | ~~T2~~ | `PriceService` + 双源归一 + TTL 缓存 + 退避 |
| **T4** footer 成本段 | T4 | `footer_stats_line` 增成本参 + 币种格式化 |
| **T5** settings 面 | （并入 T1） | `SETTINGS_TABLE` + `setting_current_value` |

## 2. 进度

| Task | 状态 | 落点 | 证据 |
| --- | --- | --- | --- |
| T1 配置链 | ✅ 完成 | `crates/runtime/src/config.rs`（`price_source` / `currency` 字段 + known_keys + schema enum + validate 两条 fail-closed + 4 单测）；`crates/runtime/src/error.rs`（`PriceSourceInvalid` / `CurrencyInvalid` 变体 + 4 处 match + 变体数守卫 68→70）；`crates/core/src/i18n/messages.rs`（SchemaDoc/SetDoc/RtCfg 共 6 键 × 三语）；`crates/core/src/i18n/mod.rs`（`currency_for_locale` 纯函数 + 18 臂单测） | runtime lib **376 passed / 0 failed** |
| T5 settings 面 | ✅ 完成 | `crates/cli/src/tui_session.rs`（`SETTINGS_TABLE` 增两条 + `setting_current_value` 增两键） | cli lib **443 passed / 0 failed**；`t178_settings_table_matches_schema` 通过（枚举值域与 schema 逐一相等） |
| T2 usage 缓存分项 | ✅ 完成（`7eb158a`） | 五层贯通：`provider/client.rs` `StreamUsage` 增 `cache_read`/`cache_write` + 两栈解析三构造点（openai usage 块 / anthropic message_start / message_delta）；`RunEvent::Usage` + agent 面结转；`TuiEvent::Usage` + `tui_bridge`；`StateMachine::usage_cache_tokens`；ADR-049 | runtime 376 / shell-tui 309 全绿 |
| T3 价格源客户端 | ✅ 完成（`17a2edf`） | `crates/core/src/price.rs`（`Currency` 枚举 + `ModelPrice` + `PriceService`：双源归一（pricemon 条目级 `currency` / models.dev USD）、TTL 缓存 + stale-on-error + 退避、静态汇率表（裁定 A）、模型名映射（精确→小写→slug 别名组）；`price_cached` 只读缓存（渲染路径零阻塞，Issue §4.5）；24 单测 | `EXTRA_MODULES` 1→2 登记 + 扫描面断言 ✓ |
| T4 footer 成本段 | ✅ 完成（`17a2edf` + AC-4 `7ab04cf`） | `render.rs` `footer_stats_line` 增 `cost: Option<&str>` 参 + `FrameCtx.usage_cost`（shell-tui 只收格式化串，守住依赖白名单）；`tui_session.rs` `footer_cost_line`（config `currency` > locale 映射 > 源币种兜底）+ 主循环旁后台价格线程（预热 + TTL 续期）+ 5 单测；**AC-4 补齐**：`PriceService.source` 改 `RwLock` + `set_source()` 换源清缓存 + 会话服务登记槽（`Weak`，零签名改动）+ `config_set_key` 收窄同步 | cli t198 6/6 绿；core price 26/26 绿 |

## 2.1 AC 覆盖对照

| AC | 场景 | 实现落点 | 测试 |
| --- | --- | --- | --- |
| AC-1 | 有价 + 有真值 ⇒ 成本段（分项加权 ÷1e6） | `price.rs::ModelPrice::cost` + `footer_cost_line` + `Currency::format_amount` | `t198_cost_line_computes_and_formats` / `t198_cost_line_converts_via_static_rates` |
| AC-2 | 无价 / 无真值 / 离线 ⇒ 不显示、不阻塞 | `price_cached` 只读 + 全部 `Option` 链（`?` 逐层降级） | `t198_cost_line_unknown_model_is_none` / `t198_cost_line_zero_usage_shows_zero` / `service_*` 降级组 |
| AC-3 | `priceSource` 缺省 pricemon；非法值 fail-loud | `config.rs::validate`（`PriceSourceInvalid`） | T1 值域 24 臂 |
| AC-4 | `/settings set priceSource models-dev` 落盘 + **热生效** | `price.rs::set_source` + 登记槽 + `config_set_key` 收窄同步 | `t198_apply_setting_pick_switches_price_source_hot`（端到端）/ `set_source_switches_table_and_clears_cache` |
| AC-5 | `currency` 缺省跟随 locale；8 币种可选；非法拒绝 | `i18n::currency_for_locale`（裁定 A）+ `config.rs::validate` | locale 映射 18 臂 + `CurrencyInvalid` 值域 |
| AC-6 | cache_read/cache_write 按各自单价计入；未提供 ⇒ 0（不猜） | `StreamUsage` 五层贯通 + `UsageTokens::cost` 四分项 | client 双栈解析 + merge max 语义（ADR-049） |
| AC-7 | 限频/超时 ⇒ TTL 缓存 + 退避 + 降级不显示 | `PriceService`（6h TTL + 500ms/2s/8s 退避 + stale-on-error） | `service_caches_within_ttl_and_refetches_after` / `service_retries_network_errors_until_success` / `service_does_not_retry_non_network_errors` / stale-on-error 组 |

## 3. 门禁证据（轻轨 A）

`bash scripts/classify-change.sh` ⇒ `track=light contract_check=0 gates=unit,coverage,ci-check,i18n`

| 门禁 | 结果 | 证据 |
| --- | --- | --- |
| `unit` | ✅ PASS | `GATE SUMMARY passed=1 failed=0`（★ 前两轮曾红：`server::t8_socket_route_loop_and_clean_eof` 报 `SqliteFailure(DatabaseBusy, "database is locked")`，环境级 flaky，重跑即绿；与本批改动无关） |
| `coverage` | ✅ PASS | 区域覆盖 **94.15%**（下限 94%）；行覆盖 93.53%；扫描面 132 ⊆ git 跟踪 134（price.rs 已入追踪） |
| `ci-check` | ✅ PASS | 7 类 CI 路径断言 + allow-list informational |
| `i18n` | ✅ PASS | 硬编码实测 **0 行 == 基线 0 行**；负例自检 rc=1（非恒真） |
| `contract` | ✅ PASS（T2 载荷扩展批次） | `check-contract-compat.sh` passed=3 failed=0；L2 兼容说明 = ADR-049 同批落盘 |

## 4. 过程留痕（如实登记）

1. **误删字段本体两次**：`fs_edit` 替换 `lang` 字段时把 doc 注释尾 + 字段声明一并吞掉，当场发现并补回（第一次造成注释重复段，第二次删掉 `t173_lang_accepts_only_supported_and_rejects_others` 函数签名）。两次均在 `cargo check` 前修好，未流入提交。教训：替换「注释 + 声明」混合块时，`old_text` 必须包含**完整**边界（上一段末行 + 本段首行）。
2. **`ConfigKind` 守卫清单重复登记**：第一轮 patch 在测试清单（error.rs:1218 附近）已加两变体，第二轮又在 `TarUnpackFailed` 后加了一次 ⇒ `kinds.len()` 从 70 变 72 报错；删除重复项后 70 正确。
3. **variance 无关的 flaky**：`unit` 门禁首两轮失败于 SQLite 锁竞争（并行测试共用 store），非本批代码；重跑绿。已按 R3 纪律不跳过、不弱化，如实记录于此。
4. **`cargo fmt` 整仓/-p 连带重排存量漂移**（T1/T2/T4 批次各一次，共 34+5 文件）：按 T1 确立的「存量漂移不动」纪律逐文件甄别回滚，工作区最终只含本人新增行；存量基线经 git diff 对照确认未变（client.rs 3 处 / attach 等文件原样）。
5. **coverage 扫描面断言红**（T3 批次）：`price.rs` 新文件未 `git add`，被「计入文件 ⊆ git 跟踪」断言拒绝——非测试问题，入追踪即绿。
6. **AC-4 真缺口的发现与补齐**（`7ab04cf`）：核 AC 清单时发现 `priceSource` 热切换是假热的——服务构造时定死源，`/settings set` 只写盘；修法 = `set_source` 换源清缓存 + 登记槽（`Weak` 弱引用），并端到端测试钉板。
7. **T4 测试预热与 locale 断言**：`price_cached` 是只读缓存，测试必须先 `refresh_blocking()` 预热；目标币种断言显式钉 `currency=CNY`（测试机 locale 不可控，隐式假设会随机红）。

## 5. 未决 / 后续

- ~~汇率换算静态表 vs 免费 API~~ ⇒ **业主裁定 A（静态表）**，已落地 `price.rs::convert` 静态汇率表。
- ~~AC-4 priceSource 热切换~~ ⇒ **已补齐**（`7ab04cf`，见 §2.1 对照表）。
- 收尾项：Issue 评论留痕、close #198（随本批提交完成）。