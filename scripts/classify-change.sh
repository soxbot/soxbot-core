#!/usr/bin/env bash
# shellcheck disable=SC2254
# ^ 文件级豁免 SC2254：不可逆面清单**刻意**使用未加引号的 glob 模式
#   （如 `crates/*/src/lib.rs`、`scripts/check-*.sh`）作为匹配语义的一部分；
#   引号化会使其退化为字面量比较（Issue #127 修的既有漏洞）。
#   匹配目标（${path}）始终加引号。口径与 `check-contract-compat.sh` 一致。
# ============================================================================
# classify-change.sh —— 变更分级判定器（Issue #70 · 双轨模型）
#
# 唯一真相源：**不可逆面清单**（见下 SENSITIVE_LIST 常量）。该清单**不得**在文档中
#   复制副本；文档只能引用 `--print-sensitive` 的输出（AC-2）。
#
# 职责（AC-1）：
#   ① 判定本次改动触及哪些**门禁**（受影响集合，机械选择，非"我认为不用跑"）；
#   ② 判定是否触及**不可逆面** ⇒ 是否需要契约兼容检查（AC-3 的前置）；
#   ③ 判定当前**轨道**：release（在 release/* 分支或 HEAD 有 tag）/ light（其余）。
#
# 输出（固定格式，供机械解析）：
#   CLASSIFY DECISION files=<N> track=<light|release> contract_check=<0|1> gates=<a,b,c|none>
#   AFFECTED <path> gates=<...> sensitive=<0|1>        （逐文件，便于复核）
#
# 退出码：0 = 判定完成（**注意：contract_check=1 不是失败**，它只表示"必须跑契约检查"）
#         2 = 前置不满足 / 参数非法（fail-closed）
#
# 与 release-gate.sh 的关系：本脚本只**判定**，不执行门禁；执行见 scripts/release-gate.sh。
#
# bash 兼容性：仅 bash 3.2 可用特性（macOS /bin/bash）；全量 `${VAR}` 书写（locale 门禁）。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

# ---------------------------------------------------------------- 不可逆面清单
# 单一真相源。改这里 = 改判定；文档不得复制。
# 形态约定（is_sensitive 的匹配语义，见下）：
#   · 以 `/` 结尾 ⇒ 前缀匹配该目录下任意深度
#   · 含 `*`     ⇒ shell glob 精确匹配
#   · 其余       ⇒ 精确路径匹配
#
# ★为什么清单分两段（契约类 / 治理类）——这是**消除了双份真源**之后的形态：
#   本清单原先只有一段，而 `check-contract-compat.sh` 为了区分「要不要同一提交内兼容说明」
#   又私抄了一份 5 条的契约类清单。两份清单各改各的 ⇒ 只改本文件时，classify 判
#   `contract_check=1`，而 check-contract 仍按旧清单判「未触及不可逆面 ⇒ 无事可做」并 PASS
#   ⇒ **契约门被静默跳过**（方向 fail-open）。故把「契约 / 治理」这条二分**内建在唯一真相源**：
#   `--print-sensitive` 仍输出合并清单（对既有消费者完全兼容），
#   `--print-contract-sensitive` 输出契约类子集，供 check-contract 派生，不再私抄。
#
# 诚实边界（2026-12 修订，取代"`crates/*/src/lib.rs` 即公共 API 近似"的旧断言）：
#   `crates/*/src/lib.rs` 只覆盖 crate 根的 pub 签名；`pub use` 重导出可以出现在**任何**
#   `mod.rs`（`pub mod` + `pub use` 组合即对外公开面），旧近似覆盖不到 ⇒ 曾实际漏检
#   （ADR-071/072 两批都是靠人工补 ADR 才没漏）。现补 `mod.rs` 两条模式。
#   **路径判据的边界**：`src/foo.rs` 里的 `pub use` 是公开面，但路径近似覆盖不到
#   （现存两处：`crates/core/src/agent/run.rs`、`crates/runtime/src/run.rs`）。
#   ADR-074 起由**内容判据**接管这一面（见下 `pub_use_paths_from_diff`）：
#   按 diff 判定「`pub use` 顶层声明被增删」的 crates 源码即契约面，
#   而不是把这两个高频变动路径塞进清单（实测那样会让 183/200 笔提交被要求写契约说明）。
#   内容判据的边界（不得读作已穷尽）：只看 diff 行 ⇒ 已存在但从未被 diff 过的历史
#   `pub use` 不在判定内（它们当年就该带 ADR）；注释掉的 `pub use` 不命中（前导 `//`/`*`）。
#   `pub(crate) use` / `pub(super) use` 不算对外公开面，故不命中。
#   ADR-075 起判据是**语句级**（`line_has_top_pub_use`）：同行紧排
#   `use foo::{a}; pub use bar;` 与带属性 `#[cfg(test)] pub use bar;` 也命中，
#   不再要求 `pub use` 在行首。已知边界见 ADR-075「边界」段。
SENSITIVE_CONTRACT_LIST='
proto/
crates/protocol/
crates/*/src/lib.rs
crates/*/src/mod.rs
crates/*/src/*/mod.rs
docs/schema/
Cargo.toml
'

# 治理类：由 standard / locale-robust / ci-check 门禁覆盖，**不要求**协议兼容说明
#   （协议兼容说明针对协议与数据契约，对治理面不适用——判据见 check-contract-compat.sh 文件头 L2）。
SENSITIVE_GOVERN_LIST='
docs/agents/
.pi/agents/
AGENTS.md
scripts/gate.sh
scripts/check-*.sh
scripts/classify-change.sh
scripts/release-gate.sh
scripts/standard-map.txt
scripts/sync-standard.sh
.github/workflows/
'

# 合并视图（`is_sensitive` 与 `--print-sensitive` 用；顺序 = 契约类在前，与拆分前逐行一致）。
SENSITIVE_LIST="${SENSITIVE_CONTRACT_LIST}${SENSITIVE_GOVERN_LIST}"

