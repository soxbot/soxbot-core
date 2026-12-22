# ADR-067：`OfficialMeta::updated_at` 改为 `Option<u64>`（时钟不可信时不落该字段）

- **日期**：2026-12-22
- **状态**：已接受（落实 `release-0.12.0` 独立评审 n3）
- **关联**：ADR-065（`/update skills` 与官方层）、`docs/tasks/release-0.12.0.md` §6 已知未闭环⑤、
  `docs/tasks/release-0.12.0-review.md` §4 n3
- **触发**：轻轨提交 `5893eac`

## 背景

`0.12.0` 独立评审的 n3 指出：`/update skills` 与 `soxbot update skills` 都用本地
`now_secs()` 写 `.official.json` 的 `updated_at`，而 `now_secs()` 在取不到系统时间时
**回落 0**（`crates/cli/src/lib.rs`，注释自承"仅供 trace 字段"）。于是时钟异常时，
盘上会留下 `"updated_at": 0`。

今天这没有正确性风险：`from_json` 读成 `u64` 且该字段不参与任何判定。风险在于
**将来**——任何按 `updated_at` 排序的消费者都会把 0 读成"最旧"，而"最旧"与
"从未可靠记录"是两件不同的事。评审的建议是「`< 2020-01-01` 时不落该字段」。

## 决定

把 `OfficialMeta::updated_at` 的类型从 `u64` 改为 `Option<u64>`：

| 情形 | 落盘形态 | 读回 |
| --- | --- | --- |
| 时钟可信（≥ `MIN_PLAUSIBLE_EPOCH_SECS`，即 2020-01-01T00:00:00Z） | `"updated_at": <值>` | `Some(值)` |
| 时钟不可信（早于该下限） | **整行省略**（不写 0、不写 null） | `None` |
| 旧文件里已有的 `"updated_at": 0` | （不再产生） | `None`（按"未记录"读，不冒充 1970 年） |
| 字段缺失 | — | `None` |

写入失败与"时钟不可信"是两件事：不可信时钟**仍然写成功**，只是不落该键。

## 契约影响（L2）

`soxbot-core` 的 `pub mod prompt` 重导出 `OfficialMeta`（`crates/core/src/prompt/mod.rs`
的 `pub use official::{…, OfficialMeta, …}`），故这是一个**公开 API 变化**：

- 新增 `pub const soxbot_core::prompt::MIN_PLAUSIBLE_EPOCH_SECS: u64 = 1_577_836_800`；
- `OfficialMeta.updated_at`：`u64` → `Option<u64>`；
- `.official.json` 的键**可能缺失**（此前恒存在）。

**为什么这条没有走 `check-contract-compat.sh` 的自动判定**：不可逆面清单把
`crates/*/src/lib.rs` 作为"公共 API 变化"的**路径近似**，而该近似只能覆盖 `lib.rs`
内的裸签名，覆盖不到其它模块的 `pub` 重导出——清单自己的注释就写明了这一点
（"该边界不得被读作已穷尽"）。本次改动落在该近似之外，`classify-change.sh` 因此
判 `contract_check=0`、`check-contract-compat.sh` 如实报"未触及不可逆面 ⇒ 无事可做"。
按 R3，不能把"机械判定说没有"读成"真的没有"，故以本 ADR 显式登记。

## 兼容性评估

- **读旧**：旧文件（含 `"updated_at": 0` 或不含该键）一律读成 `None` ⇒ 与"未记录"一致，
  不影响更新判定（判据是 `sha`）。
- **新写旧读**：省略 `"updated_at"` 的 JSON 仍是合法 JSON；旧版 `from_json` 用
  `unwrap_or(0)` 读，得到 0——即旧版把"未记录"读成"1970"，与它自己的既有行为一致，
  不产生错误判定。
- **仓内唯一调用点**：`crates/runtime/src/installer.rs::persist_official_meta`；
  仓外无消费者（`soxbot-core` 未发布到 crates.io，`publish` 未设）。

## 验证

- `crates/core/src/prompt/official.rs::n3_absent_updated_at_omits_the_key_entirely`：
  省略语义 + 往返 + 旧文件 `0` 读回 `None`；
- `crates/runtime/src/installer.rs::s5_persist_official_meta_failure_is_structured`：
  可信时钟写入读回 `Some`；不可信时钟**写入仍成功**但读回 `None`（反向对照）；
- 门禁：`unit` / `coverage`（新增生产区域 93.97% ≥ 90）/ `i18n` / `locale-robust` /
  `ci-check` / `negative` 92/0 / `doc-flags` 0 全绿；`check-contract-compat.sh` 2/0。
