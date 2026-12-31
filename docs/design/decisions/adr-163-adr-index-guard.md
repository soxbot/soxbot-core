# ADR-163：ADR 索引覆盖率入机械守卫（doc-flags 第二条判据）+ 补齐 41 份未登记 ADR

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=1`，`gates=locale-robust,ci-check,doc-flags`）
- 状态：accepted

## 1. 背景

前五批（ADR-152/153/158 §5/159/160/161/162）都在清「文档/注释说『未实现』而实现已在」这类缺陷。
它们都是**靠人工扫**出来的。本轮换方向：给这个缺陷族加**机械守卫**，并顺手补掉查出来的存量。

**为什么不能简单做**：我试了两个启发式判据，都**不可机械判**：

| 设想判据 | 实测 | 结论 |
| --- | --- | --- |
| 「含『未做/未实现』且无 ADR 指向的行」 | `docs/design/decisions/` 命中 **140** 处，其中 **87** 处无指向——但它们**大多真的未做**（`adr-024` 的 D-29…D-50 表、`adr-071` 的「未做/边界」节） | **误报率太高**，不能做门禁 |
| 「`adr-NNN` 引用指向存在的文件」 | 死引用 **0** | 判据成立但当下零检出（留作可选项） |

⇒ 选了一个**当下有 41 例存量、且判据精确**的形态：

## 2. 存量：41 份 ADR 不在 README 索引里

| 编号 | 例 |
| --- | --- |
| 39, 40, 49 | `adr-039-shell-tui-text-catalog`、`adr-040-i18n-scanner-unwrap-or-fix`、`adr-049-usage-cache-tokens` |
| **55–95 连续 38 份** | `adr-063-session-model-isolation`、`adr-070-release-0.12.2-contract-compat`、`adr-080-fd-budget-at-gate-entry`、`adr-090-status-tree-keeps-newest-tail-window`、`adr-095-sensitive-artifact-boundary` … |

`docs/design/decisions/README.md` 的索引表只列了 **121** 份，而 `adr-*.md` 有 **162** 份；
「索引里列了但文件不存在」= 0（无反例）。这与前五批的缺陷**同族**：没有错误的代码行，
单测看不见——**新增 ADR 忘了写索引**。

**处置**：从每份 ADR 的首行抽标题，按编号顺序插入索引表（+41 行，纯增）。现 **162/162 对齐**。

## 3. 机械守卫：`doc-flags` 第二条判据 `adr_index_check`

挂在 `scripts/check-doc-flags.sh`（**既有**门禁，**不新增**门禁 ⇒ `GATES_ALL` 与
`EXPECTED_GATE_COUNT=11` 一字未改，符合 AGENTS.md §1「轻轨不新增门禁」）。

- **判据**：`docs/design/decisions/adr-*.md` 的每个文件，都必须被
  `docs/design/decisions/README.md` 的索引表里被链接一次（markdown 链接目标）。
- **反向（死链）已补**（ADR-164）：索引里指向不存在 `adr-*.md` 的链接也判红。补的原因是它**立刻抓到 1 例**——本 ADR 自己写的说明文字 `(adr-….md)` 被当成链接。
- **fail-closed**：ADR 目录或 README 缺失 ⇒ `__EMPTY_ADR__` ⇒ rc=2。
- 输出两行：`doc-flags: ADR 索引覆盖 162/162（未登记=0）` + 缺登记时逐条指名。

### 反假守卫（R3 强制）——`--self-negative` 扩到 5 臂

| 臂 | 内容 | 结果 |
| --- | --- | --- |
| ① | 真实树基线必须绿 | ✓ |
| ② | 注入不存在的旗标 ⇒ 红 + 指名文件 | ✓ |
| ③ | 已知存在的旗标不误报（判据有鉴别力） | ✓ |
| **④** | 注入 `adr-999-selfneg-probe.md`（未登记）⇒ **被检出 + 指名** | ✓ |
| **⑤** | 真实树 ADR 索引必须**全登记**（否则 ④ 的检出无意义） | ✓（`__ADRMISS__0__`） |

> ④ 会往真树写一个临时文件再删——已加 `trap` 保证中断也清理（不让它污染工作树，
> 否则 `negative-tests.sh` 的干净树守卫会红）。

**判据有鉴别力（手工验证）**：把 `adr-161` 的链接改成 `adr-161-YYYY.md` ⇒
`doc-flags: 有 ADR 未登记进 README 索引（1 份）：adr-161-stale-docs-fourth-batch.md`，
**rc=1**；恢复 ⇒ 162/162，rc=0。

## 4. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/check-doc-flags.sh` | `ADR 索引覆盖 162/162（未登记=0）`，rc=0 |
| `bash scripts/check-doc-flags.sh --self-negative` | **5 臂全过**（含新增 ④⑤） |
| 手工负例（改坏一个链接） | rc=**1** + 指名缺失文件；恢复 rc=0 |
| `bash scripts/classify-change.sh` | `files=2 track=light contract_check=1 gates=locale-robust,ci-check,doc-flags` |
| `bash -n scripts/check-doc-flags.sh` | 语法 OK |

## 5. 边界与老实说

- **它挡住的只是「新增 ADR 忘登记索引」**，不是前五批那种「ADR 边界段过期」——
  §1 已证明那个形态做不成机械判据（误报 87 处）。要挡那个只能靠「写新 ADR 时顺手回填」
  的纪律，没有机器。
- **索引补齐是「从首行抽标题」**：41 行的标题可能与作者原意措辞不同（首行 `# ADR-NNN：xxx`）。
  内容准确（同一份文件自述），但不是人手写的索引语。
- **临时文件写进真树**：`--self-negative` 的 ④ 臂在 `docs/design/decisions/` 下建一个
  probe 文件再删——为了不引入第三套判据入口。已加 `trap`；若进程被 `SIGKILL`，
  probe 会残留（`git status` 可见，下一次 `doc-flags` 会把它当未登记 ADR 报红）。