# 判定器认识的**轻轨门禁**子集（release 专属的 smoke/perf/e2e 由 release-gate.sh 负责）。
# `negative`（Issue #87 方案 C）：全量负例回放（scripts/negative-tests.sh），**不在轻轨集合内**
#   （业主 2026-12 裁定「收敛测试」）：该套件内部会跑两次 `gate.sh all`（全量 cargo test +
#   llvm-cov 插桩）与 `gate.sh unit` ⇒ 挂在轻轨上等于每次改脚本都要几小时。与 unit/coverage
#   同口径：**全量交专用测试机**（scripts/test-machine-loop.sh 已含 negative）与发布门
#   （release-gate.sh 第 4 步）。手工入口仍在（须干净树）：`bash scripts/negative-tests.sh`。
#   `negative` 仍留在 GATE_ORDER 里，以便手工/显式指定时输出顺序稳定。
# `i18n`（Epic #169 T2 / AC-5）：裸中文界面文案棘轮扫描（scripts/check-i18n-hardcoded.py），
#   仅 `crates/*` 变更触发（只有 crate 源码会出现界面文案）；**同样不进** GATES_ALL
#   （全量门禁计数维持 10 —— AGENTS.md §1「轻轨不新增门禁」，沿用 negative 先例）。
#   运行：`python3 scripts/check-i18n-hardcoded.py`（判定）+ `--self-test`（反假守卫，R3 必跑）。
# `capability-matrix`（Epic #202 #203）：双面能力注册表覆盖矩阵（scripts/check-capability-matrix.sh），
#   仅 `capabilities.rs` / `slash.rs` / 矩阵脚本自身变更触发；**不进** GATES_ALL（同上）。
#   运行：`bash scripts/check-capability-matrix.sh`（判定）+ `--self-negative`（负例自检，R3 必跑）。
# `check-lane-c`（#217 S6）：Lane C 硬拒门禁（scripts/check-lane-c.sh），仅 `crates/core/src/tools/*`
#   变更触发（审批核心面：blast_radius.rs / approval.rs / bash_assess.rs 均在此目录）；
#   **不进** GATES_ALL（全量门禁计数维持 11，同 i18n/negative/capability-matrix 先例）。
# 运行：`bash scripts/check-lane-c.sh`（判定）+ `--self-negative`（负例自检，R3 必跑）。
#   与 negative 同形态：**不是 gate.sh 子命令**，由本脚本选中后直接调脚本（TC-G-9 独立对照
#   要求 gate_criteria 分支数 == GATES_ALL 词数，条件触发门禁不得在 gate.sh 登记判据分支）。
# `doc-flags`（业主 2026-12）：文档履约门禁——已跟踪 `*.md` 里以 `soxbot <flag>` 形态
#   出现的长旗标必须被 `crates/cli/src/args.rs` 接受（拦「文档承诺了不存在的旗标」，
#   实测案例：`--from-pi` 已移除却仍写在产品文档里）。触发面 = 文档面 + 解析器面，
#   二者任一变更都可能让「文档 ↔ 解析器」失配。**不进** GATES_ALL（轻轨不新增门禁，
#   沿用 i18n/negative/capability-matrix/check-lane-c 先例，全量计数维持 11）。
#   运行：`bash scripts/check-doc-flags.sh` + `--self-negative`（负例自检，R3 必跑）。
# `scoped`（业主 2026-12）：**开发期局部测试**——只跑本次改动文件 / 模块对应的测试
#   （`scripts/test-scoped.sh`）。取代 `crates/*` 原先挂的 `unit coverage`（全量
#   `cargo test --workspace` + 全量 llvm-cov 插桩）——那是「改一行要跑几小时」的根源。
#   裁定：开发阶段只覆盖改动的文件与模块；**全量测试交由专用测试机 24 小时跑**，
#   发布门（`gate.sh all` / `release-gate.sh`）仍恢复全量 unit + coverage 硬阈值。
#   `scoped` **不进** GATES_ALL（同 i18n/negative 先例，全量计数维持 11）；它只由本脚本
#   对 `crates/*` 选中后直接调脚本（同 check-lane-c 形态：不得在 gate.sh 登记判据分支，
#   否则 TC-G-9 的「分支数 == GATES_ALL 词数」独立对照会红）。
#   运行：`bash scripts/test-scoped.sh`（rc=0 全绿；过滤串命中 0 测试时 fail-closed 回落整包）。
GATE_ORDER='scoped unit coverage conformance locale-robust standard ci-check i18n negative capability-matrix check-lane-c doc-flags'

PASSED=0
FAILED=0

ok() {
  printf '[PASS] %s\n' "${1}"
  PASSED=$((PASSED + 1))
}

bad() {
  printf '[FAIL] %s\n' "${1}"
  FAILED=$((FAILED + 1))
}

usage() {
  cat <<'USAGE'
用法: bash scripts/classify-change.sh [选项]

选项:
  --files "a b c"   直接指定改动文件列表（默认从 git 推导；self-test 用）
  --pub-use-files "a b c"
                    仅 `--files` 入口用：给出「diff 里增删了顶层 `pub use` 的 file」集合（内容判据，
                    ADR-074）。git 推导入口自动从 diff 算（含未跟踪新文件与纯改名），无需本参数。
  --base REF        比较基线（默认 main）
  --print-sensitive 打印不可逆面清单（单一真相源，契约类+治理类合并）后退出
  --print-contract-sensitive 只打印**契约类**不可逆面（需同一提交内兼容说明的那半）后退出；
                    check-contract-compat.sh 经此派生，不另私抄清单
  --sensitive-stdin 从 stdin 读文件列表（每行一个），输出整份列表的**合并敏感判定**：任一命中
                    不可逆面 ⇒ 1，全未命中 ⇒ 0；供 check-contract-compat.sh 的 --files 入口用同一判据
  --self-test       跑自检（用例数与断言项见输出 SUMMARY；逐例比对 contract_check 与 gates）后退出
  --help, -h        打印本帮助

输出:
  CLASSIFY DECISION files=<N> track=<light|release> contract_check=<0|1> gates=<a,b,c|none>
  AFFECTED <path> gates=<...> sensitive=<0|1>
  PUB_USE <path>    内容判据命中的文件（`crates/*/src/*.rs` 里增删了顶层 `pub use` 的那些）

退出码: 0 = 判定完成；2 = 前置不满足 / 参数非法
USAGE
}

