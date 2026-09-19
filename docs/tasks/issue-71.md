# Issue #71 — chore(scripts): 全量 TC 回放既有红（18 例）

- 类型：chore
- 状态：done
- 分支：`fix/71-negative-tests-red`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/71
- 关联：**#72**（安装布局缺陷——本 Issue 的**共同根因**，但处置方向相反，见 §5）
- 修复提交：`cd1f083`
- 版本：未打 tag（轻轨改动，非发布批次）

## 1. 背景

`scripts/negative-tests.sh`（全量 TC 回放）在 `main` 上**本就是红的**；它是发布门
（`scripts/release-gate.sh` 第 4 步）的**必过项**，故**发布门恒不可通过**。

| 版本 | passed | failed |
| --- | --- | --- |
| 基线 `a3d08c6` | 142 | **20** |
| Issue #70 后 | 144 | 18 |
| **本 Issue 后** | **162** | **0** |

## 2. 根因（单一）

`a3d08c6`（「全局标准收敛」）把标准源文件从 `docs/agents/` 移入 `docs/agents/templates/`，
并同步改了 `standard-map.txt` 的**左侧(src)**；**右侧(dst)保持浅布局** `docs/agents/X`。

随后对 `scripts/negative-tests.sh` 做了一次**整片盲目替换**（114 行），把**全局侧(dst)**路径
也换成了 `templates/`。结果：**装配打在不存在的位置**——

```console
printf x >>"$AG/docs/agents/templates/roles.md"   # 父目录不存在 → 静默失败
ln -s ...  "$AG/docs/agents/templates/workflow.md" # 同上
mkdir -p   "$AG17d/docs/agents/templates/roles.md" # mkdir -p 会建出**错误位置**
```

⇒ 被测行为**从未被触发**，用例于是假红（少数判据反而因"什么都没发生"而假绿）。

**这就是为什么必须先做基线对照**：18 例中有相当一部分并非产品缺陷，而是**测试自身坏了**。

## 3. 分诊表（18 例，三类，无一未归因）

### A 类 · 路径错位（全局侧误加 `templates/`）—— 13 例

| 用例 | 修法 |
| --- | --- |
| `TC-8-2` | 篡改路径 + `DRIFT:` 断言改浅布局 |
| `TC-8-10` | **随 `TC-8-2` 自动修复**（见 §4 依赖链） |
| `TC-8-16` | 装配路径 + map 的 dst 侧 |
| `TC-8-17` | 符号链接目标随 `roles.md` 搬家而断链 → `templates/roles.md`（**仓库侧**修正） |
| `TC-14-6` | 篡改路径 + 备份内查找路径 |
| `TC-14-3` | 外来同名文件装配路径 + 断言路径 |
| `TC-14-F7` | `rm` + `ln -s` 装配路径 |
| `TC-14-F8` | `rm` + `ln` 装配路径 |
| `TC-17-1b` / `TC-17-1c` | 前置安装断言 + 硬链接装配路径 |
| `TC-17-5` | 目录占位装配路径 + 断言路径 |
| `TC-17-6` | 目标文件断言路径 |
| `TC-23-2` | 篡改路径 + 备份内查找路径 |

> `TC-8-17` 的特殊性：**不是**盲目替换造成的，而是 `roles.md` **文件搬家**导致相对符号链接断链。
> 断链后 sync 以「真源缺失」而非「符号链接」拒绝——用例本就要求**指名拒绝原因**，故被正确判红。

### B 类 · harness 自身缺陷（漏 `mkdir`）—— 4 例

| 用例 | 修法 |
| --- | --- |
| `TC-W-2` ~ `TC-W-5` | `n57_make_copy()` 建了 `docs/agents/` 但 `cp` 目标在 `docs/agents/templates/` ⇒ `cp` 失败返回 1。**补 `mkdir -p`** |

> 检查器 `check-no-global-writes.sh` 的 `DOC_FILE="${ROOT}/docs/agents/templates/standard-sync.md"`
> 是**仓库侧**，本来正确；错的是复制品构造漏了该层级。故 `TC-W-5` 观测到的
> `rc=2 + fail-closed 命中=1` 是判据 3 目标缺失导致的**级联**，不是守卫失效。

