# ADR-075：`pub use` 重导出判据由「行首」放宽为「语句级」

- **日期**：2026-12-23
- **状态**：已接受
- **关联**：ADR-074（引入 `pub use` 内容判据，其「边界 2」把同行紧排记为漏检，本 ADR 处置该条）、
  ADR-073（`mod.rs` 路径判据）、ADR-071 / ADR-072（同源判例）
- **触发**：业主确认（「补上同行紧排这一条边界」）

## 背景（事实）

ADR-074 的内容判据只看「行首 `pub use`」（`^[[:space:]]*pub use[[:space:]]`）。两种合法写法因此漏判：

- `use foo::{a}; pub use bar;` —— 同一行里先按常规导入、再声明重导出；
- `#[cfg(feature = "x")] pub use a::b;` —— 声明前带属性。

本仓当前实测 **0 处**（`grep -rnE ';[[:space:]]*pub use' crates/` 无命中），
所以这不是「正在漏」，而是判据**不等于公开面定义**：Rust 的公开面由语句决定，不由换行决定。
一旦有人写成同行形态，判据会静默放行 ⇒ 契约门漏检（与 ADR-071 / 072 同一类）。

## 决定

### 1. 判据改为**语句级**：`line_has_top_pub_use()`

输入是一行源码正文（已去 diff 前缀），返回 0 表示这一行里出现顶层 `pub use` 声明：

1. 按 `;` 把该行切成语句段（段数不限：`use a; pub use b; use c;` 三段都判）；
2. 每段去前导空白，再**反复**剥掉 `#[...]` 属性（`#[cfg(feature = "x")] #[allow(deprecated)] pub use a::b`）；
3. 段首是 `//` 或 `*` ⇒ 该段在注释里（`// pub use x;`、块注释续行 `* pub use x;`、`///`、`//!`），跳过；
4. 段首是 `pub use` 且紧跟空白或段尾（`pub use;` 这种裸写法也命中）⇒ 命中；
5. `pub(crate) use` / `pub(super) use` / `pub(in crate::x) use` 段首是 `pub(` ⇒ 不命中（与 ADR-072 一致：不是对外面）。

**与旧判据的差别只在「更严」这一侧**：旧判据漏的同行紧排、带属性两种写法现在命中；
不命中的形态（注释、`pub(crate)`、`pub struct`、`pub mod`、`pub used_thing::x`）一条没放宽。

### 2. 一处判据、两处出口

新增 `file_has_top_pub_use()`（逐行调 `line_has_top_pub_use`），替代两处原先内联的
`grep -Eq '^[[:space:]]*pub use[[:space:]]'`：

- `collect_pub_use_paths()` 的**未跟踪新文件**回路（整文件视为新增行）；
- `collect_pub_use_renames()` 的 `R*` 回路（纯改名时目标文件是否含顶层 `pub use`）。

`pub_use_paths_from_diff()` 的 `+`/`-` 行判定同样改调 `line_has_top_pub_use`。
⇒ 三个出口共用一份判据，不再各自写一条正则（同一事实两处计算是项目已登记的高发缺陷类）。

### 3. `check-contract-compat.sh` 不改

它消费的是 `PUB_USE` 集合（路径），不接触源码文本 ⇒ 判据放宽对它透明。

## 已知边界（不声称穷尽）

1. **不做词法分析**：不识别字符串字面量与字符字面量。
   - 方向是**多要求**（fail-closed 一侧，可接受）：`// 说明; pub use y;` 这种「注释里写了分号后又有代码」
     会成为独立段而命中；`let s = "a; pub use b;";` 同理。
     代价 = 多要求一份契约说明，不是漏检。
   - 反向的假阳性（真声明被漏）在当前写法下不会发生：
     `let u = "http://x"; pub use y;` 会分成两段，第一段 `let u = "http:` 不命中、第二段 `pub use y` 命中
     （ADR-074 时期「遇 `//` 就截断整行」的写法**会漏**这一例，已实测并作为回归用例 ㉕ 钉住）。