# ---------------------------------------------------------------- 判定核心
# $1=换行或空格分隔的路径串 ⇒ 打印其中「crates 源码里的 .rs」子集（去重、排序）
#   内容判据的**作用面守卫**：无论入口（`--pub-use-files` 还是 git 推导）给了什么，
#   只有 crates 的 src 源码才会被判为契约面（`tests/`、`docs/` 一律不算）。
filter_crate_src_rs() {
  local s="${1}" f
  {
    # 入参既可能是空格分隔（--files 风格）也可能是换行分隔
    printf '%s\n' "${s}" | tr ' ' '\n'
  } | while IFS= read -r f; do
    [ -n "${f}" ] || continue
    is_crate_src_rs "${f}" || continue
    printf '%s\n' "${f}"
  done | sort -u
}

# $1=路径 ⇒ 0 表示「crate 源码里的 .rs」（内容判据的作用面）
#   `case` 的 `*` 跨 `/`，故 `crates/*/src/*.rs` 覆盖任意深度（含 `src/a/b/c.rs`）。
is_crate_src_rs() {
  case "${1}" in
  crates/*/src/*.rs) return 0 ;;
  esac
  return 1
}

# $1=一行源码正文（已去 diff 前缀）⇒ 0 表示这一行里出现「顶层 `pub use` 声明」。
#   ADR-075 起按**语句**判而不是只按行首判（旧判据漏 `use foo::{a}; pub use bar;` 这类同行紧排）：
#     · 先按 `;` 切成语句，每段去掉前导空白与属性 `#[...]`；
#     · 段首是 `//` 或 `*` ⇒ 该段在注释里（`// pub use x;`、块注释续行 `* pub use x;`），跳过；
#     · 段首是 `pub use` 且紧跟空白或段尾 ⇒ 命中；`pub(crate) use` / `pub(super) use` 不命中。
#   **不做字符串字面量识别**（已知边界，见 ADR-075）：
#     · 行内注释后紧跟的代码会被多判（`// x; pub use y;` 判命中）——方向是**多要求**
#       （要求写契约说明），不是漏检，故取这一侧；
#     · `pub use "x";` 这类字符串里的假声明不会出现（Rust 的 `use` 不接受字符串）。
line_has_top_pub_use() {
  local line="${1}" rest seg
  rest="${line}"
  while [ -n "${rest}" ]; do
    seg="${rest%%;*}"
    case "${rest}" in
    *';'*) rest="${rest#*;}" ;;
    *) rest="" ;;
    esac
    # 去前导空白，再反复去属性 `#[...]`（`#[cfg(test)] pub use x;` 这种同行写法）
    seg="$(printf '%s' "${seg}" | sed 's/^[[:space:]]*//')"
    while :; do
      case "${seg}" in
      '#['*']'*)
        seg="${seg#*']'}"
        seg="$(printf '%s' "${seg}" | sed 's/^[[:space:]]*//')"
        ;;
      *) break ;;
      esac
    done
    # 注释段：`//...` 与块注释续行 `*...`（含 `///`、`//!`）
    case "${seg}" in
    '//'* | '*'*) continue ;;
    esac
    # 段首 `pub` 后**至少一个**空白再 `use`（评审 F-4：`pub  use`（两空格）与
    #   `pub<TAB>use` 原先漏判 ⇒ 真实公开面增删不进契约面）。`pub(crate) use` /
    #   `pub(super) use` 段首是 `pub(` ⇒ 走后不匹配 `use`，仍不命中。
    case "${seg}" in
    pub[[:space:]]*)
      local after_pub
      after_pub="${seg#pub}"
      after_pub="$(printf '%s' "${after_pub}" | sed 's/^[[:space:]]*//')"
      case "${after_pub}" in
      'use' | 'use'[[:space:]]*) return 0 ;;
      esac
      ;;
    esac
  done
  return 1
}

# $1=文件路径 ⇒ 0 表示该文件里有顶层 `pub use`（逐行复用 `line_has_top_pub_use`，
#   与 diff 行判据同一份口径，不另写一套正则）。
file_has_top_pub_use() {
  local f="${1}" line
  [ -f "${f}" ] || return 1
  while IFS= read -r line || [ -n "${line}" ]; do
    if line_has_top_pub_use "${line}"; then
      return 0
    fi
  done <"${f}"
  return 1
}

