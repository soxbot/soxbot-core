# ADR-189：`threat-matrix.md` 的 `self-sha256` 自锚失效（`e977752b` 改矩阵未重算）

- **状态**：已采纳（轻轨，`contract_check=0`）
- **日期**：2027-01-01
- **关联**：`docs/principles/threat-matrix.md` §2 第 7 条（自校验锚）· `negative-tests.sh` TC-26-3 · `INTERNAL_DOCS_PRESENT` 开源检出守卫

## 1. 问题

`docs/principles/threat-matrix.md` §1 前导有一个 **`self-sha256`** 自校验锚（§2 第 7 条）：把该行 64 位十六进制替换为 64 个 `0` 后对全文算 SHA-256，必须等于原值。实测：

```
declared  = 2d266974ab800126c8538f8e55d52e7ccf41e638c489f54cb4201637b4dd3e01
computed  = d900dedcdc51b536436c8acd7ee92e2787b6de037a244884575f028a78b008d1
→ SELF-SHA256 MISMATCH
```

**根因**：`e977752b`（2026-12-27，「安全 L3 上游可信」）在矩阵里**追加了 §5 模型侧威胁面**，但**没有同提交重算 self-sha256**（grep 该提交的 diff：self-sha256 行未变）。§2 第 7 条明确写「修改本矩阵必须在同一提交内重算该锚」。

**为什么一直没被发现**：`negative-tests.sh` 的 `TC-26-3` 只固化这条判定，而 TC-26 整段被**开源检出守卫**（`INTERNAL_DOCS_PRESENT=0`，`HEAD:docs/agents/AGENTS.global.md` 不存在）**`na` 掉** ⇒ 测试机第 2 轮 negative 103 passed 里没有它（实测 grep 日志：零处 `TC-26`）。

## 2. 改法

按 §2 第 7 条给的一行命令重算并写回 self-sha256 ⇒ 复验 `SELF-SHA256 OK`。

## 3. 顺带核对（一致，未动）

- §1 前导的 **`scripts/sync-standard.sh` 的 sha256 声明**（`d9f65b95…`）与当前脚本实算**一致**（另一条锚，不同机制）。
- `threat-matrix.md` **不在** `scripts/standard-map.txt` 里 ⇒ 不进标准同步，无需 `sync-standard.sh`（实测 drift 检查仍 `OK 15/15`）。
- 只有这一个文件带 `self-sha256 = <64hex>` 自锚。

## 4. 边界

- 这条自锚**在有内部文档的检出上**能被 `TC-26-3` 检出，**开源检出上检不出**（`na`）。要补只能在开源检出里另加一条纯脚本断言 —— 本轮未做（属脚本改动，另议）。
- 只修了值，没有复核 §5 新增内容的正确性（那是 `e977752b` 的工作）。