2. **`#[cfg(...)]` 只在同一段内剥**：`#[cfg(a)]` 换行后再 `pub use x;` 本来就分两行，
   第二行行首 `pub use` 命中（无影响）。
3. **原始字符串 `r#"..."#` 里的 `;`** 会被当真分隔符 ⇒ 同边界 1，方向是多要求。
4. 仍只看 diff 行（ADR-074 边界 1 不变）：历史已存在、本次未改动的 `pub use` 不在判定内。

## 影响面（如实）

- **`contract_check=1` 触发频次**：不变（约 2/200 笔，ADR-074 的度量）。
  放宽后新增命中的写法在本仓 **0 处**，实测无新增触发。
- **自检**：`classify --self-test` 18 → **25 例**，新增 ⑲～㉕ 共 7 条锚点
  （⑲同行紧排命中 / ⑳只有 `use` 不命中 / ㉑带属性命中 / ㉒`pub(crate) use` 不命中 /
  ㉓注释不命中 / ㉔块注释续行不命中 / ㉕字符串含 `//` 后紧跟 `pub use` 仍命中）。
- **`--print-sensitive` 与清单常量未动**；`SENSITIVE_CONTRACT_LIST` 未动。
- **`scripts/**` 改动** ⇒ 触发 `negative` 全量回放（既有纪律）。
- 判定提取面审计表（`docs/agents/gate-judgment-audit.md`，本地未跟踪）需回写（`TC-G-1` 只在内部文档存在时生效）。

## 验证（非恒真）

- **反向对照**：把 `line_has_top_pub_use` 换回「行首 `grep -Eq '^[[:space:]]*pub use[[:space:]]'`」
  ⇒ 自检 **22 passed / 3 failed**（⑲、㉑、㉕ 转红）。恢复后 **25/0**。
- **⑳ / ㉒ / ㉓ / ㉔ 是反向锚点**：上述反向改造后它们仍 PASS ⇒ 放宽没有把不该命中的形态
  一并收进来（不是「把所有行都判成命中」的恒真断言）。
- **liveness 交叉核验**：`file_has_top_pub_use` 对 `crates/core/src/agent/run.rs`、
  `crates/runtime/src/run.rs` 返回命中（本仓现存两处真实 `pub use`），
  对 `crates/core/src/prompt/skills.rs` 返回不命中。

## 契约影响（L2）

本提交触及 `scripts/classify-change.sh`（治理类，不需说明）+ 本 ADR（`docs/design/decisions/**`）。
对外契约面**无变化**：无新公开项、无签名变更、无盘上格式变化、无协议改动、无新 i18n 键、无新错误变体。

## 未做 / 后续

- 不做「按 token/词法解析 Rust 源码」（见边界 1；当前形态的多判方向是安全侧）。
- 不改 `check-contract-compat.sh`（它消费路径集合，与文本判据解耦）。

## 后续（2026-12-23，0.12.3 评审 F-4 整改）

评审实测发现判据另有一处**漏判**：`pub` 与 `use` 之间只认恰好一个空格，
`pub  use x;`（两空格）与 `pub<TAB>use x;` 都 MISS（方向是漏检 ⇒ 真实公开面增删不进契约面）。
已改为「`pub` 后**至少一个**空白再 `use`」：

```sh
case "${seg}" in
pub[[:space:]]*)
  after_pub="$(printf '%s' "${seg#pub}" | sed 's/^[[:space:]]*//')"
  case "${after_pub}" in 'use' | 'use'[[:space:]]*) return 0 ;; esac ;;
esac
```

`pub(crate) use` / `pub(super) use` 段首是 `pub(` ⇒ `after_pub` 以 `(` 开头，仍不命中。
自检 25 → **28 例**（新增 ㉖ 两空格命中 / ㉗ TAB 命中 / ㉘ `pub   struct` 反向对照）。
**已反向验证非恒真**：换回旧判据后自检 `26 passed / 2 failed`（㉖㉗ 转红）。