### C 类 · 口径未重算 —— 1 例

| 用例 | 修法 |
| --- | --- |
| `TC-26-3` | `a3d08c6` 改了 `docs/principles/threat-matrix.md`（6 行）却**未同提交重算** `self-sha256` |

按矩阵 §2 第 7 条的算法重算：把含 `self-sha256 =` 的行中 64 位十六进制字段整体替换为 64 个 `0`
后对全文求 SHA-256，该值必须等于字段原值（构造性不动点）。

```text
旧锚 9c4532a7…d43ecc  →  新锚 2d90d81f…7f8107
复核：存储 == 实算 ✅     防恒真：人为篡改后 !=  → 被检出 ✅
```

## 4. 关键发现：`TC-8-2` → `TC-8-6` → `TC-8-10` 是**一条依赖链**

`TC-8-10` 断言「同步前自动备份已产生且非空」，但它自身**不制造**任何覆盖。
真正的覆盖来自上游：

1. `TC-8-2` 篡改全局副本（**旧版篡改的是真实路径**）；
2. `TC-8-6` 的**首次**同步（输出被丢弃）把文件**改回去** ⇒ 产生备份；
3. `TC-8-10` 于是有备份可查。

`TC-8-2` 的路径一坏，2→6→10 **三例同时红**。这解释了"某例失败信息与自身无关"的现象，
也再次说明**逐例独立复现**优于读日志猜因。

## 5. 与 #72 的关系（重要：处置方向相反）

同一个布局事实，两条路线：

| | 本 Issue #71 | Issue #72 |
| --- | --- | --- |
| 主张 | **测试对齐现状**：dst 保持浅布局 `docs/agents/X` | **改安装布局**：dst 与真源同深度 `docs/agents/templates/X` |
| 理由 | 现状是**全部消费方**已在引用的路径；改布局是破坏性变更 | 同深度才能让跨层相对链接在两种布局下都成立 |
| 状态 | **已实施** | **未决**（方案 a/b/c） |

**若 #72 最终选方案 a**，则本 Issue 的 20 处改动需**随同一次提交反向回改**
（测试 + `standard-map.txt` + `check-no-global-writes.sh` 必须**同时**改，不可只改一处）。
本 Issue 已把该风险登记在测试脚本头部注释中。

## 6. 防复发

`scripts/negative-tests.sh` 头部新增「**路径约定（改本脚本前必读）**」：

- 仓库侧(src)：`docs/agents/templates/<file>.md`
- 全局侧(dst)：`docs/agents/<file>.md`
- 判据：`<VAR>` 是 `PI_AGENT_DIR` 类（`STD_AGENT`/`STD3`/`AG14`/`AGF7`/`AG17a`/`A23b`…）⇒ 全局侧；
  是 `ROOT_DIR` 或临时 worktree（`WT2`/`WT9`…）⇒ 仓库侧；
  map 字面量 **左保留、右去掉** `templates/`。
- 明令：**不要**对本文件的 `docs/agents/` 做全局替换。

## 7. 纪律自证（未做的事）

- **未改任何期望值**：判据、阈值、期望计数、注入串一律原样保留。
- **未新增 skip 豁免**：`skipped=0`。
- 未把"既有红"当成噪声关掉；每一例都定位到机制层面。
- 顺带项（已声明）：`SC2034`（`out23b` 未使用）为**改动前既有**告警（已用 `shellcheck` 对
  `HEAD` 版本核对：改动前 1 条 / 改动后 1 条），仅用于 `TC-23-2` 诊断信息，未改判据。

## 8. 门禁证据

```text
negative-tests.sh        passed=162 failed=0 skipped=0     （基线 142/20）
gate.sh all              passed=6 failed=0 not_implemented=3（与改动前一致）
locale-robust            violations=0（扫描 20 个 *.sh）
classify-change.sh       track=light contract_check=0 gates=locale-robust,ci-check
```