# 内容判据（ADR-074）：`pub use` 重导出面。读 unified diff 文本，打印「增删了顶层
#   `pub use` 声明的 crate 源码路径」（每行一个，已去重）。
#   · 只认以 `+` / `-` 开头的行（diff 增删行），不认上下文行；
#   · 语句判定见 `line_has_top_pub_use`（行首、同行紧排、带属性三种写法都命中；
#     `// pub use`、`pub(crate) use` / `pub(super) use` 不命中）；
#   · 路径必须过 `is_crate_src_rs`（只判 crates 的 src 源码，不判 tests/ 与文档）。
pub_use_paths_from_diff() {
  local diff="${1}" cur=""
  local line path
  while IFS= read -r line; do
    case "${line}" in
    '+++ '*)
      # `+++ b/<path>`；`/dev/null` 表示删除文件（路径沿用前一个 `+++` 或 `---`）
      path="${line#+++ }"
      case "${path}" in
      /dev/null) ;; # 删除整个文件：路径保留为上一段的 b/ 值
      b/*) cur="${path#b/}" ;;
      *) cur="${path#* }" ;; # 无 a/ b/ 前缀（--no-index 形态）兜底
      esac
      ;;
    '--- '*)
      path="${line#--- }"
      case "${path}" in
      a/*) cur="${path#a/}" ;;
      esac
      ;;
    '+'* | '-'*)
      # 只认增删行；`+++`/`---` 已在上面分支处理过
      case "${line}" in
      '+++'* | '---'*) continue ;;
      esac
      local body="${line#?}"
      # 这一行是否含顶层 `pub use` 声明（语句级判据，ADR-075）
      if line_has_top_pub_use "${body}"; then
        if [ -n "${cur}" ] && is_crate_src_rs "${cur}"; then
          printf '%s\n' "${cur}"
        fi
      fi
      ;;
    esac
  done <<<"${diff}"
}

# 改名/移动（Q3(c)：内容不变也算契约面）。
#   `git diff -U0` 对「纯改名」（similarity 100%）**不输出任何 `+`/`-` 内容行**，
#   只输出 `diff --git` / `rename from` / `rename to` ⇒ 上一条内容判据看不见它。
#   这里补一路：`--name-status -M` 的 `R*` 行，若**目标文件**含行首 `pub use`，
#   则源路径与目标路径都算命中（公开面换了路径，两边都变）。
collect_pub_use_renames() {
  local base="${1}" st old new
  {
    git diff -M --name-status "${base}...HEAD" 2>/dev/null || true
    git diff -M --name-status HEAD 2>/dev/null || true
  } | while IFS=$'\t' read -r st old new; do
    case "${st}" in
    R* | C*)
      [ -n "${new}" ] || continue
      if file_has_top_pub_use "${new}"; then
        if is_crate_src_rs "${old}"; then printf '%s\n' "${old}"; fi
        if is_crate_src_rs "${new}"; then printf '%s\n' "${new}"; fi
      fi
      ;;
    esac
  done
}

# $1=base ref ⇒ 打印「本次改动里增删了 pub use 的 crate 源码路径」。
#   覆盖面：已提交改动（base...HEAD）+ 工作区改动（含暂存）+ 未跟踪新文件（整文件视为新增）
#   + 改名（纯改名无内容行，见 `collect_pub_use_renames`）。
collect_pub_use_paths() {
  local base="${1}" out="" f
  out="$(
    {
      git diff -U0 --no-color "${base}...HEAD" 2>/dev/null || true
      git diff -U0 --no-color HEAD 2>/dev/null || true
    } | pub_use_paths_from_diff "$(cat)"
  )"
  # 未跟踪的新文件：整个文件都是新增行 ⇒ 有行首 `pub use` 即命中
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    is_crate_src_rs "${f}" || continue
    if file_has_top_pub_use "${f}"; then
      out="${out}${out:+
}${f}"
    fi
  done <<<"$(git ls-files --others --exclude-standard 2>/dev/null | sed '/^$/d')"
  # 纯改名（内容不变）
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    out="${out}${out:+
}${f}"
  done <<<"$(collect_pub_use_renames "${base}")"
  printf '%s\n' "${out}" | sed '/^$/d' | sort -u
}

# $1=路径 ⇒ 0 表示命中不可逆面
is_sensitive() {
  local path="${1}" pat
  while IFS= read -r pat; do
    [ -n "${pat}" ] || continue
    case "${pat}" in
    */)
      # 前缀匹配：`proto/` ⇒ `proto/*`
      case "${path}" in "${pat}"*) return 0 ;; esac
      ;;
    *'*'*)
      # **pattern 不得加引号**：`case` 的 pattern 一旦引号化即退化为字面量比较，
      # `*` 失去通配语义 ⇒ 清单里所有含 `*` 的模式恒不命中（Issue #127 修的既有漏洞）。
      # 与 `check-contract-compat.sh::needs_note` 保持同一口径。
      case "${path}" in ${pat}) return 0 ;; esac
      ;;
    *)
      [ "${path}" = "${pat}" ] && return 0
      ;;
    esac
  done <<<"${SENSITIVE_LIST}"
  return 1
}

