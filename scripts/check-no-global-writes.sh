#!/usr/bin/env bash
# ============================================================================
# check-no-global-writes.sh —— 「不写全局标准目录」**静态守卫**（Issue #57 / AC-3）。
#
# 背景：`~/.pi/agent`（可用 PI_AGENT_DIR 覆盖）是**所有项目共用**的全局标准副本。
#   2026-09-15 的 #54 事故：评审官在临时 worktree 内做注入实验时**丢失 PI_AGENT_DIR**
#   ⇒ 误写真实全局目录。`scripts/sync-standard.sh` 已有**运行时**守卫
#   （危险上下文 fail-closed，见 docs/agents/templates/standard-sync.md §3.1）；本脚本是
#   **静态**补强：在门禁里**只读**扫描源码，看还有没有「绕过隔离、直接写死全局目录
#   字面量」的写法，并防止「运行时守卫/ 隔离条款被静默删除」。
#
# 判据（全部只读；**不写任何文件**，无临时文件）：
#   [判据 1] 扫描面 `${ROOT}/scripts/**/*.sh` 中，某**行**同时满足
#             ① 含**全局目录字面量** L（见下）
#             ② 含**写向量** W（见下）
#             ③ **不含** `PI_AGENT_DIR`（= 该行没有隔离意识）
#            ⇒ 违规，逐条打印 `文件:行号: 原因`（= **直接命中**）。
#   [判据 1b]（Issue #60）**同文件间接命中**：同一文件内**先赋值携带 L、再在写向量位置
#             引用该变量**（两遍线性扫描 + 声明式文法 + any-kill；规则见下方「判据 1b」
#             注释块）⇒ 违规，报文标注**经变量 N 间接**并给 `文件:行号`（与直接命中可区分）。
#     L（精确定义，ERE；按**子串**匹配、不要求词边界）：
#         `\$HOME/\.pi/agent` | `~/\.pi/agent` | `/Users/[^/]*/\.pi/agent`
#         ⇒ `$HOME/.pi/agents/...` 亦命中（`.pi/agents` 同属全局目录面）；
#         ⇒ 注意 `scripts/standard-map.txt` 里的 `.pi/agents/...` 是**映射条目**、
#            不是脚本，**不在扫描面内**（扫描面只有 `*.sh`）。
#     W（精确定义，ERE；**逐项**排除误判；W = `W_REDIR_ERE` | `W_WORD_ERE`，避免两份真源）：
#         · 重定向 `>` / `>>`：`(^|[^-!=<])>>?([^=]|$)`
#           —— 前一字符为 `-`/`!`/`=`/`<` 时**不认**（避开 `if [ "${A}" != "${B}" ]`
#              / `[[ a < b ]]` / `=>` / `->` 之类非写入写法）；
#           —— 后随 `=` 时**不认**（避开 `>=`）。
#           —— 说明（S6 F-3 后已更新）：`2>/dev/null`、`>&[0-9]` 这类 **fd 重定向在 W 过滤前被剥离**
#              （它们不是"写全局目录"）；而 `cp x ~/.pi/agent/ 2>/dev/null` 仍因 `cp` 命中 W ⇒ 不削弱判据。
#         · 命令词（**要求词边界**，避免 `scp`/`mvn`/`reinstall`/`rm-xxx` 误伤）：
#           `(^|[^A-Za-z0-9_.-])(tee|cp|mv|rm|mkdir|install)([^A-Za-z0-9_-]|$)`
#     **判据 1 是文本级**：间接写法（先赋值给变量、再拼接后写入）可能**漏检**
#     —— 基线 0 违规成立，但**不能证明**"不存在任何写全局目录的路径"（静态判据固有边界）。
#     判据 1b 正是为**同文件**的「赋值 + 写向量」两行写法补的判定（Issue #60）。
#
#   ★★ 判据 1 / 1b **共同不覆盖**的形态（**明确排除**；本清单**未穷尽**，不得读作"已穷尽"）：
#     1. `for NAME in …`（循环变量不是赋值形态）
#     2. `read NAME`（读入不是赋值形态）
#     3. **命令替换 / 子 shell 内赋值**（`D="$(…)"`、`(D="$HOME/.pi/agent")`）
#     4. **前缀拆分**（`X="$HOME"; D="$X/.pi/agent"` —— 每一行都**不含完整的 L**）
#     5. **函数参数传递**（`f "$D"` → 函数体 `> "$1/f"`）
#     6. `eval` / **动态构造**（`n=pi; D="$HOME/.$n/agent"`）
#     7. **heredoc**（`cat > "$D/f" <<'EOF'` 之外的动态目标、heredoc 内动态拼接）
#     8. **跨文件传递**（A.sh 赋值 → B.sh 写入）
#     ⇒ 基线 `violations=0` 只说明**本判据面内**无命中，**不证明**"不存在任何写全局目录的路径"。
#   [判据 2] `scripts/sync-standard.sh` 必须**同时**含 `危险上下文`、
#            `SYNC_ALLOW_GLOBAL_WRITE`、`--allow-global-write`
#            ⇒ 缺任一即违规（防**静默删除**运行时守卫）。
#   [判据 3] `docs/agents/templates/standard-sync.md` 必须含 `隔离`、`worktree`、`PI_AGENT_DIR`
#            各 ≥1 ⇒ 缺任一即违规（防**文档条款退化**）。
#
# 退出码（**三者不得混同**；fail-closed 优先于违规：两者同时存在 → 2）：
#   0 = 无违规；1 = **检出违规**；2 = **自身错误（fail-closed）**
#   （扫描面缺失/为空/不可读、判据 2/3 的**目标文件**缺失或不可读、`grep` 自身失败、
#     非法参数、"扫描面未含本脚本"等契约不成立……）。
#   任何**非 `--help`** 的退出路径都会打印机器可读汇总行（fail-closed 也打印，rc=2）：
#       `NO-GLOBAL-WRITES SUMMARY violations=N checked=M rc=K`
#   `checked=M` = **实际逐行扫描**的 `*.sh` 数 = 扫描面文件数 − 自身排除数（恰为 1）。
#   判据 2/3 属**全文件级**：违规行的行号记 `0`；命中时记**首现行号**。
#
# ★自指陷阱（**只排除自身这一个路径**）：本脚本位于 `scripts/` 内、且源码里**必然**
#   出现 L 与 W 的字面量 ⇒ 会自我误报。故**仅**把「规范化为绝对路径后 == 本脚本自身
#   路径」的**这一个**文件排除，并在输出里**显式打印该排除事实**；**不做**任何宽口径
#   排除（例如"排除所有 `check-*.sh`"），否则守卫可被绕过。契约：自身排除数必须**恰为 1**
#   （≠1 ⇒ fail-closed rc=2）。
#
# 前置：需要**整树副本**完整（ROOT = 本脚本所在目录的上一级，须同时存在
#   `scripts/` 与 `docs/agents/templates/standard-sync.md`）；只复制 `scripts/` 会因判据 3 目标
#   缺失而 fail-closed（rc=2，**不是** 1）——这是**有意**的严格性。
#
# 纯本地：不调用 gh、不联网。bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -euo pipefail

