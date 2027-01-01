# ADR-220：`doc-flags` 第 12 判据——markdown 锚点必须存在

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-165 §4（把这条登记为边界）· `scripts/check-doc-flags.sh`

## 1. 背景

ADR-165 §4 自己写明「不查锚点是否存在」。实测缺口在哪：

**第三判据 `md_link_check` 的正则是 `\[[^\]\n]*\]\(([^)#\s]+)(?:\s+"[^"]*")?\)`**
—— 目标里**含 `#` 就不匹配** ⇒ `[x](messages.md#handshake)`、`[x](#handshake)` 这类
**从来没被检查过**。

实测树里有 **61 个带锚链接**（其中 `messages.md` 内部就有几十个 `[ApprovalAnswer](#approvalanswer)`）。

## 2. 决策

`check-doc-flags.sh` 新增**第 12 判据 `md_anchor_check`**。

### 2.1 锚点解析（两种形态都认）

| 形态 | 例 | 取到的锚点 |
| --- | --- | --- |
| **显式锚点**（MkDocs） | `### Handshake {#handshake}` | `handshake` |
| GitHub slug | `### Handshake` | `handshake`（小写、剥反引号与标点、保留 CJK、空格→`-`） |

**★ 重复标题要加后缀**（GitHub 行为）：同名标题第 2 个起是 `<slug>-1`、`-2`。
实测本仓有 **3 处重复标题**（`adr-012` 的「修订记录」×2；`release-0.11.1-review.md`
的「结论」×3、「blocker」×2）⇒ 不加后缀会把它们后面的锚点判成断裂（误报）。

### 2.2 判据

- `[x](file.md#frag)` / `[x](#frag)` 的 frag 必须在目标文件的锚点集里；
- **目标文件不存在 ⇒ 交给第三判据**（md_link_check），本判据 `continue`（不重复报）；
- 剥 fenced block 与行内 code span（示例不算链接）；
- 扫描面为空 ⇒ fail-closed（`__EMPTY_ANCHOR__`）；
- `DOC_FLAGS_SKIP_ANCHOR=1` 可隔离；`DOC_FLAGS_ANCHOR_EXTRA` 供自检注入（不碰 git index）。

**`--self-negative` 从 16 臂扩到 17 臂（双向）**：注入指向不存在标题的锚链接 ⇒ 必须检出；
同一文件里指向**存在**标题的锚链接 ⇒ 不得误报。

## 3. 验证（实测）

| 项 | 结果 |
| --- | --- |
| 第一次探针（未解析 `{#anchor}`） | 报 **54 个 bad** ⇒ 全是**误报**：protocol 文档的标题带显式锚点 `{#handshake}` |
| 修正后（认两种锚点） | **0 bad** |
| 重复标题 | 探测到 3 处（不处理会误报）—— 已按 GitHub 行为加 `-1/-2` 后缀 |
| 真实树 | `doc-flags: markdown 锚点断裂=0（扫 341 篇）` |
| 自检 | `--self-negative` ⇒ **rc=0**，17 臂全过 |

## 4. 边界（如实）

- slug 规则是**近似 GitHub** 的（保留 CJK、剥标点、空格→`-`）；若某标题含 GitHub 会
  特殊处理的字符（emoji、纯符号），本判据可能漏判或误判 —— 当前树 0 例。
- 只查**同仓 `.md` 内部**的锚点；外链（`https://…#frag`）不查。
- 不查 reference 式链接（`[x][y]` + `[y]: path#frag`）—— 与第三判据同口径。
- 目标文件不存在时不报（交给第三判据）；若第三判据也被 `DOC_FLAGS_SKIP_MDLINK=1`
  隔离，则这类链接**两边都不查**（仅在隔离调试时成立，正常不隔离）。