# $1=路径 ⇒ 该路径**自身**关联的门禁（空格分隔，可为空）
gates_for_path() {
  local path="${1}" acc=""
  case "${path}" in
  # 开发期（轻轨）：只跑改动的文件 / 模块的测试（`scoped`，见 GATE_ORDER 上方注释）。
  #   全量 unit + coverage 留给专用测试机与发布门（`gate.sh all` / `release-gate.sh`）。
  #   判据自身的实现脚本也挂（ADR-200）：改 `test-scoped.sh` 时不跑 `scoped`，
  #   等于改完没有任何验证（同 doc-flags 族 ADR-198/199）。
  crates/* | proto/* | tests/* | Cargo.toml | Cargo.lock | scripts/test-scoped.sh) acc="${acc} scoped" ;;
  esac
  # i18n（Epic #169 T2）：crate 源码变更即扫裸中文棘轮（proto/tests/Cargo.toml 不含界面文案）。
  #   判据自身的实现脚本也挂（ADR-199）：`check-i18n-hardcoded.py` 改动时不跑判据，
  #   等于改完没有任何验证（同 doc-flags 族 ADR-198、capability-matrix 先例）。
  case "${path}" in
  crates/* | scripts/check-i18n-hardcoded.py) acc="${acc} i18n" ;;
  esac
  case "${path}" in
  proto/* | crates/protocol/* | crates/protocol/tests/conformance/*) acc="${acc} conformance" ;;
  esac
  case "${path}" in
  # scripts/** 只挂 locale-robust（秒级）。**不再**挂 negative（业主 2026-12 裁定
  #   「收敛测试」）：negative-tests.sh 是**全量负例回放**，它内部会跑两次
  #   `gate.sh all`（全量 cargo test --workspace + llvm-cov 插桩）与 `gate.sh unit`
  #   ⇒ 改一行脚本就要几小时。与 unit/coverage 同口径：**全量交专用测试机**
  #   （`scripts/test-machine-loop.sh` 已含 negative）与发布门（`release-gate.sh` 第 4 步）。
  #   手工入口仍在：`bash scripts/negative-tests.sh`（须干净树）。
  scripts/*) acc="${acc} locale-robust" ;;
  *.sh) acc="${acc} locale-robust" ;;
  esac
  # standard 的判定脚本与映射表也挂（ADR-199）：改漂移检查/映射表时不跑 standard，
  #   等于「改了判据没有验证」（同 doc-flags 族 ADR-198）。
  case "${path}" in
  docs/agents/* | .pi/agents/* | AGENTS.md | scripts/check-standard-drift.sh | scripts/standard-map.txt | scripts/check-no-global-writes.sh)
    acc="${acc} standard"
    ;;
  esac
  case "${path}" in
  # capability-matrix（Epic #202 #203）：注册表/命令面/矩阵脚本任一变更 ⇒ 双面覆盖矩阵必跑。
  #   不进 GATES_ALL（#127 裁定「轻轨不新增门禁」，全量计数维持 10）；条件触发同 i18n/negative 先例。
  crates/core/src/capabilities.rs | crates/shell-tui/src/slash.rs | scripts/check-capability-matrix.sh)
    acc="${acc} capability-matrix"
    ;;  esac
  case "${path}" in
  # check-lane-c（#217 S6）：审批核心面（Lane C 判定 + 闸门）任一变更 ⇒ Lane C 门禁必跑。
  #   不进 GATES_ALL（同 capability-matrix 先例）；只盯 tools/ 目录 + 判据脚本自身（ADR-199）。
  crates/core/src/tools/* | scripts/check-lane-c.sh) acc="${acc} check-lane-c" ;;
  esac
  case "${path}" in
  # doc-flags（业主 2026-12）：文档履约面——文档里 `soxbot <flag>` 的承诺必须真存在。
  #   触发面 = 文档（*.md）+ 解析器（args.rs）任一边变更（二者失配才会红）；
  #   **proto/*** 也挂（ADR-176 第五判据：`Envelope.oneof body` 成员 ⇄
  #   `docs/schema/protocol/messages.md` 锚点双向对齐——只改 proto 不改 md 时
  #   正是该判据的失败面，不挂就等于判据漏掉一半触发面）。
  #   不进 GATES_ALL（同 i18n/capability-matrix 先例）。
  #   **scripts/sync-standard.sh** 也挂（ADR-195 第十判据：威胁矩阵语义锚 ⇄ 该脚本；
  #   只改脚本不改矩阵时正是该判据的失败面）。
  #   **crates/*/Cargo.toml + 根 Cargo.toml** 也挂（ADR-194 第九判据：外部依赖台账
  #   ⇄ crates/*/Cargo.toml 的 [dependencies]；加依赖不改台账时正是该判据的失败面）。
  #   **判据自身的实现脚本**也挂（ADR-198）：`check-doc-flags.sh`（十判据本体）、
  #   `check-protocol-docs.sh`（第五判据的判定体）、`check-threat-matrix.sh`（第十判据
  #   的判定体）——改判据本身时不跑判据，等于改完没有验证（同 capability-matrix 先例：
  #   它的触发面本来就含 `scripts/check-capability-matrix.sh`）。
  #   **scripts/* 全体**也挂（ADR-219 第十一判据）：该判据查「文档散文里承诺的
  #   `scripts/…`/`evals/…`/`bench/…` 路径是否**存在**」⇒ **删除/改名一个脚本**
  #   正是它的失败面（只删脚本不改 md 时，不挂就等于漏掉一半触发面）。
  *.md | crates/cli/src/args.rs | proto/* | scripts/sync-standard.sh | crates/*/Cargo.toml | Cargo.toml | scripts/check-doc-flags.sh | scripts/check-protocol-docs.sh | scripts/check-threat-matrix.sh | scripts/*) acc="${acc} doc-flags" ;;
  esac
  printf '%s' "${acc}" | tr -s ' ' | sed 's/^ //; s/ $//'
}

# $1=空格分隔的门禁串（无序、可重复）⇒ 按 GATE_ORDER 排序去重，逗号分隔
canonical_gates() {
  local raw="${1}" g out=""
  for g in ${GATE_ORDER}; do
    case " ${raw} " in
    *" ${g} "*) out="${out}${out:+,}${g}" ;;
    esac
  done
  printf '%s' "${out}"
}

# $1=路径（换行分隔的集合） ⇒ 0 表示该路径在内容判据命中集合内
in_pub_use_set() {
  local p="${1}" q
  while IFS= read -r q; do
    [ -n "${q}" ] || continue
    [ "${q}" = "${p}" ] && return 0
  done <<<"${PUB_USE_SET}"
  return 1
}

# $1=文件列表（换行分隔）⇒ 汇总
first_field_set() { # $1=文件列表 ⇒ ACC / SENS / NFILES
  local list="${1}" f g
  ACC=""
  SENS=0
  NFILES=0
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    NFILES=$((NFILES + 1))
    if is_sensitive "${f}"; then
      SENS=1
    fi
    # 内容判据（ADR-074）：`pub use` 重导出面。路径近似看不到它（清单不含
    #   `crates/*/src/**/*.rs`），故按 diff 内容判定；命中即契约面。
    if in_pub_use_set "${f}"; then
      SENS=1
    fi
    g="$(gates_for_path "${f}")"
    [ -n "${g}" ] || continue
    ACC="${ACC} ${g}"
  done <<<"${list}"
  ACC="$(printf '%s' "${ACC}" | tr -s ' ' | sed 's/^ //; s/ $//')"
}

collect_git_files() {
  local base="${1}"
  {
    git diff --name-only "${base}...HEAD" 2>/dev/null || true
    git diff --name-only HEAD 2>/dev/null || true
    git ls-files --others --exclude-standard 2>/dev/null || true
  } | sed '/^$/d' | sort -u
}

detect_track() {
  local br
  br="$(git rev-parse --abbrev-ref HEAD 2>/dev/null)" || br=""
  case "${br}" in
  release/*) printf 'release'; return 0 ;;
  esac
  if git describe --tags --exact-match HEAD >/dev/null 2>&1; then
    printf 'release'
    return 0
  fi
  printf 'light'
}

# ---------------------------------------------------------------- 参数
FILES_ARG=""
FILES_GIVEN=0
PUB_USE_ARG=""
PUB_USE_GIVEN=0
# 内容判据命中集合（ADR-074）：git 推导入口自动算，`--files` 入口由 `--pub-use-files` 给；
#   两者都不给时为空集（纯路径判，与旧行为一致）。declare -a 不可用（bash 3.2 无关联数组，
#   且 `set -u` 下未初始化变量会报 unbound）⇒ 先初始化为空串。
PUB_USE_SET=""
BASE_REF="main"
MODE="run"

while [ "$#" -gt 0 ]; do
  case "${1}" in
  --files)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --files 缺少参数\n' >&2
      exit 2
    fi
    FILES_ARG="${2}"
    FILES_GIVEN=1
    shift 2
    ;;
  --pub-use-files)
    # 内容判据的显式入口（ADR-074）：由调用方给出「diff 里增删了顶层 `pub use` 的文件」。
    #   git 推导入口不需要它（自己从 diff 算）；`--files` 入口**拿不到 diff 内容** ⇒ 无此参数时
    #   只能按路径判（与旧行为一致）。
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --pub-use-files 缺少参数\n' >&2
      exit 2
    fi
    PUB_USE_ARG="${2}"
    PUB_USE_GIVEN=1
    shift 2
    ;;
  --base)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --base 缺少参数\n' >&2
      exit 2
    fi
    BASE_REF="${2}"
    shift 2
    ;;
  --print-sensitive)
    MODE="print-sensitive"
    shift
    ;;
  --print-contract-sensitive)
    MODE="print-contract-sensitive"
    shift
    ;;
  --sensitive-stdin)
    MODE="sensitive-stdin"
    shift
    ;;
  --self-test)
    MODE="self-test"
    shift
    ;;
  --help | -h)
    usage
    exit 0
    ;;
  *)
    printf 'ERROR: 未知参数 %s（--help 查看用法）\n' "${1}" >&2
    exit 2
    ;;
  esac
done

if [ "${MODE}" = "print-sensitive" ]; then
  printf '%s\n' "${SENSITIVE_LIST}" | sed '/^$/d'
  exit 0
fi

if [ "${MODE}" = "print-contract-sensitive" ]; then
  printf '%s\n' "${SENSITIVE_CONTRACT_LIST}" | sed '/^$/d'
  exit 0
fi

if [ "${MODE}" = "sensitive-stdin" ]; then
  # 与 decide 的 contract_check 同判据（is_sensitive = 契约类 + 治理类合并），
  # 使 --files 与 git 推导两条入口对同一文件列表给出同一答案。
  hit=0
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    if is_sensitive "${f}"; then
      hit=1
      break
    fi
  done
  printf '%s\n' "${hit}"
  exit 0
fi

# ---------------------------------------------------------------- 决策
# $1=文件列表 ⇒ 打印 DECISION + AFFECTED
decide() {
  local list="${1}" track decision gates_raw

  first_field_set "${list}"
  gates_raw="${ACC}"

  if [ "${NFILES}" -eq 0 ]; then
    decision="none"
  else
    gates_raw="${gates_raw} ci-check"
    decision="$(canonical_gates "${gates_raw}")"
  fi

  if [ "${FILES_GIVEN}" -eq 1 ]; then
    track="light"
  else
    track="$(detect_track)"
  fi

  printf 'CLASSIFY DECISION files=%s track=%s contract_check=%s gates=%s\n' \
    "${NFILES}" "${track}" "${SENS}" "${decision}"

  local f
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    printf 'AFFECTED %s gates=%s sensitive=%s\n' \
      "${f}" "$(canonical_gates "$(gates_for_path "${f}")")" "$(( is_sensitive "${f}" || in_pub_use_set "${f}" ) && printf '1' || printf '0')"
  done <<<"${list}"
  # 内容判据命中面（ADR-074）：调用方（check-contract-compat.sh）需要它来判断
  #   「这个改动要不要同一提交内兼容说明」——路径清单里没有这些文件。
  local p
  while IFS= read -r p; do
    [ -n "${p}" ] || continue
    printf 'PUB_USE %s\n' "${p}"
  done <<<"${PUB_USE_SET}"
}

if [ "${MODE}" = "run" ]; then
  cd "${ROOT_DIR}" || exit 2
  if [ "${FILES_GIVEN}" -eq 1 ]; then
    LIST="$(printf '%s\n' "${FILES_ARG}" | tr ' ' '\n' | sed '/^$/d')"
    # `--files` 入口拿不到 diff 内容 ⇒ 只有显式 `--pub-use-files` 才启用内容判据
    #   （self-test 与 check-contract 的 --files 入口走这条；不给就退化成纯路径判，与旧行为一致）。
    if [ "${PUB_USE_GIVEN}" -eq 1 ]; then
      PUB_USE_SET="$(filter_crate_src_rs "${PUB_USE_ARG}")"
    else
      PUB_USE_SET=""
    fi
  else
    if ! git rev-parse --git-dir >/dev/null 2>&1; then
      printf 'ERROR: 不在 git 仓库内，且未给 --files → fail-closed\n' >&2
      exit 2
    fi
    if ! git rev-parse --verify --quiet "${BASE_REF}" >/dev/null; then
      printf 'ERROR: 基线 %s 不存在 → fail-closed（可用 --base 指定）\n' "${BASE_REF}" >&2
      exit 2
    fi
    LIST="$(collect_git_files "${BASE_REF}")"
    PUB_USE_SET="$(filter_crate_src_rs "$(collect_pub_use_paths "${BASE_REF}")")"
  fi
  decide "${LIST}"
  # 自身改动 ⇒ 先跑自检（ADR-203）：改判定器而不跑它的自检，等于改完没有验证
  #   （同 ADR-200 的 test-scoped.sh 形态）。0.7s，可 `GATE_SELF_TEST=0` 关。
  if [ "${GATE_SELF_TEST:-1}" = "1" ] \
    && printf '%s\n' "${LIST}" | grep -qx 'scripts/classify-change.sh'; then
    bash "${ROOT_DIR}/scripts/classify-change.sh" --self-test >&2 || exit 1
  fi
  exit 0
fi

# ---------------------------------------------------------------- self-test（AC-1）
# 逐例比对 contract_check 与 gates；用例数与断言数以输出 SUMMARY 为准（旧文案曾写死「七例」「九例」，
#   增例后失准 ⇒ 现改为在 SUMMARY 里只报实测 passed/failed，文案不再声称具体例数）。
assert_case() { # $1=例名 $2=文件列表 $3=期望 contract_check $4=期望 gates $5=期望 files [$6=pub-use 命中文件列表]
  local name="${1}" list="${2}" want_cc="${3}" want_gates="${4}" want_files="${5}" pu="${6:-}"
  local out cc gates files
  FILES_ARG="${list}"
  FILES_GIVEN=1
  # 内容判据（ADR-074）：不给第 6 参 ⇒ 空集（纯路径判）。
  if [ -n "${pu}" ]; then
    PUB_USE_ARG="${pu}"
    PUB_USE_GIVEN=1
    PUB_USE_SET="$(filter_crate_src_rs "${pu}")"
  else
    PUB_USE_ARG=""
    PUB_USE_GIVEN=0
    PUB_USE_SET=""
  fi
  out="$(decide "${list}" 2>&1)"
  printf 'INFO  %s → %s\n' "${name}" "${out}" | sed -n '1,3p'
  files="$(printf '%s\n' "${out}" | sed -n 's/^CLASSIFY DECISION files=\([0-9]*\).*/\1/p')"
  cc="$(printf '%s\n' "${out}" | sed -n 's/.*contract_check=\([01]\).*/\1/p')"
  gates="$(printf '%s\n' "${out}" | sed -n 's/^CLASSIFY DECISION .* gates=\(.*\)$/\1/p')"
  if [ "${files}" = "${want_files}" ] && [ "${cc}" = "${want_cc}" ] && [ "${gates}" = "${want_gates}" ]; then
    ok "${name}: files=${files} contract_check=${cc} gates=${gates}"
  else
    bad "${name}: 实得 files=${files} contract_check=${cc} gates=${gates}；期望 files=${want_files} contract_check=${want_cc} gates=${want_gates}"
  fi
}

printf 'INFO  self-test：逐例逐项比对\n'
assert_case '①清单内（proto）' 'proto/soxbot/v1/common.proto' '1' 'scoped,conformance,ci-check,doc-flags' '1'
assert_case '②清单外（crate 源码）' 'crates/core/src/foo.rs' '0' 'scoped,ci-check,i18n' '1'
assert_case '③纯文档' 'docs/design/README.md' '0' 'ci-check,doc-flags' '1'
assert_case '④无改动' '' '0' 'none' '0'
assert_case '⑤scripts 面（#89）' 'scripts/foo.sh' '0' 'locale-robust,ci-check,doc-flags' '1'
# ⑥⑦：**含 `*` 的敏感面模式**（Issue #127）——引号化 pattern 会使这两例全灭。
assert_case '⑥清单内（glob 路径 crates/*/src/lib.rs）' 'crates/cli/src/lib.rs' '1' 'scoped,ci-check,i18n' '1'
assert_case '⑦清单内（glob 路径 scripts/check-*.sh）' 'scripts/check-foo.sh' '1' 'locale-robust,ci-check,doc-flags' '1'
# ⑧⑨：check-lane-c 条件触发（#217 S6 / TC-LCC-6-1~6-2）——审批核心面选中，其他目录不扩大。
assert_case '⑧审批核心面（tools/）选中 check-lane-c' 'crates/core/src/tools/approval.rs' '0' 'scoped,ci-check,i18n,check-lane-c' '1'
assert_case '⑨非审批面（agent/）不选 check-lane-c' 'crates/core/src/agent/run.rs' '0' 'scoped,ci-check,i18n' '1'
# ⑩⑪：doc-flags 条件触发（业主 2026-12）——文档面与解析器面各选中一次，
#      crate 源码（不碰文档/解析器）必须**不**选中（触发面不扩大）。
assert_case '⑩解析器面（args.rs）选中 doc-flags' 'crates/cli/src/args.rs' '0' 'scoped,ci-check,i18n,doc-flags' '1'
assert_case '⑪非文档/解析器面不选 doc-flags' 'crates/core/src/agent/supervisor.rs' '0' 'scoped,ci-check,i18n' '1'
assert_case '⑪b sync-standard.sh 选中 doc-flags（ADR-195 第十判据）' 'scripts/sync-standard.sh' '1' 'locale-robust,ci-check,doc-flags' '1'
assert_case '⑪c crates/*/Cargo.toml 选中 doc-flags（ADR-194 第九判据）' 'crates/core/Cargo.toml' '0' 'scoped,ci-check,i18n,doc-flags' '1'
assert_case '⑪d doc-flags 判据实现脚本选中 doc-flags（ADR-198）' 'scripts/check-doc-flags.sh' '1' 'locale-robust,ci-check,doc-flags' '1'
assert_case '⑪e 协议/威胁矩阵判据体选中 doc-flags（ADR-198）' 'scripts/check-protocol-docs.sh' '1' 'locale-robust,ci-check,doc-flags' '1'
# ⑪f～⑪h：其余条件门禁的「判据实现脚本」也必须在各自触发面内（ADR-199）——
#   否则改判据自身时不跑判据，改完没有任何验证（同 doc-flags 族 ADR-198）。
assert_case '⑪f i18n 判据脚本选中 i18n（ADR-199）' 'scripts/check-i18n-hardcoded.py' '0' 'locale-robust,ci-check,i18n,doc-flags' '1'
assert_case '⑪g standard 漂移检查脚本选中 standard（ADR-199）' 'scripts/check-standard-drift.sh' '1' 'locale-robust,standard,ci-check,doc-flags' '1'
assert_case '⑪h check-lane-c 判据脚本选中 check-lane-c（ADR-199）' 'scripts/check-lane-c.sh' '1' 'locale-robust,ci-check,check-lane-c,doc-flags' '1'
# ⑪i：`scoped` 判据自身的实现脚本（ADR-200）——改它时不跑 scoped 等于无验证。
assert_case '⑪i scoped 判据脚本选中 scoped（ADR-200）' 'scripts/test-scoped.sh' '0' 'scoped,locale-robust,ci-check,doc-flags' '1'
# ⑪j：**scripts/* 全体**挂 doc-flags（ADR-219 第十一判据）——该判据查「文档散文里承诺的
#   scripts/…/evals/…/bench/… 路径是否存在」⇒ **删除/改名一个脚本**正是它的失败面。
assert_case '⑪j 任意 scripts 脚本挂 doc-flags（ADR-219）' 'scripts/check-eval-thresholds.sh' '1' 'locale-robust,ci-check,doc-flags' '1'
# ⑫～⑭：`pub use` 重导出面（ADR-073）——子目录 `mod.rs` / 顶层 `src/mod.rs` 都算公开面；
#   普通 `src/foo.rs` 不算（与 `lib.rs` 同一模式族的既有边界；`foo.rs` 内的 `pub use` 仍漏，见 ADR-073）。
assert_case '⑫子目录 mod.rs 判契约面' 'crates/core/src/prompt/mod.rs' '1' 'scoped,ci-check,i18n' '1'
assert_case '⑬顶层 src/mod.rs 判契约面' 'crates/core/src/mod.rs' '1' 'scoped,ci-check,i18n' '1'
assert_case '⑭非 mod.rs 不判契约面' 'crates/core/src/prompt/skills.rs' '0' 'scoped,ci-check,i18n' '1'

# ⑮～⑱：`pub use` 重导出面的**内容判据**（ADR-074）——`src/foo.rs` 这类普通路径不在清单里，
#   由「diff 里增删了顶层 `pub use`」判定。第 6 参就是给 `--files` 入口喂的命中集合；
#   ⑯ 是反向对照（同一文件、空集合 ⇒ 不判契约面，证明 ⑮ 的红来自内容判据而非别的判据）。
assert_case '⑮普通 src/foo.rs + pub use 命中 ⇒ 契约面' 'crates/core/src/foo.rs' '1' 'scoped,ci-check,i18n' '1' 'crates/core/src/foo.rs'
assert_case '⑯反向对照：同文件无 pub use 命中 ⇒ 非契约面' 'crates/core/src/foo.rs' '0' 'scoped,ci-check,i18n' '1'
assert_case '⑰tests/ 里的 pub use 不算公开面' 'crates/core/tests/t.rs' '0' 'scoped,ci-check,i18n' '1' 'crates/core/tests/t.rs'
assert_case '⑱文档里的 pub use 不算公开面' 'docs/x.md' '0' 'ci-check,doc-flags' '1' 'docs/x.md'

# ⑲～㉕：`pub use` 重导出面的**语句级判据**（ADR-075）——直接喂合成的 unified diff 文本给
#   `pub_use_paths_from_diff`，断言它给的路径集合。锚点：`pub use` 不再要求行首。
#   ⑲ 同行紧排命中（这是本轮修的这个边界）；⑳ 只有 `use` 不命中（反向对照）；
#   ㉑ 带属性命中；㉒ `pub(crate) use` 不命中；㉓ 注释不命中；㉔ 块注释续行不命中；
#   ㉕ 字符串字面量里含 `//` 不再让后面的真声明漏掉（旧「遇 `//` 截断」写法会漏）。
assert_diff_case() { # $1=例名 $2=diff 文本 $3=期望命中路径（空格分隔，可为空）
  local name="${1}" diff="${2}" want="${3}" got
  got="$(printf '%s\n' "${diff}" | pub_use_paths_from_diff "$(cat)" | sort -u | tr '\n' ' ' | sed 's/ $//')"
  if [ "${got}" = "${want}" ]; then
    ok "${name}: 命中集合=[${got}]"
  else
    bad "${name}: 实得=[${got}] 期望=[${want}]"
  fi
}
D_HEAD='diff --git a/crates/core/src/foo.rs b/crates/core/src/foo.rs
--- a/crates/core/src/foo.rs
+++ b/crates/core/src/foo.rs
@@ -1,1 +1,2 @@
'
assert_diff_case '⑲同行紧排（use ...; pub use ...;）命中' "${D_HEAD}+use foo::{a}; pub use bar;" 'crates/core/src/foo.rs'
assert_diff_case '⑳反向对照：只有 use 无 pub use 不命中' "${D_HEAD}+use foo::{a};" ''
assert_diff_case '㉑带属性 `#[cfg(test)] pub use` 命中' "${D_HEAD}+    #[cfg(test)] pub use bar;" 'crates/core/src/foo.rs'
assert_diff_case '㉒pub(crate) use 不命中' "${D_HEAD}+pub(crate) use bar;" ''
assert_diff_case '㉓注释 `// pub use` 不命中' "${D_HEAD}+// pub use bar;" ''
assert_diff_case '㉔块注释续行 ` * pub use` 不命中' "${D_HEAD}+ * pub use bar;" ''
assert_diff_case '㉕字符串含 // 后紧跟 pub use 仍命中' "${D_HEAD}+let u = \"http://x\"; pub use y;" 'crates/core/src/foo.rs'
# ㉖～㉘：`pub` 与 `use` 之间的**空白形态**（评审 F-4：原先只认恰好一个空格 ⇒ 两空格与
#   TAB 漏判）。㉖ 两空格、㉗ TAB 命中；㉘ `pub   struct` 反向对照（不是 `use` ⇒ 不命中）。
assert_diff_case '㉖pub 与 use 间两个空格仍命中' "${D_HEAD}+pub  use bar;" 'crates/core/src/foo.rs'
assert_diff_case '㉗pub 与 use 间 TAB 仍命中' "$(printf '%s+pub	use bar;' "${D_HEAD}")" 'crates/core/src/foo.rs'
assert_diff_case '㉘反向对照：pub   struct 不命中' "${D_HEAD}+pub   struct X;" ''

if [ "${FAILED}" -eq 0 ]; then
  printf 'CLASSIFY SELF-TEST SUMMARY  passed=%s failed=%s\n' "${PASSED}" "${FAILED}"
  exit 0
fi
printf 'CLASSIFY SELF-TEST SUMMARY  passed=%s failed=%s\n' "${PASSED}" "${FAILED}"
exit 1