SELF_DIR="$(cd -P "$(dirname "${BASH_SOURCE[0]}")" >/dev/null && pwd)"
ROOT="$(cd -P "${SELF_DIR}/.." >/dev/null && pwd)"
SELF="${SELF_DIR}/$(basename "${BASH_SOURCE[0]}")"
SCAN_DIR="${ROOT}/scripts"
SYNC_FILE="${ROOT}/scripts/sync-standard.sh"
DOC_FILE="${ROOT}/docs/agents/templates/standard-sync.md"

# 判据 1 的字面量集合 L 与写向量集合 W（**仅在 grep 求值时**用 LC_ALL=C；不导出）
# shellcheck disable=SC2016  # 单引号内的 `\$HOME` 是**字面量**（grep -E 匹配源码文本，不得展开）
L_ERE='\$HOME/\.pi/agent|~/\.pi/agent|/Users/[^/]*/\.pi/agent'
# W 的**命令词**部分：`W_WORD_ERE`（判据 1）与 `W_ARG_ERE`（判据 1b 的「W 词**实参区间**」，
# 区间止于 `;`/`&&`/`||`/`|`）均由 `W_WORD_NAMES` 派生 ⇒ **单一真源**；W 词名清单亦见本行上方。
# W 词**名**（单一真源；`W_WORD_ERE` 与 `W_ARG_ERE` 均由它派生，避免两份真源）
W_WORD_NAMES='tee|cp|mv|rm|mkdir|install'
W_WORD_ERE='(^|[^A-Za-z0-9_.-])('"${W_WORD_NAMES}"')([^A-Za-z0-9_-]|$)'
# W 词的**实参区间**（判据 1b 用）：命令名之后到 `;` / `&&` / `||` / `|` 之间的部分
W_ARG_ERE='(^|[^A-Za-z0-9_.-])('"${W_WORD_NAMES}"')([[:space:]]+[^;&|]*)'
W_ERE='(^|[^-!=<])>>?([^=]|$)|'"${W_WORD_ERE}"

VIOLATIONS=0
CHECKED=0
SELF_EXCLUDED=0
ERR=0

