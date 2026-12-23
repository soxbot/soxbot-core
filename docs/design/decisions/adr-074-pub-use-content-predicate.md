# ADR-074：`pub use` 重导出面的内容判据（`crates/*/src/*.rs` 的 diff 行判定）

- **日期**：2026-12-23
- **状态**：已接受
- **关联**：ADR-073（上一轮把 `mod.rs` 入清单、消除双份真源；其「边界」段把 `src/foo.rs`
  的 `pub use` 记为**仍漏检**，本 ADR 处置该条）、ADR-071 / ADR-072（同源判例）
- **触发**：业主确认（经 `socratic-plan` 访谈，全部选推荐项）——「`src/foo.rs` 那条残留边界要不要修」

## 背景（事实）

`src/foo.rs` 里的 `pub use` 是公开面，但清单里没有任何模式覆盖它。本仓现存两处：

- `crates/core/src/agent/run.rs:168` `pub use crate::provider::retry::RETRY_BACKOFF;`
- `crates/runtime/src/run.rs:37` `pub use soxbot_core::agent::RunEvent;`

**为什么不能用「把这两个路径加进清单」的办法**：

| 度量（近 200 笔提交） | 数值 |
| --- | --- |
| 触及 `crates/core/src/agent/run.rs` 或 `crates/runtime/src/run.rs` 的提交 | **183 笔** |
| 其中真正增改 `pub use` 行的 | **2 笔** |

⇒ 按路径纳入 `SENSITIVE_CONTRACT_LIST` 等于让 **183/200** 的提交被要求写契约说明，
不可接受。所以只能**按内容判**（读 diff 的新增/删除行）。

## 决定

### 1. 判据：diff 增删行里的**行首 `pub use`**

> **后续（2026-12-23）**：本节的「行首」口径已由 **ADR-075** 放宽为**语句级**
> （`line_has_top_pub_use()`：按 `;` 切段、段首去空白与 `#[...]` 后判 `pub use`），
> 故下表的「注释」一行与「边界 2」不再是现状，保留原文以记录当时的决定。

`scripts/classify-change.sh` 新增 `pub_use_paths_from_diff()`：读 unified diff 文本，
命中条件为「以 `+` 或 `-` 开头的行，去掉首字符后匹配 `^[[:space:]]*pub use[[:space:]]`」。
命中路径还要过 `is_crate_src_rs()`（`crates/*/src/*.rs`，`case` 的 `*` 跨 `/`）。

**判据口径（逐条选择，均经业主确认）**：

| 形态 | 是否契约面 | 理由 |
| --- | --- | --- |
| 新增顶层 `pub use X`（含缩进） | **是** | 公开面新增 |
| **删除** `pub use X`（即 `-` 行） | **是** | 删除也是改公开面（与「改公开面即契约面」同一语义） |
| **纯改名**（内容不变，`git mv`） | **是** | 公开面换了路径；`git diff -U0` 对 100% rename **不输出内容行**，故另走 `--name-status -M` 的 `R*` 行，源路径与目标路径都算命中 |
| `pub(crate) use` / `pub(super) use` | **否** | crate 内部，不是对外公开面（实测本仓当前 0 处 `pub(crate) use`） |
| `// pub use`、`* pub use`（注释） | **否** | 行首有非空白字符 ⇒ 不匹配 `^[[:space:]]*pub use` |
| 上下文行（diff 里未改的 `pub use`） | **否** | 只认以 `+`/`-` 开头的行 |
| `crates/*/tests/**`、`docs/**` 里的 `pub use` | **否** | 非 `crates/*/src/*.rs`，过不了 `is_crate_src_rs` |

**未跟踪的新文件**：整文件都是新增行 ⇒ 用 `git ls-files --others --exclude-standard` 取名单，
有行首 `pub use` 即命中。

### 2. 两个入口怎么拿到「diff 内容」

- **git 推导入口**（默认）：`collect_pub_use_paths()` 自己从
  `git diff -U0 <base>...HEAD` + `git diff -U0 HEAD` + 未跟踪新文件 + `--name-status -M`
  算命中集合。
- **`--files` 入口**（self-test 用、`check-contract-compat.sh --files` 用）：**没有 diff 内容可读**。
  按业主选择新增 `--pub-use-files "a b c"`：调用方给出命中集合；不给 ⇒ 空集
  （退化为纯路径判，与旧行为一致）。这是**显式**的，不会假装判过内容。

### 3. 输出面（新增一行，既有两行不动）

`decide()` 追加：

