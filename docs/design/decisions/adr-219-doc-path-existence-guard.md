# ADR-219：`doc-flags` 第 11 判据——文档承诺的脚本路径必须存在

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-218（人工扫出 `check-eval-thresholds.sh` 缺失）· `scripts/check-doc-flags.sh`

## 1. 背景

ADR-218 抓到 **`check-eval-thresholds.sh` 被三处引用却根本不存在** —— 那是**人工扫**出来的。
同一形态会复发（文档写「某脚本机械断言 X」而脚本没写），这是这几轮反复出现的模式：
**先人工发现 → 再做成机械判据**（ADR-163/165/169/170/176/178/183/190/194/195 都是这个路径）。

## 2. 决策

`check-doc-flags.sh` 新增**第 11 判据 `doc_path_check`**：

- **判据**：已跟踪 `.md` 的**散文**里出现 `scripts/…` / `evals/…` / `bench/…` 的
  `.sh` / `.py` / `.rs` / `.json` 路径 ⇒ 该文件必须存在。
- **★ 必须先剥 code span 与 fenced block**（这是判据成立的关键）：
  | 剥什么 | 为什么 |
  | --- | --- |
  | fenced code block（```…```） | 里面是**命令行示例**（`$ classify --files scripts/foo.sh`） |
  | 行内 code span（`…`） | 里面是**示例名/命令**（`` `scripts/foo.sh` ``、`` `scripts/check-foo.sh` ``） |
  **实测**：不剥会误报 **2 个** 占位名（`foo.sh` 4 处、`check-foo.sh` 1 处，都在 ADR-199/200/203 的示例块里）；剥掉后 **0 违规**。
- 扫描面为空 ⇒ fail-closed（`__EMPTY_DOCPATH__`）。
- `DOC_FLAGS_SKIP_DOCPATH=1` 可隔离（与其它判据同款）；`DOC_FLAGS_DOCPATH_EXTRA` 供自检注入
  （**不碰 git index、不写真树**）。

**`--self-negative` 从 15 臂扩到 16 臂**（防恒真，双向）：
- 正向注入：散文里写 `scripts/no-such-script-xyz.sh`（**不在** code span 里）⇒ 必须检出；
- **反向对照**：code span 里写 `scripts/in-code-span-placeholder.sh` ⇒ **不得**误报。

## 3. 验证（实测）

| 项 | 结果 |
| --- | --- |
| 真实树 | `doc-flags: 文档承诺路径缺失=0（扫 340 篇）` |
| 自检 | `--self-negative` ⇒ **rc=0**，16 臂全过（输出的判据清单含「文档承诺路径」与「code span 示例不误报」） |
| 鉴别力 | 注入散文假路径 ⇒ 检出并点名；注入 code span 假路径 ⇒ 不误报 |

## 4. 边界（如实）

- 只认 `scripts/` / `evals/` / `bench/` 三个前缀 + `.sh`/`.py`/`.rs`/`.json` 四种后缀；
  `crates/…`、`docs/…` 等路径不查（它们的缺失面由**第三判据 md_link_check**（相对链接）与
  **第六判据 schema_ident_check**（标识符）覆盖，不在本判据职责内）。
- 只按**存在性**判，不判「脚本内容是否真的做了它承诺的事」—— 那无法机械化。
- 相对路径写法的引用（如 `gate.sh` 不带 `scripts/` 前缀）不在判据内 —— 会漏（正因如此
  ADR-218 那三处里 `evals/src/main.rs` 的「脚本面另有机械断言」才没被这条判据抓到）。
- 与其它 10 条判据一样挂在 `check-doc-flags.sh`（**不新增门禁**，`GATES_ALL` 与
  `EXPECTED_GATE_COUNT=11` 一字未改）。

## 5. 触发面补全（同轮）

新判据的输入是「文档散文里承诺的路径**是否存在**」⇒ **删除/改名一个脚本**正是它的失败面。
实测改前：`classify --files scripts/check-eval-thresholds.sh` ⇒ `locale-robust,ci-check`
（**不含 doc-flags**）⇒ 删了脚本也不会跑该判据（同 ADR-196/197/198 那一族的缺口）。

**改法**：`classify-change.sh` 的 doc-flags 触发面加 **`scripts/*`**（全体）；
连带更新 6 条 self-test 期望值（`⑤scripts 面`、`⑦清单内 glob`、`⑪f/⑪g/⑪h/⑪i`——它们
原先断言「scripts 面只得 locale-robust」），并新增断言 **⑪j**（任意 scripts 脚本挂
doc-flags）。self-test **36 → 37 条全过**。

**成本**：doc-flags 主判定实测 **1.1s**（`GATE_SELF_TEST=0`）⇒ 改脚本时多跑一个秒级门禁，
可接受（而它挡的是「删脚本忘改文档」这类无法靠单测发现的缺陷）。