usage() {
  cat <<'USAGE'
用法: bash scripts/check-no-global-writes.sh [选项]

选项:
  --help, -h   打印本帮助（**不执行扫描**，rc=0）
  （无其他选项；无法识别的参数 ⇒ rc=2 自身错误）

判据:
  1  扫描面 <ROOT>/scripts/**/*.sh 中，某行同含「全局目录字面量 L」与「写向量 W」
     且**不含** PI_AGENT_DIR ⇒ 违规，打印 `文件:行号: 原因`（**直接命中**）
     L = $HOME/.pi/agent | ~/.pi/agent | /Users/*/.pi/agent
     W = `>`/`>>`（前一字符为 -/!/=/< 或后随 = 时不认）、tee、cp、mv、rm、mkdir、install
         （命令词要求词边界，避免 scp/mvn/reinstall 误伤）
  1b 同文件**间接命中**（Issue #60）：先赋值携带 L、再在写向量位置引用该变量
     （两遍线性扫描：文法 `NAME=<值含 L>` / `export|local|readonly|declare [-a] NAME=<值含 L>`
      / **多跳**引用已携带变量；**any-kill**）⇒ 违规，报文标注「经变量 N 间接」
     **不覆盖**（清单未穷尽）：for/read、命令替换/子 shell 内赋值、前缀拆分、函数参数传递、
     eval/动态构造、heredoc、跨文件传递
  2  scripts/sync-standard.sh 必须同时含 危险上下文 / SYNC_ALLOW_GLOBAL_WRITE / --allow-global-write
  3  docs/agents/templates/standard-sync.md 必须含 隔离 / worktree / PI_AGENT_DIR（各 >= 1）

退出码:
  0 = 无违规；1 = 检出违规；2 = 自身错误（fail-closed）——**不得混同**
  汇总行（所有非 --help 路径均打印）:
    NO-GLOBAL-WRITES SUMMARY violations=N checked=M rc=K
  自身排除: 仅排除「规范化为绝对路径后 == 本脚本」的这一个文件，且输出中显式说明。
USAGE
}

fail_closed() {
  printf 'ERROR: %s\n' "${1}" >&2
  ERR=$((ERR + 1))
}

summary_and_exit() { # $1=violations $2=checked $3=rc
  printf 'NO-GLOBAL-WRITES SUMMARY violations=%s checked=%s rc=%s\n' "${1}" "${2}" "${3}"
  exit "${3}"
}

# ============================================================================
# 判据 1b（Issue #60）：**同文件间接写法** —— 两遍线性扫描 + 声明式文法 + any-kill
#
#   第 1 遍（收集「携带 L 的变量名」集合 C；逐行线性）：**仅**下列赋值形态使 NAME 进入 C：
#     ① 裸赋值 `NAME=<值含 L>`
#     ② 前缀声明 `export|local|readonly|declare [-a] NAME=<值含 L>`
#     ③ **多跳**：RHS 引用**已在 C 内**的变量（`"$A"` / `${A}`）⇒ NAME 亦进入 C
#   其余一切对 NAME 的赋值 ⇒ 视为 **kill**（any-kill）：NAME 从 C 移除。
#     ★Issue #65：kill 与 add 是**序贯事件**，按**行序**取该名字**最后一个事件**判定。
#       故 `local D`（kill）之后的 `D="$HOME/.pi/agent"`（add）**会把 D 加回** C，
#       其后的 `mkdir -p "$D/zz"` **必须被检出**（旧版「kill 名单收集结束后对全文件再减一次」
#       的**与序无关**实现漏检了它 —— 真实全局写被静默放过）。
#     ★判定段改为逐**写行**查询 membership（`carry_in_set_at <名字> <行号>`），
#       **不再**用「最终集合」扫全文件 ⇒ 既修漏检，又**不**把
#       「重赋值后安全写」「同名跨函数碰撞」重新判红（S2 F-1 的结论**保持**）。
#     · `unset NAME` **不视为赋值**（不影响 C）；
#     · **不区分作用域**：函数内 `local NAME=` 亦 kill **全文件**的该名字（同名跨作用域不区分）；
#     · 一行内**多个**赋值（`export A=1 B="$HOME/.pi/agent"`）⇒ 形态**不认识** ⇒
#       **既不加入也不 kill**（保守跳过）；
#     · 赋值行含 `PI_AGENT_DIR`（**隔离意识**，**沿用判据 1 的条件 ③**）⇒ **不加入**集合，
#       并按**保守 kill** 处理（= 「隔离化重绑定」：该名字在本文件内不再视为携带 L）。
#       ★ 代价（如实声明）：`D="${PI_AGENT_DIR:-$HOME/.pi/agent}"; > "$D/f"` 这类**隔离化**写法
#         **不**判违规（本仓 `sync-standard.sh` / `run-epic7-acs.sh` 即此形态）；不这样排除
#         ⇒ 本仓基线立刻变红（假红，与 AC-3 冲突），且它们已有**运行时**守卫兜底。
#     · 只认**行首**（可含前导空白）赋值 ⇒ `if …; then D=…` 之类**不作赋值**。
#     · ★#64 TX-1（F-1，变体 **(G)**）：**裸声明**（无 `=`）除**行首**规则外，额外识别一条
#       **极窄**形态：**紧邻 `{` 之后**的裸声明（`f() { local D; … }`）
#       —— `(^|[^A-Za-z0-9_])\{[[:space:]]*(local|declare|export|readonly)([[:space:]]+-[aA])?[[:space:]]+NAME`
#       ⇒ any-kill（同 #60 的 R-3 语义，此处仅**扩大识别面**）。
#       ★**不做通用语句切分**（**不**按 `;` / `&&` / `||` / `}` 切段）⇒ **不存在“假段”**。
#
#   ★★ 行内内联裸声明的识别面与**已知陷阱枚举**（#64 TX-1；变体 **(G)**）
#     **本判据不做通用语句切分**（**不**按 `;` / `&&` / `||` / `}` 切段）——只额外认一条**极窄**形态：
#       **紧邻 `{` 之后**的裸声明：`(^|[^A-Za-z0-9_])\{[[:space:]]*(local|declare|export|readonly)`
#                                        `([[:space:]]+-[aA])?[[:space:]]+NAME`
#     命中即 any-kill（同 #60 R-3 语义）。**因为不切段，也就不存在“假段”**：
#       ⇒ `echo "a; local D; b"` 这类**引号内分隔符**不会再被当成段边界 ⇒ **不会**误 kill
#         （#64 ⑥-A 严格读法夹具〔引号内 `local D` 文本 + 同文件 `rm -rf "$D/x"`〕⇒ **rc=1**；
#          ⑦-c heredoc 体内 `a; local D; b` ⇒ **rc=1**；⑦-d 转义引号文本 ⇒ **rc=1**）；
#         即通用切分的那个代价（引号内分隔符 ⇒ 误 kill ⇒ 新漏检）**在 (G) 下不存在**。
#     **残余（清单未穷尽，不得读作“已穷尽”）**：
#       (a) **引号 / heredoc 内出现 `{ local NAME` 文本**（如 `echo "{ local D"` / heredoc 体内 `{ local D`）
#           ⇒ 仍会误 kill ⇒ 同文件后续**经该变量**的真实写被抑制（实测：改前 rc=1 ⇒ (G) rc=0）；
#           触发面**远窄于**通用切分（需字面量里同时出现 `{` + 关键词 + 变量名）；
#       (b) **未纳入** `;` / `&&` / `||` 分隔的**行内裸声明**（如 `D=…; local D`）⇒ **不**识别；
#           与**改前（HEAD）行为一致** ⇒ **非**本 Issue 新回归；
#       (c) `$()` / `[[ ]]` / `case` / heredoc **一律不感知**（本判据是**文本级**判定，不是 shell 解析器）。
#       (d) **作用域仍不区分**（Issue #65 复核）：判定按**行序**而非作用域 ⇒ 若函数 A 内
#           `local D`，而后函数 B 内经 `$D` 写全局，只要 B 的**写行晚于** A 的 `local D` 行，
#           仍会判违规（**假红残余**，与改前一致）；反之若某写行**早于**任何 add 行 ⇒
#           **不判**（#65 的行序语义，正是修掉「写在前、add 在后」的假红）。
#           **跨文件**一律不感知（判据 1b 本就是 per-file）。
#     ⇒ 结论：F-1 / F-3 已收窄，且**未**引入“引号内分隔符 ⇒ 误 kill”（那是通用切分的代价）。
#
#   第 2 遍（判定写入；逐行线性）：C 内变量名出现在**写向量**的目标位 / 参数位 ⇒ 违规：
#     ① 重定向**目标位**：`> "$N"`、`> "${N}"`、`>> "$N/…"`（目标前导引号可有）——**不变**；
#     ② **W 词实参区间**：`tee|cp|mv|rm|mkdir|install` 之后到 `;`/`&&`/`||`/`|` 之间的**实参**里
#        出现 `$N` / `${N}`（★S7 R-1：原为**行级共现**，会把 `rm x && echo "${D}"` 误报 ⇒ 已绑定到实参区间）。
#        ★#64 TX-1（F-3）：由「只取**第一个** W 词」改为「**逐 W 词迭代**」（每轮取**最左** W 词 ⇒
#        检查其实参区间 ⇒ 将该词名就地替换为 `@@`（不可再匹配）⇒ 下一轮必然前进到后续 W 词；
#        每行的迭代次数 ≤ 该行 W 词出现次数 ⇒ **有界、不引入超线性**）
#        —— 修 `rm /tmp/x; mkdir -p "$D/zz"`（变量在第 2 个 W 词的实参）的**漏检**。
#     仅当**写向量所在行**不含 `PI_AGENT_DIR`（沿用判据 1 的条件 ③）且非注释行时判违规；
#     两遍均跳过注释行；第 2 遍沿用判据 1 的**与序**（剥 fd 重定向 / 重定向到 /dev/null）。
#     同一行命中多个变量名时**只记 1 条**（与判据 1 的「逐行」口径一致）。
#
#   ★ 保守性（宁可少报，不引入假红）：变量名**引用**要求词边界（`$D` **不**匹配 `$DATA`）；
#     凡标记为「不认识」的形态一律**不加入**集合（只可能少报，不会多报）。
# ============================================================================
CARRY_NL=$'\n'
CARRY_TAB=$'\t'
CARRY_LIST=""    # 收集段**即时**维护（顺序即行序）；判定段**不用**它
CARRY_EVENTS=""  # 序贯事件：`<行号><TAB><add|kill><TAB><名字>`，按行序追加
CARRY_LINE=0      # 收集段当前行号（1 起）
J_SET=""         # 判定段：**行序重放**得到的活跃集合（每个事件只处理一次）
J_REST=""        # 判定段：尚未应用的事件（按行号递增）

carry_has() { # $1=变量名 ⇒ rc=0 表示在集合内
  case "${CARRY_LIST}" in
  *"${CARRY_NL}""${1}""${CARRY_NL}"*) return 0 ;;
  esac
  return 1
}

carry_event() { # $1=名字 $2=add|kill ⇒ 按行序追加一个序贯事件
  CARRY_EVENTS="${CARRY_EVENTS}${CARRY_LINE}${CARRY_TAB}${2}${CARRY_TAB}${1}${CARRY_NL}"
  return 0
}

carry_add() { # $1=变量名（幂等）
  if ! carry_has "${1}"; then
    CARRY_LIST="${CARRY_LIST}${CARRY_NL}${1}${CARRY_NL}"
  fi
  carry_event "${1}" add
  return 0
}

carry_kill() { # $1=变量名（any-kill：从集合移除 + 记序贯事件）
  carry_del "${1}"
  carry_event "${1}" kill
  return 0
}

# ★Issue #65：**行序重放** —— 判定段把事件按行号**递增**地套到活跃集合上。
#   关键：每个事件**只处理一次**（指针单调前进）⇒ 近线性，不会退化为「写行 × 事件」二次扫描。
J_in_set() { # $1=变量名 ⇒ rc=0 表示在**当前**活跃集合内
  case "${J_SET}" in
  *"${CARRY_NL}""${1}""${CARRY_NL}"*) return 0 ;;
  esac
  return 1
}

J_add() { # $1=变量名（幂等）
  if ! J_in_set "${1}"; then
    J_SET="${J_SET}${CARRY_NL}${1}${CARRY_NL}"
  fi
  return 0
}

J_del() { # $1=变量名
  if J_in_set "${1}"; then
    J_SET="${J_SET//${CARRY_NL}${1}${CARRY_NL}/${CARRY_NL}}"
  fi
  return 0
}

carry_replay_upto() { # $1=行号 ⇒ 应用所有「行号 ≤ 该行」的事件（含本行）
  local lim="${1}" rec ln ty nm
  while [ -n "${J_REST}" ]; do
    rec="${J_REST%%"${CARRY_NL}"*}"
    ln="${rec%%"${CARRY_TAB}"*}"
    if [ -z "${ln}" ]; then
      J_REST="${J_REST#*"${CARRY_NL}"}"
      continue
    fi
    [ "${ln}" -le "${lim}" ] 2>/dev/null || break
    ty="${rec#*"${CARRY_TAB}"}"
    nm="${ty#*"${CARRY_TAB}"}"
    ty="${ty%%"${CARRY_TAB}"*}"
    case "${ty}" in
    add) J_add "${nm}" ;;
    kill) J_del "${nm}" ;;
    esac
    J_REST="${J_REST#*"${CARRY_NL}"}"
  done
  return 0
}

carry_del() { # $1=变量名（any-kill：立即移除；不在集合内则无操作）
  if carry_has "${1}"; then
    CARRY_LIST="${CARRY_LIST//${CARRY_NL}${1}${CARRY_NL}/${CARRY_NL}}"
  fi
  return 0
}

carry_refs_in_set() { # $1=文本 ⇒ rc=0 表示引用了集合 C 内的某个变量（`$A` / `${A}`，带词边界）
  local txt="${1}" rest="${CARRY_LIST}" nm ref_ere
  while [ -n "${rest}" ]; do
    rest="${rest#"${CARRY_NL}"}"
    nm="${rest%%"${CARRY_NL}"*}"
    rest="${rest#*"${CARRY_NL}"}"
    if [ -z "${nm}" ]; then
      continue
    fi
    ref_ere='[$]([{]'"${nm}"'[}]|'"${nm}"'([^A-Za-z0-9_]|$))'
    if [[ ${txt} =~ ${ref_ere} ]]; then
      return 0
    fi
  done
  return 1
}

# 判据 1b · 第 1 遍：维护集合 C（每个文件扫描前重置；**必在 carry_judge 之前调用**）
carry_collect() { # $1 = 文件路径（可读）
  local f="${1}" line trimmed name rhs
  CARRY_LIST=""
  CARRY_EVENTS=""
  CARRY_LINE=0
  while IFS= read -r line || [ -n "${line}" ]; do
    CARRY_LINE=$((CARRY_LINE + 1))
    # 空白行 / 注释行 ⇒ **不参与**集合维护（注释里常出现 `D="$HOME/.pi/agent"` 之类的举例）
    case "${line}" in
    *[![:space:]]*) ;;
    *) continue ;;
    esac
    trimmed="${line#"${line%%[![:space:]]*}"}"
    case "${trimmed}" in
    \#*) continue ;;
    esac
    # 赋值文法（**写死**）：② 前缀声明 / ① 裸赋值；其余形态**不认识** ⇒ 跳过
    # ★S7 R-3：**裸声明无 `=`**（`local D` / `readonly D` / `export D` / `declare D`）⇒ any-kill：
    #   该名字在此作用域被置空（甚至局部化）⇒ 后续 `> "$D/f"` 写的是空路径，**不是**全局目录 ⇒ 必须移出集合。
    # ★#64 TX-1（F-1，变体 **(G)**）：在**行首裸声明**之外，**额外**识别「**紧邻 `{` 之后**」的
    #   行内裸声明（`f() { local D; printf x > "$D/f"; }` 此前识别不到 ⇒ 假红）。
    #   ★**不做通用语句切分**（**不**切 `;` / `&&` / `||` / `}`）⇒ **无“假段”** ⇒ 不新增
    #     「误 kill ⇒ 新漏检」（引号内 / heredoc 内的分隔符不再能触发假 kill）。
    #   仅当命中「`{` + 声明关键词（+ 可选 `-aA`）+ **变量名**」时才 any-kill（同 #60 R-3 语义）。
    #   性能（AC-6）：先用**通配**粗筛（含 `{` 且含关键词）⇒ 绝大多数行只付一次 glob。
    case "${trimmed}" in
    *'{'*)
      case "${trimmed}" in
      *local* | *declare* | *export* | *readonly*)
        if [[ ${trimmed} =~ (^|[^A-Za-z0-9_])\{[[:space:]]*(local|declare|export|readonly)([[:space:]]+-[aA])?[[:space:]]+([A-Za-z_][A-Za-z0-9_]*) ]]; then
          carry_kill "${BASH_REMATCH[4]}"
        fi
        ;;
      esac
      ;;
    esac
    if [[ ${trimmed} =~ ^(export|local|readonly|declare)([[:space:]]+-[aA])?[[:space:]]+([A-Za-z_][A-Za-z0-9_]*)$ ]]; then
      carry_kill "${BASH_REMATCH[3]}"
      continue
    fi
    if [[ ${trimmed} =~ ^(export|local|readonly|declare)([[:space:]]+-[aA])?[[:space:]]+([A-Za-z_][A-Za-z0-9_]*)= ]]; then
      name="${BASH_REMATCH[3]}"
    elif [[ ${trimmed} =~ ^([A-Za-z_][A-Za-z0-9_]*)= ]]; then
      name="${BASH_REMATCH[1]}"
    else
      continue
    fi
    rhs="${trimmed#*=}"
    # 隔离意识（**沿用判据 1 条件 ③**）：赋值行含 `PI_AGENT_DIR` ⇒ **不加入**，并保守 kill
    case "${trimmed}" in
    *PI_AGENT_DIR*)
      carry_kill "${name}"
      continue
      ;;
    esac
    # 一行内多赋值（`A=1 B=2`）⇒ 形态不认识 ⇒ 既不加入也不 kill
    # ★S7 R-2：原用 `case` 模式（三个连续字符类）在本机 bash **不命中** ⇒ 守卫从未生效；
    #   改用 ERE（`[[ =~ ]]`，实测命中）⇒ 这才是"多赋值不参与集合"的本意。
    if [[ ${rhs} =~ [[:space:]][A-Za-z_][A-Za-z0-9_]*= ]]; then
      continue
    fi
    if [[ ${rhs} =~ ${L_ERE} ]]; then
      carry_add "${name}"
    elif carry_refs_in_set "${rhs}"; then
      carry_add "${name}"
    else
      carry_kill "${name}"
    fi
  done <"${f}"
  return 0
}

# 判据 1b · 第 2 遍：判定「集合 C 内变量名出现在写向量位置」（读 carry_collect 的结果）
carry_judge() { # $1 = 文件路径（可读）
  local f="${1}" rc=0 wl line content lineno rest nm ref_ere redir_ere
  local w_rest w_name w_args hit
  if [ -z "${CARRY_EVENTS}" ]; then
    return 0
  fi
  J_SET=""
  J_REST="${CARRY_EVENTS}"
  wl="$(LC_ALL=C grep -nE "${W_ERE}" "${f}" 2>/dev/null)" || rc=$?
  if [ "${rc}" -gt 1 ]; then
    fail_closed "判据 1b 无法判定：grep rc=${rc}（文件不可读或正则引擎错误）=> ${f}"
    return 0
  fi
  if [ -z "${wl}" ]; then
    return 0
  fi
  # 与判据 1 相同的**与序**：去注释行 ⇒ 去含 PI_AGENT_DIR 的行 ⇒ 剥 fd 重定向 / /dev/null
  wl="$(printf '%s\n' "${wl}" | LC_ALL=C grep -vE '^[0-9]+:[[:space:]]*#' || true)"
  if [ -z "${wl}" ]; then
    return 0
  fi
  wl="$(printf '%s\n' "${wl}" | LC_ALL=C grep -v 'PI_AGENT_DIR' || true)"
  if [ -z "${wl}" ]; then
    return 0
  fi
  wl="$(printf '%s\n' "${wl}" | LC_ALL=C sed -E 's/[0-9]?>&[0-9-]+//g; s/[0-9]?>[[:space:]]*\/dev\/null//g' || true)"
  if [ -z "${wl}" ]; then
    return 0
  fi
  while IFS= read -r line; do
    if [ -z "${line}" ]; then
      continue
    fi
    lineno="${line%%:*}"
    content="${line#*:}"
    # ★Issue #65：先按**行序**重放（含本行）⇒ J_SET 即「本行时刻」的活跃集合
    carry_replay_upto "${lineno}"
    if [ -z "${J_SET}" ]; then
      continue
    fi
    rest="${J_SET}"
    while [ -n "${rest}" ]; do
      rest="${rest#"${CARRY_NL}"}"
      nm="${rest%%"${CARRY_NL}"*}"
      rest="${rest#*"${CARRY_NL}"}"
      if [ -z "${nm}" ]; then
        continue
      fi
      # 引用必须带**词边界**：`$D` 不匹配 `$DATA`；花括号形态 `${D}`
      ref_ere='[$]([{]'"${nm}"'[}]|'"${nm}"'([^A-Za-z0-9_]|$))'
      # ① 重定向**目标位**（`> "$N"` / `> "${N}"` / `>> "$N/…"`；前导引号可有）
      redir_ere='(^|[^-!=<])>>?[[:space:]]*"?'"${ref_ere}"
      if [[ ${content} =~ ${redir_ere} ]]; then
        printf '%s:%s: 判据1b违规：经变量 %s **间接**写入全局目录字面量（同文件赋值携带 L + 本行重定向目标位；未含 PI_AGENT_DIR ⇒ 未隔离）\n' \
          "${f}" "${lineno}" "${nm}"
        VIOLATIONS=$((VIOLATIONS + 1))
        break
      fi
      # ② W 词**实参区间**：**逐 W 词迭代**（★#64 TX-1 / F-3：旧版只检**每行第一个** W 词
      #    ⇒ `rm /tmp/x; mkdir -p "$D/zz"`（变量在第 2 个 W 词的实参）**漏检**）。
      #    迭代：每轮取**最左** W 词 ⇒ 检查其实参区间（止于 `;`/`&&`/`||`/`|`）⇒ 将该词名就地
      #    替换为 `@@`（不再可匹配）⇒ 下一轮必然前进到**后续** W 词；迭代次数 ≤ 本行 W 词出现
      #    次数（每次替换都减少一个词名出现 ⇒ 必终止，且有界 ⇒ 不引入超线性）。
      hit=0
      w_rest="${content}"
      while [[ ${w_rest} =~ ${W_ARG_ERE} ]]; do
        w_name="${BASH_REMATCH[2]}"
        w_args="${BASH_REMATCH[3]}"
        if [[ ${w_args} =~ ${ref_ere} ]]; then
          hit=1
          break
        fi
        w_rest="${w_rest/"${w_name}"/@@}"
      done
      if [ "${hit}" -eq 1 ]; then
        printf '%s:%s: 判据1b违规：经变量 %s **间接**写入全局目录字面量（同文件赋值携带 L + 本行 W 词参数位；未含 PI_AGENT_DIR ⇒ 未隔离）\n' \
          "${f}" "${lineno}" "${nm}"
        VIOLATIONS=$((VIOLATIONS + 1))
        break
      fi
    done
  done <<<"${wl}"
  return 0
}

# 判据 1：逐行筛「L ∧ ¬PI_AGENT_DIR ∧ W」⇒ 打印 `文件:行号: 原因`
scan_file() { # $1 = 文件路径（可读）
  local f="${1}"
  local rc=0 cand hits hit
  # ---- 判据 1b：同文件间接写法（独立两遍线性扫描；与判据 1 互不影响）----
  carry_collect "${f}"
  carry_judge "${f}"
  cand="$(LC_ALL=C grep -nE "${L_ERE}" "${f}" 2>/dev/null)" || rc=$?
  if [ "${rc}" -gt 1 ]; then
    fail_closed "判据 1 无法判定：grep rc=${rc}（文件不可读或正则引擎错误）=> ${f}"
    return 0
  fi
  if [ -z "${cand}" ]; then
    return 0
  fi
  # 注释行不可能写盘 ⇒ 先行剔除（防「注释里提到路径 + 含 > 或 <mktemp -d> 之类」的假红）
  cand="$(printf '%s\n' "${cand}" | LC_ALL=C grep -vE '^[0-9]+:[[:space:]]*#' || true)"
  if [ -z "${cand}" ]; then
    return 0
  fi
  cand="$(printf '%s\n' "${cand}" | LC_ALL=C grep -v 'PI_AGENT_DIR' || true)"
  if [ -z "${cand}" ]; then
    return 0
  fi
  # F-3（S6）：先剥离「fd 重定向」与「重定向到 /dev/null」——它们不是"写全局目录"。
  #   例：`cat ~/.pi/agent/f 2>/dev/null`（纯读）不应被判违规；
  #   而 `cp x ~/.pi/agent/ 2>/dev/null` 仍因 `cp` 命中 W ⇒ 不削弱判据。
  cand="$(printf '%s\n' "${cand}" | LC_ALL=C sed -E 's/[0-9]?>&[0-9-]+//g; s/[0-9]?>[[:space:]]*\/dev\/null//g' || true)"
  if [ -z "${cand}" ]; then
    return 0
  fi
  hits="$(printf '%s\n' "${cand}" | LC_ALL=C grep -E "${W_ERE}" || true)"
  if [ -z "${hits}" ]; then
    return 0
  fi
  while IFS= read -r hit; do
    [ -n "${hit}" ] || continue
    printf '%s:%s: 判据1违规：同一行含全局目录字面量 + 写向量，且未含 PI_AGENT_DIR（未隔离）\n' \
      "${f}" "${hit%%:*}"
    VIOLATIONS=$((VIOLATIONS + 1))
  done <<<"${hits}"
  return 0
}

# 判据 2/3：全文件级必需标记（缺一即违规）
check_required_markers() { # $1=文件 $2=判据名 $3..=必需标记串
  local f="${1}" label="${2}"
  shift 2
  local m n
  if [ ! -r "${f}" ]; then
    fail_closed "${label} 无法判定：目标文件缺失或不可读 => ${f}（fail-closed：不可判定 != 无违规）"
    return 0
  fi
  for m in "$@"; do
    if LC_ALL=C grep -qF -- "${m}" "${f}" 2>/dev/null; then
      n="$(LC_ALL=C grep -nF -- "${m}" "${f}" 2>/dev/null | head -1 | cut -d: -f1 || true)"
      printf 'INFO %s OK：%s 含必需标记（首现 :%s）\n' "${label}" "${f}" "${n}"
    else
      printf '%s:0: %s违规：缺失必需标记（疑似被静默删除/退化）\n' "${f}" "${label}"
      VIOLATIONS=$((VIOLATIONS + 1))
    fi
  done
  return 0
}

# ---- 参数解析（非法参数 ⇒ 自身错误 rc=2） ----
for arg in "$@"; do
  case "${arg}" in
  -h | --help)
    usage
    exit 0
    ;;
  *)
    printf 'ERROR: 非法参数：%s（只支持 --help/-h）\n' "${arg}" >&2
    usage >&2
    summary_and_exit 0 0 2
    ;;
  esac
done

printf 'INFO ROOT=%s\n' "${ROOT}"
printf 'INFO 扫描面=%s/**/*.sh\n' "${SCAN_DIR}"
printf 'INFO 判据2 目标=%s\n' "${SYNC_FILE}"
printf 'INFO 判据3 目标=%s\n' "${DOC_FILE}"
printf 'INFO 自指处理：仅排除「规范化路径 == 本脚本」的一个文件 => %s\n' "${SELF}"

# ---- 判据 1 ----
if [ ! -d "${SCAN_DIR}" ]; then
  fail_closed "扫描面缺失/不是目录：${SCAN_DIR}（fail-closed rc=2，非违规 rc=1）"
else
  FILES="$(LC_ALL=C find "${SCAN_DIR}" -type f -name '*.sh' 2>/dev/null | LC_ALL=C sort || true)"
  if [ -z "${FILES}" ]; then
    fail_closed "扫描面为空：${SCAN_DIR}/**/*.sh 未找到任何文件（fail-closed rc=2）"
  else
    while IFS= read -r f; do
      [ -n "${f}" ] || continue
      if [ ! -r "${f}" ]; then
        fail_closed "扫描面文件不可读：${f}（fail-closed rc=2）"
        continue
      fi
      canon="$(cd -P "$(dirname "${f}")" >/dev/null && pwd)/$(basename "${f}")"
      if [ "${canon}" = "${SELF}" ]; then
        SELF_EXCLUDED=$((SELF_EXCLUDED + 1))
        printf 'INFO 自身排除（自指陷阱，仅此一个路径）：%s\n' "${canon}"
        continue
      fi
      CHECKED=$((CHECKED + 1))
      scan_file "${f}"
    done <<<"${FILES}"
  fi
fi

if [ "${SELF_EXCLUDED}" -ne 1 ]; then
  fail_closed "自身排除数 = ${SELF_EXCLUDED}（契约要求恰为 1）：扫描面未含本脚本名，或使用了宽口径排除 => 拒绝判定"
fi
if [ "${CHECKED}" -lt 1 ]; then
  fail_closed "逐行扫描文件数 = ${CHECKED}（契约要求 >= 1）=> 扫描面无效"
fi
printf 'INFO 判据1 扫描完成：checked=%s（另有 1 个自身排除，未计入 checked）\n' "${CHECKED}"

# ---- 判据 2：运行时守卫未被静默删除 ----
check_required_markers "${SYNC_FILE}" "判据2" '危险上下文' 'SYNC_ALLOW_GLOBAL_WRITE' '--allow-global-write'

# ---- 判据 3：隔离条款未退化 ----
check_required_markers "${DOC_FILE}" "判据3" '隔离' 'worktree' 'PI_AGENT_DIR'

# ---- 汇总（fail-closed 优先） ----
RC=0
if [ "${ERR}" -ne 0 ]; then
  RC=2
elif [ "${VIOLATIONS}" -ne 0 ]; then
  RC=1
fi
printf 'INFO 判定：violations=%s errors=%s（自身错误）=> rc=%s（0=无违规 1=违规 2=自身错误）\n' \
  "${VIOLATIONS}" "${ERR}" "${RC}"
summary_and_exit "${VIOLATIONS}" "${CHECKED}" "${RC}"