```
PUB_USE <path>     （内容判据命中的文件；每行一个）
```

`CLASSIFY DECISION ... contract_check=<0|1>` 的 `contract_check` **已含**内容判据命中
（任一 AFFECTED 文件 `sensitive=1` 即 1），`AFFECTED ... sensitive=<0|1>` 也含。

### 4. 接受方：`check-contract-compat.sh`

它不能只看 classify 的 `contract_check`（那是敏感面总判，不能区分契约类 / 治理类）——
所以它回收 `PUB_USE` 行并传进 `run_check()` 的第 4 参：命中集合里的文件按**契约类**处理
（需同批 `docs/design/decisions/**` 或 `docs/schema/**`）。`--files` 入口对应地新增
`--pub-use-files`。

## 边界（不声称穷尽）

1. **只看 diff 行** ⇒ 已存在但本次未改动的历史 `pub use` 不在判定内（它们当年就该带 ADR）；
   换言之本判据只管「**这次改动**把公开面变了」，不是「仓库当前状态审计」。
2. **`pub use` 必须行首** ⇒ `use foo::{a}; pub use bar;` 这种同行紧排写法会漏（本仓 0 处）。
   同理 `#[cfg(...)] pub use` 同一行写法会漏。
   （**已由 ADR-075 处置**：改为语句级判据，这两种写法现均命中。）
3. **多行形态**：`pub use foo::{` 后面的续行不会被单独判（命中靠首行）。
4. **`pub(in crate::x)`**：`pub` 后跟 `(` ⇒ 不匹配 `pub use`，不判（不是无约束对外面）。

## 影响面（如实）

- **`contract_check=1` 的触发频次**：约 **2/200** 笔提交（对照 ADR-073 把 `mod.rs` 入清单后
  的 100/200）——这一面是**精准**的，不是撒网。
- **既有自检**：`classify --self-test` 14 例 → **18 例**（⑮普通 `src/foo.rs` 命中 ⇒ 契约面、
  ⑯反向对照同文件无命中 ⇒ 非契约面、⑰`tests/` 的 `pub use` 不算、⑱文档里的不算）。
  `check-contract-compat --self-test` 10 → **13**（⑧命中但无决策文档 ⇒ 判违规、⑧命中+决策文档
  ⇒ 通过、⑧b 反向对照空集合 ⇒ 无事可做）。
- **`--print-sensitive` 输出零变化**（清单常量未动）；`SENSITIVE_LIST` 也未动。
- **`scripts/**` 改动** ⇒ 触发 `negative` 全量回放（既有纪律）。
- 判定提取面审计表（`docs/agents/gate-judgment-audit.md`，本地未跟踪）会因新增
  `case` / `[` 判定行而 N 变化，需回写（`TC-G-1` 只在内部文档存在时生效）。

## 验证（非恒真）

- **⑮ vs ⑯**：同一路径，给命中集合 `contract_check=1`，不给 `0` ⇒ 断言随内容判据变化。
- **⑰⑱ 抓到一次真缺口**：第一版实现没有在集合构造处过滤 `is_crate_src_rs`，
  自检直接转红（`PUB_USE crates/core/tests/t.rs`、`PUB_USE docs/x.md`）。
  把过滤加进 `filter_crate_src_rs` 后 18/0；再反向去掉该过滤 ⇒ 回到 16/2（已实测）。
- **⑧ vs ⑧b**：同一文件，`PUB_USE` 集合非空 ⇒ L2 判违规；空集合 ⇒ 无事可做。
- **真实 git 仓库九形态实测**（临时 init 仓库，逐例 `git diff`+`classify`）：
  注释 `pub use`=0、`pub(crate) use`=0、真 `pub use`=1、删除=1、`tests/`=0、`docs/`=0、
  未跟踪新文件=1、缩进=1、纯改名=1（源与目标都进 `PUB_USE`）。

## 契约影响（L2）

本提交触及 `scripts/classify-change.sh`、`scripts/check-contract-compat.sh`（治理类，
不需说明）+ 本 ADR（`docs/design/decisions/**`，满足「同批有说明」）。

对外契约面本身**无变化**：无新公开项、无签名变更、无盘上格式变化、无协议改动、
无新 i18n 键、无新错误变体。

## 未做 / 后续

- 不做「仓库当前状态审计」（见边界 1）。
- 不改 `GATES_ALL`：`contract-check` 仍在 `gate all` 之外（#127 裁定「不加」）。
- 不把内容判据扩展到 `crates/*/src/**/mod.rs`（那面已由 ADR-073 的路径判据覆盖）。
