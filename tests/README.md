# 测试目录（工作区级测试资产）

> Issue #4 §4.1 约定本目录承载**工作区级**测试资产；`scripts/gate.sh` 的 `conformance` / `e2e` 门禁以本目录为准据。

| 子目录 | 用途 | 落地任务 | 现状 |
| -------- | ------ | ---------- | ------ |
| `conformance/` | 协议一致性用例集 **C-1~C-6** | **T1**（Issue #67） | ✅ **已落地**：`c-1-version-match-handshake.rs` … `c-6-oversize-frame-rejected.rs` |
| `e2e/` | 端到端主流程与异常流程 | T13 | ⏳ 未创建 ⇒ `e2e` 门禁按设计判 `not_implemented` |

## 与门禁的接口（机械判据，勿凭印象）

1. `conformance` 门禁分两段：
   - `probe_conformance()`：**按文件名**判存在性 —— 要求本目录下 `c-<n>-*.rs`（n = 1..6）**各至少一个**；
   - `run_conformance()`：执行 **目标名 `conformance`**（`cargo test --workspace --test conformance`）。
2. **★反假绿要求**：用例文件**必须由该目标真实 include/执行**（`crates/protocol/tests/conformance.rs` 用 `#[path = "../../../tests/conformance/c-<n>-*.rs"]` 引入）——
   **禁止**"文件存在但从未被执行"（那会让 probe 绿而实际没跑）。改动时请同时核对 `probe` 与 `run` 两侧语义一致。
3. `e2e` 门禁同理：T13 落地 `tests/e2e/` 与对应脚本后，该门禁才会由 `not_implemented` 转为可判红绿。

## 相关

- 测量规格的唯一真相源：Epic #3 §4.11；门禁判据文本：`scripts/gate.sh` 的 `gate_criteria()`。
- 协议消息/事件 Schema（可读镜像）：[`docs/schema/messages/protocol-v1.md`](../docs/schema/messages/protocol-v1.md)（**真相源是 `proto/**/*.proto`**）。
