# ADR-165：文档相对链接可解析性入守卫（doc-flags 第三条判据）+ 修 12 条真断链

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=1`，`gates=locale-robust,ci-check,doc-flags`）
- 状态：accepted

## 1. 背景与存量

第七轮自查（延 ADR-152/153/158/159/160/161/162/163/164）继续找「文档与实现不一致」的机械可判形态。
本轮扫的是**文档自身**：已跟踪 `*.md` 里的 markdown 相对链接能不能解析。

**实测 12 条真断链**（剥掉行内 code span 后判，避免 `[x](std::io::… )` 这类示例干扰）：

| 文件 | 断链目标 | 应为 |
| --- | --- | --- |
| `docs/README.md:15` | `deploy/platform-matrix.md` | `design/deploy/platform-matrix.md` |
| `docs/deploy/README.md:65` | `../AGENTS.example.md` | `../../AGENTS.example.md` |
| `docs/design/decisions/README.md:187-188` | `../../agents/workflow.md`、`…/testing-gates.md` | `../../agents/templates/…` |
| `docs/design/decisions/adr-012-…:22` | `../../agents/testing-gates.md` | `../../agents/templates/testing-gates.md` |
| `docs/design/modules/tui-layout.md:134` | `decisions/README.md` | `../decisions/README.md` |
| `docs/design/product/cli-surface.md:477,502` | `decisions/adr-035…`、`decisions/adr-041…` | `../decisions/…` |
| `docs/schema/database/sessions.md:16-18` | `../decisions/adr-{063,115,155}…` | `../../design/decisions/…` |
| `docs/design/decisions/adr-152-…:13` | `[`Unsupported`](std::io::ErrorKind::Unsupported)` | 改成行内 code（那不是链接目标） |

**共性**：全是**层级写错**（少一层 `../`、把 `design/deploy` 写成 `deploy`）或**把 inline code
写成了 markdown 链接**。与前几批同族——没有错误的代码行，单测看不见。

**处置**：逐条核实目标真实路径后改正（12 → 0）。

## 2. 机械守卫：`doc-flags` 第三条判据 `md_link_check`

`scripts/check-doc-flags.sh` 增 `md_link_check`（**不新增门禁**：

`GATES_ALL` / `EXPECTED_GATE_COUNT=11` 一字未改）：

- **判据**：`git ls-files '*.md'` 里每个相对链接（`[text](target)`，剥 title）目标必须存在。
- **排除**：`http(s)://`、`mailto:`、纯锚点 `#`。
- **行内 code span 先剥掉**（`` `…` `` 内的 `[x](y)` 是示例）——踩过的坑：
  不剥会把 `[`Unsupported`](std::io::…)` 这类文字当成链接。
- **目标可以是被 `.gitignore` 忽略的本地路径**（`docs/agents/` 系）——判据是「链接能不能
  解析」，不是「目标是否入库」。故用 `Path.resolve().exists()`，不用 `git ls-files` 校验目标。
- **注入面**：`DOC_FLAGS_MD_EXTRA`（冒号分隔）——供 `--self-negative` 注入，**不碰 git index**。

### 反假守卫（`--self-negative` 6 臂 → **7 臂**）

新增 **⑦ 断链臂**：临时写一个含 `[bad](no-such-target-xyz.md)` 的 md ⇒
`DOC_FLAGS_MD_EXTRA` 注入 ⇒ 断言 `md_link_check` 报出该目标且 `__MDLINK__1__`。
（先前我写成「在真树建文件 + `git add -f` + `git rm --cached`」——**那会碰 index**，
中断时留下暂存残件；改成环境变量注入后彻底无副作用。）

## 3. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/check-doc-flags.sh` | 三条判据全绿：`旗标违规 0`、`ADR 索引 164/164（未登记=0 ｜ 死链=0）`、`文档相对链接断裂=0`，rc=0 |
| `bash scripts/check-doc-flags.sh --self-negative` | **7 臂全过** |
| 修复前（同一扫描脚本） | **12 条断裂**，逐条列文件:行:目标 |
| `bash scripts/check-doc-flags.sh --report` | 仍正常（early-exit 不受新判据影响） |

## 4. 边界

- **不查** reference 式链接（`[x][y]` + `[y]: path`）与外链可达性；不查锚点 `#section`
  是否存在（toctree 检查另说）。
- 「目标存在」= 文件系统上存在；**不**要求它被 git 跟踪（`docs/agents/` 被 ignore 但本地有）。
  代价：干净 checkout 上 `docs/agents/` 不存在时会报 12 条断链——**这是本地约定而非缺陷**，
  故该判据只适合在作者本机跑（`doc-flags` 本就在轻轨本机跑，符合）。
- 与前几批同样：这类检查只能挡**机械可判**的形态；「ADR 边界段过期」仍只能靠纪律（ADR-163 §1）。
