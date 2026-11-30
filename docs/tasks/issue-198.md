# Issue #198 台账：footer token 成本显示（priceSource + currency）

> 状态：**S3 实施中**（T1 已落地 + T5 settings 面已落地）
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
| T2 usage 缓存分项 | 待开工 | `provider/client.rs` `StreamUsage`（现仅 input/output，cache 字段**完全未接入**） | — |
| T3 价格源客户端 | 待开工 | 拟 `crates/core/src/price.rs` | — |
| T4 footer 成本段 | 待开工 | `render.rs:123` `footer_stats_line` | — |

## 3. 门禁证据（轻轨 A）

`bash scripts/classify-change.sh` ⇒ `track=light contract_check=0 gates=unit,coverage,ci-check,i18n`

| 门禁 | 结果 | 证据 |
| --- | --- | --- |
| `unit` | ✅ PASS | `GATE SUMMARY passed=1 failed=0`（★ 前两轮曾红：`server::t8_socket_route_loop_and_clean_eof` 报 `SqliteFailure(DatabaseBusy, "database is locked")`，环境级 flaky，重跑即绿；与本批改动无关） |
| `coverage` | ✅ PASS | 区域覆盖 **94.12%**（下限 94%）；行覆盖 93.49%；扫描面 131 ⊆ git 跟踪 133 |
| `ci-check` | ✅ PASS | 7 类 CI 路径断言 + allow-list informational |
| `i18n` | ✅ PASS | 硬编码实测 **0 行 == 基线 0 行**；负例自检 rc=1（非恒真） |

## 4. 过程留痕（如实登记）

1. **误删字段本体两次**：`fs_edit` 替换 `lang` 字段时把 doc 注释尾 + 字段声明一并吞掉，当场发现并补回（第一次造成注释重复段，第二次删掉 `t173_lang_accepts_only_supported_and_rejects_others` 函数签名）。两次均在 `cargo check` 前修好，未流入提交。教训：替换「注释 + 声明」混合块时，`old_text` 必须包含**完整**边界（上一段末行 + 本段首行）。
2. **`ConfigKind` 守卫清单重复登记**：第一轮 patch 在测试清单（error.rs:1218 附近）已加两变体，第二轮又在 `TarUnpackFailed` 后加了一次 ⇒ `kinds.len()` 从 70 变 72 报错；删除重复项后 70 正确。
3. **variance 无关的 flaky**：`unit` 门禁首两轮失败于 SQLite 锁竞争（并行测试共用 store），非本批代码；重跑绿。已按 R3 纪律不跳过、不弱化，如实记录于此。

## 5. 未决 / 后续

- T2–T4 未动，`StreamUsage` 现无 cache 分项 ⇒ footer 成本段依赖它们，T4 无法先行。
- 汇率换算（源币种 CNY/USD → 目标币种）尚未定：S3 地图提「静态汇率表兜底」，Issue §4.5 留「静态表 vs 免费 API 待业主确认」——**开工 T3 前需裁定**。