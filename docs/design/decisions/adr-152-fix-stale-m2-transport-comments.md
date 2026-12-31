# ADR-152 订正 2 处过时注释：M2 传输已完成，不是「未做 / 返回 Unsupported」

- 状态：`accepted`（轻轨，2026-12-31）
- 日期：2026-12-31
- 相关：#223 M1/T1 vs M2（ADR-120 vs ADR-123）· ADR-149（文档与代码不一致）· ADR-151

## 1. 问题（真实不一致，非措辞洁癖）

`crates/runtime/src/transport.rs` 的模块头与 `crates/runtime/src/lib.rs` 的 `pub mod transport;`
文档注释仍写着：

> **M2 未做**：Windows 传输（命名管道 / 回环 TCP）**没有实现**——非 Unix 平台走
> [`Unsupported`](std::io::ErrorKind::Unsupported)，不是「假装能用」。

但 **M2 已在 ADR-123 完成**：同一文件的 `#[cfg(not(unix))]` 分支实现的是
**回环 TCP**（`TcpListener::bind(127.0.0.1:0)` → 端口号写入端点文件），
`TRANSPORT_KIND = "loopback-tcp"`；Windows 11 x64 上 `runtime start` + `runtime status`
实测可达（ADR-123 AC-6）。而且 `Unsupported` 在该文件里**已经不存在**（M2 把它换掉了，
只剩我刚写的历史说明那一句）。

这是「注释与现实相反」的形态：读注释的人会以为非 Unix 平台跑不起来。

## 2. 决策

只改**注释表述**，不动任何代码行为：

| 位置 | 改前 | 改后 |
| --- | --- | --- |
| `transport.rs` 模块头 | 「**M2 未做**……非 Unix 返回 `Unsupported`」 | 「**M2 已做（ADR-123）**：非 Unix 走**回环 TCP**（`127.0.0.1:0` + 端点端口文件，`TRANSPORT_KIND = "loopback-tcp"`）；Windows 11 x64 实测可达（AC-6）」+ 一句历史说明（M1/T1 当时确实是 `Unsupported`，已由 M2 取代） |
| `lib.rs` 的 `pub mod transport;` | 同上（「返回 `Unsupported`（**M2 未做**）」） | 「非 Unix 平台走**回环 TCP**（`127.0.0.1:0` + 端点端口文件，**M2 已做**，ADR-123）」 |

**为什么保留一句历史说明**：ADR-120（M1/T1）当时确实只做抽象、非 Unix 返回 `Unsupported`；
把历史抹掉会让 ADR-120 的描述对不上代码。留一句「已由 M2 取代」两边都对得上。

## 3. 影响面

- **零行为改动**：只改 `//!` / `///` 注释。
- **`contract_check=1`**：`crates/runtime/src/lib.rs` 属契约类不可逆面（改的是它的 doc 注释，
  但门禁按路径判定）。故本 ADR 与改动**同一提交**（L2 兼容说明的要求）。
- 已核：`transport.rs` 里 `Unsupported` 现在只剩新写的历史说明那一句（`grep -c` = 1），
  没有其它陈旧表述。

## 4. 验证

- `classify-change.sh` ⇒ `contract_check=1`，gates `scoped,ci-check,i18n`
- `test-scoped.sh` ⇒ PASS（`lib.rs` → `--lib`；`runtime` 的 `lib` 测试跑了一遍）
- `check-contract-compat.sh` ⇒ L1/L3/L4 PASS、**L2 由本 ADR 满足**
- `ci-check` ✓ · `i18n` ✓（0 行硬编码中文——注释里的中文不属界面文案）
