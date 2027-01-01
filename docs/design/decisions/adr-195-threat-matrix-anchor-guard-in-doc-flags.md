# ADR-195：威胁矩阵语义锚校验接入 `doc-flags`（第十判据）

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-189（自锚失效）· ADR-193（未尽事项）· `negative-tests.sh` TC-26-1/26-2

## 1. 问题

`negative-tests.sh` 的 **TC-26-1/26-2** 校验「`threat-matrix.md` 的语义锚 ⟦关键字#N⟧ ↔ `scripts/sync-standard.sh` 实现 + 基准 sha256」。但它整段在 **`INTERNAL_DOCS_PRESENT=0`（开源检出）时被 `na` 掉** —— 而它校验的两份文件（`docs/principles/threat-matrix.md`、`scripts/sync-standard.sh`）**都是在库文件** ⇒ 这个守卫对它是**误伤**：开源检出上没人拦「改了 `sync-standard.sh` 却没重核矩阵」。

ADR-189 查出 `self-sha256` 自锚失配时发现的正是这条（当时日志里 grep 不到 TC-26）；ADR-193 把它列为未尽事项。

## 2. 改法

**抽出独立脚本 `scripts/check-threat-matrix.sh`**（判据**逐字照搬** TC-26-1 的口径，不重写）：

- `MX_SPEC`（锚 → 该行必须含的 claim）的**唯一真源仍在 `negative-tests.sh`**（避免两份漂移）；新脚本用 python 精确抽取并还原 shell 单引号转义（`'"'"'` → `'`）。
- 判据：锚集双射（矩阵 ⟦…⟧ ↔ `MX_SPEC`：`UNCOVERED` / `STALE`）· 每个锚解析到「第 N 个含该字面关键字的行」且该行含 claim（`MISMATCH`）· 矩阵前导 `sha256 \`…\`` 基准与脚本实算相等（`BASE`）。
- 输出：`THREAT-MATRIX MISMATCH=… UNCOVERED=… STALE=… BASE=… refs=…`；全零 + `BASE=1` ⇒ rc=0；否则 rc=1；前置缺失 ⇒ rc=2（fail-closed）。
- **`doc-flags` 第十判据 `threat_matrix_check`** 调用它（`DOC_FLAGS_SKIP_THREATMATRIX=1` 可隔离），输出行：
  `doc-flags: 威胁矩阵语义锚 OK（THREAT-MATRIX MISMATCH=0 UNCOVERED=0 STALE=0 BASE=1 refs=37）`
- **`--self-negative` 14 → 15 臂**：⑮ 把矩阵拷一份、把某个锚的 `#1` 改成 `#2` ⇒ 必须非全零（实测 `UNCOVERED=1`）⇒ 防恒真；跑完还原。

**实测**：`check-threat-matrix.sh` 单独跑 ⇒ rc=0，`refs=37`；`threat-matrix.md` 的 `self-sha256` 未被改动（仍 `SELF-SHA256 OK`）。

## 3. 边界

- `MX_SPEC` 仍住在 `negative-tests.sh`（本轮没搬）⇒ **两份文件耦合**：若哪天把 `MX_SPEC` 改名/搬走，新脚本抽不到会 fail-closed（rc=2）而不是静默通过。
- `TC-26-1/2` 原样保留在 `negative-tests.sh`（有内部文档的检出上仍会跑一遍）⇒ 同一判据在两处跑，**这是有意的冗余**（不是两套口径：都从 `MX_SPEC` 取）。
- 第十判据只覆盖 `threat-matrix.md` 这一个自锚文档的**语义锚**；`self-sha256` 那一项是第八判据（ADR-190）。
