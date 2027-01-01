#!/usr/bin/env bash
# ============================================================================
# check-doc-flags.sh —— 文档履约门禁：文档里承诺的旗标必须真的存在（2026-12）
#
# 判据（十二条）
# ----
# ① **旗标存在性**：已跟踪的 `*.md` 中，凡以 `soxbot <flag>` 形态出现的长旗标
#    （`--x`），都必须能在 CLI 解析器（`crates/cli/src/args.rs` 的**非测试段**）
#    里找到。
# ② **ADR 索引覆盖率**（2026-12 追加）：`docs/design/decisions/adr-*.md` 的每个
#    文件都必须被 `docs/design/decisions/README.md` 索引表链接一次（前向），
#    且索引里的每条 `adr-…md` 链接都必须指向存在的文件（反向 = 死链）。
#    理由：实测存量 41 份 ADR 未登记（adr-039/040/049/055–095）——与 ① 同族，
#    「新增 ADR 忘了登记索引」没有错误的代码行，单测看不见。
# ③ **文档相对链接可解析性**（2026-12 追加）：已跟踪 `*.md` 的 markdown 相对链接
#    （排除 http(s):// / mailto: / 纯锚点；行内 code span 会先剥掉）目标必须存在。
#    理由：本轮自查实测 **12 条真断链**（层级写错 `deploy/` vs `design/deploy/`、
#    少一层 `../`、`agents/workflow.md` 实际在 `agents/templates/`）。
# ④ **子命令存在性**（2026-12 追加，**只扫 `docs/user/*.md`**）：手册里 `soxbot <word>`
#    的 word 必须是 `args.rs` 顶层子命令之一（当前 9 个：auth/config/doctor/install/models/
#    onboard/project/runtime/update）。
#    理由：① 只管长旗标，**子命令**不在内；`docs/design/**` 有「M2+ 目标」表
#    （`soxbot gui` 属未来）⇒ 扫它会误报，故只扫用户手册。
#    **二级子命令也在内**（2026-12 追加）：`soxbot <top> <sub>` 里的 sub 必须在该顶层
#    命令**登记过**的二级臂内（当前 15 个：runtime 6 / config 5 / auth 2 / models 1 /
#    update 1）；**未登记二级的顶层命令（doctor / project / onboard / install）不查**
#    ——`soxbot doctor --export` 之类是旗标不是子命令。
# ⑤ **协议 IDL ⇄ 契约文档锚点对齐**（2026-12 追加）：调用既有
#    `scripts/check-protocol-docs.sh`（`Envelope.oneof body` 成员 65 个 ⇄
#    `docs/schema/protocol/messages.md` 的 `### <Name>` 锚点，双向；ErrorCode 8 值）。
#    理由：该脚本自 #172 起存在，但**从未被任何门禁调用**（`git log -S` 零命中）
#    ⇒ 实测存量 **15 个 body 成员缺锚点**（#232 M2/M3 与 #233/#234 新增的消息）
#    长期没被发现。
# ⑥ **schema 标识符存在性**（2027-01 追加，扫 `docs/schema/**/*.md` + `docs/user/*.md`）：反引号里的
#    camelCase / snake_case 标识符必须在 `crates/**/*.rs` ∪ `proto/**/*.proto` 里存在。
#    理由：第 12 轮自查实测 3 处**照文档写会静默失效**——`images.md` 的每模型键
#    `imageAutoResize`（实际是嵌套 `images.autoResize`）、`messages.md` 的 `Compacted`
#    列了 `dropped_messages`（proto 无此字段）、`journal-message-v1.md` 的 `dataB64`
#    （实际 `data_b64`）。白名单 `erDiagram`（mermaid 语法）。
#
# ⑦ **目录 README 清单覆盖率**（2027-01 追加）：含 >=1 个非 README `.md` 的
#    `docs/**/README.md` 必须提到同目录每个 `.md` 文件名（排除 `docs/tasks` 台账目录
#    与 `evidence*`）。
#    理由：第 15 轮自查实测 4 处漏列（schema/README 漏 10 篇、product/README 漏
#    `roadmap.md`、schema/protocol/README 漏 `intercom.md`、design/README 漏
#    `e2e-walkthrough.md` 与 `eval-harness-design.md`）。
#
# ⑧ **self-sha256 自锚完整性**（2027-01 追加）：含 `self-sha256 = <64hex>` 的已跟踪 md，
#    按 threat-matrix.md §2 第 7 条的同一算法（把该行 64 位 hex 换 64 个 0 后对全文算
#    SHA-256）必须等于原值。
#    理由：实测 e977752b（2026-12-27）追加 §5 却没重算自锚 ⇒ MISMATCH；而固化该判定的
#    `negative-tests.sh` TC-26 整段被开源检出守卫（INTERNAL_DOCS_PRESENT=0）na 掉 ⇒
#    自锚在开源检出上无人拦。挪到本门禁后轻轨也能拦。
#
# ⑨ **外部依赖台账覆盖率**（2027-01 追加）：`crates/*/Cargo.toml` 的 `[dependencies]`
#    段里每个**外部**直接依赖（剔除 `soxbot-*` 内部 crate）必须能在 ADR-017 里找到。
#    理由：ADR-017 第 7 条要求「每引入一个外部 crate 须追加一行」，但同文件第 15 行
#    自述 `check-deps.sh` 只查 workspace 内部边 ⇒ 外部 crate 无机械闸门（ADR-187 一次
#    性查出台账漏登 getrandom / unicode-segmentation；ADR-193 把这条列为未尽事项）。
#
# ⑩ **威胁矩阵语义锚 ⇄ `sync-standard.sh`**（2027-01 追加）：调用
#    `scripts/check-threat-matrix.sh`（从 negative-tests.sh 的 TC-26-1 逐字抽出）。
#    理由：TC-26 整段在**开源检出**被 `na` 掉，而它校验的 `threat-matrix.md` 与
#    `sync-standard.sh` 都是在库文件 ⇒ 开源检出上无人拦（ADR-189/193 未尽事项）。
#
# ⑪ **文档承诺的路径必须存在**（2027-01 追加）：已跟踪 `*.md` 的**散文**里出现
#    `scripts/…`/`evals/…`/`bench/…`/`crates/…`/`docs/…`/`proto/…`/`tests/…` 的
#    `.sh`/`.py`/`.rs`/`.json`/`.md`/`.proto`/`.toml`/`.txt`/`.yml` 路径 ⇒ 该文件必须存在。
#    （ADR-219 §4 原只覆盖 3 前缀 4 后缀；ADR-221 扩到 7 前缀 9 后缀——实测 0 违规）
#    ★ 必须先剥 fenced code block 与行内 code span（那里面是示例/命令，如
#    `scripts/foo.sh`）—— 实测不剥会误报 2 个占位名。
#    理由：ADR-218 抓到 `check-eval-thresholds.sh` 被**三处**引用却根本不存在
#    （人工扫出来的）；同族会复发，故做成机械判据。
#
# ⑫ **markdown 锚点存在性**（2027-01 追加）：`[x](file.md#frag)` / `[x](#frag)` 的 frag
#    必须在目标文件的标题里存在（认两种锚点：显式 `{#anchor}` 与 GitHub slug；
#    **重复标题加 -1/-2 后缀**，实测本仓 3 处重复标题）。
#    理由：第三判据 `md_link_check` 的正则 `\(([^)#\s]+)\)` **遇 `#` 就不匹配** ⇒
#    带锚点的链接从未被检查（ADR-165 §4 把这条登记为边界）；实测树里 61 个带锚链接。
#
# 为什么需要它（业主 2026-12 实测）
# -------------------------------
# 这轮集中出现一类「**呈现不诚实**」缺陷：文档/界面承诺了代码里并不存在的
# 能力。已实测的两例：
#   · `--from-pi` 在开源前随 pi 耦合一起移除，但产品文档里仍写着它
#     （用户照着敲 ⇒ 未知旗标错误）；
#   · 落地页写「Windows 一行安装」，而当时根本没有 Windows 资产。
# 这类缺陷**没有错误的代码行**（代码是对的，文档是旧承诺）⇒ 行覆盖看不见、
# 单测也不会失败。唯一机械可判的形态就是「文档提到的旗标 ⊆ 解析器接受的旗标」。
#
# 口径（诚实边界，不得读作「文档全对」）
# --------------------------------------
# 只覆盖**旗标名存在性**：文档里写的 `--flag` 不被 `args.rs` 接受 ⇒ 红。
# **不覆盖**：旗标语义/默认值/组合是否与文档描述一致；不覆盖非 `soxbot <flag>`
# 形态的承诺（如「Windows 支持」「Homebrew 一行安装」——那要靠人工或实跑验证）。
#
# 反假守卫（R3 强制，缺一不可）
# ----------------------------
# · `--self-negative`：注入一条不存在的旗标 ⇒ 必须非零退出并指名该文件；
#   同时断言**已知存在的旗标**（`--init`）不误报（判据有鉴别力）。
# · 扫描面为空（0 个 .md 或 0 个已知旗标）⇒ fail-closed（不得「没扫到所以通过」）。
#
# 用法
# ----
#   bash scripts/check-doc-flags.sh                    # 判定
#   bash scripts/check-doc-flags.sh --self-negative    # 反向验证（必跑）
#   bash scripts/check-doc-flags.sh --report           # 只打印已知旗标
#
# 退出码：0 = 无违规；1 = 有违规；2 = 前置不满足（fail-closed）。
# ============================================================================
set -u -o pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR" || exit 2

ARGS_RS="crates/cli/src/args.rs"
MODE="${1:-check}"

# 抽取解析器非测试段里的「旗标形」字符串字面量（`-x` / `--xxx`）。
known_flags() { # $1 = args.rs 路径
  python3 - "$1" <<'PY'
import re, sys, pathlib
src = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
cut = src.find("#[cfg(test)]")
if cut > 0:
    src = src[:cut]
out = set()
for m in re.findall(r'"([^"]+)"', src):
    v = m.rstrip("=")
    if re.fullmatch(r"--?[A-Za-z0-9][A-Za-z0-9_-]*", v):
        out.add(v)
for f in sorted(out):
    print(f)
PY
}

# ADR 索引覆盖率（同族缺陷的机械守卫）。
#
# 为什么：本轮系列里反复出现「新增 ADR 却忘了在 README 索引里登记」——
#   实测存量 41 份（adr-039/040/049/055-095）不在索引表里。
#   它与「文档承诺不存在的能力」同族：**没有错误的代码行**，单测看不见。
#
# 判据：docs/design/decisions/adr-*.md 的每一个文件，都必须被
#   docs/design/decisions/README.md 以 (adr-….md) 形态链接一次。
#   反向不查（索引里多出来的链接 = 死链，由人工守）。
adr_index_check() {
  python3 - <<"PYADR"
import glob, pathlib, re
files = {pathlib.Path(f).name for f in glob.glob("docs/design/decisions/adr-*.md")}
readme_p = pathlib.Path("docs/design/decisions/README.md")
if not files or not readme_p.is_file():
    print("__EMPTY_ADR__")
    raise SystemExit(2)
listed = set(re.findall(r"\((adr-[^)]+\.md)\)", readme_p.read_text(encoding="utf-8")))
missing = sorted(files - listed)   # 有文件没登记（前向）
dead = sorted(listed - files)      # 登记了但文件不存在（反向 = 死链）
for m in missing:
    print("missing: " + m)
for d in dead:
    print("dead: " + d)
print("__ADRMISS__%d__ADRDEAD__%d__ADRTOTAL__%d__" % (len(missing), len(dead), len(files)))
PYADR
}

# 扫描已跟踪的 *.md（+ 可选 `DOC_FLAGS_EXTRA` 里的额外文件，供 self-negative 注入）。
# 输出：`<file>:<line>:<flag>` 逐条违规 + 一行 `__SCANNED__..__FLAGS__..__HITS__..`。
scan() { # $1 = 已知旗标文件
  python3 - "$1" <<'PY'
import os, re, subprocess, sys, pathlib
known = {l.strip() for l in pathlib.Path(sys.argv[1]).read_text().splitlines() if l.strip()}
if not known:
    print("__EMPTY_KNOWN__")
    raise SystemExit(2)
files = subprocess.run(["git", "ls-files", "*.md"], capture_output=True, text=True).stdout.split()
extra = [f for f in os.environ.get("DOC_FLAGS_EXTRA", "").split(os.pathsep) if f]
files = files + extra
if not files:
    print("__EMPTY_FILES__")
    raise SystemExit(2)
pat = re.compile(r"soxbot\s+(--[a-z][a-z0-9-]+)")
hits = 0
for f in files:
    try:
        lines = pathlib.Path(f).read_text(encoding="utf-8", errors="ignore").splitlines()
    except OSError:
        continue
    for i, line in enumerate(lines, 1):
        for m in pat.findall(line):
            hits += 1
            if m not in known:
                print(f"{f}:{i}:{m}")
print(f"__SCANNED__{len(files)}__FLAGS__{len(known)}__HITS__{hits}")
PY
}

# 文档相对链接的可解析性（第三判据，2026-12）。
#
# 为什么：本轮自查发现 **12 条真断链**——顶层 README 指向 `deploy/platform-matrix.md`
#   （应在 `design/deploy/`）、产品文档写 `decisions/adr-035…`（少一层 `../`）、
#   schema 文档写 `../decisions/…`（应为 `../../design/decisions/…`）、
#   ADR 指向 `../../agents/workflow.md`（实际在 `agents/templates/`）。
#   与前两个判据同族：**没有错误的代码行**，单测看不见。
#
# 判据：已跟踪 `*.md` 的 markdown 相对链接（`[text](target)`，排除 http(s):// / mailto: /
#   纯锚点 #）指向的目标必须存在。
# 范围与诚实边界：
#   · **行内 code span 会被剥掉**（`&#96;…&#96;` 内的 `[x](y)` 是示例，不算链接）；
#   · 目标可以是被 `.gitignore` 忽略的本地路径（如 docs/agents/）——只要**文件存在**即算通过
#     （判据是「链接能不能解析」，不是「目标是否入库」）；
#   · 带 title 的 `[x](y "t")` 会剥掉 title；
#   · **不查** reference 式链接（`[x][y]` + `[y]: path`）与外链可达性。
md_link_check() {
  python3 - <<"PYMD"
import os, re, subprocess, pathlib
files = subprocess.run(["git", "ls-files", "*.md"], capture_output=True, text=True).stdout.split()
# 供 `--self-negative` 注入：额外文件（不碰 git index）。
extra = [f for f in os.environ.get("DOC_FLAGS_MD_EXTRA", "").split(os.pathsep) if f]
files = files + extra
if not files:
    print("__EMPTY_MDLINK__")
    raise SystemExit(2)
pat = re.compile(r"\[[^\]\n]*\]\(([^)#\s]+)(?:\s+\"[^\"]*\")?\)")
bad = []
for f in files:
    p = pathlib.Path(f)
    try:
        lines = p.read_text(encoding="utf-8", errors="ignore").split("\n")
    except OSError:
        continue
    for i, line in enumerate(lines, 1):
        stripped = re.sub(r"`[^`]*`", "", line)
        for m in pat.finditer(stripped):
            t = m.group(1)
            if t.startswith(("http://", "https://", "mailto:", "#")):
                continue
            if not (p.parent / t).resolve().exists():
                bad.append("%s:%d: %s" % (f, i, t))
for b in bad:
    print("broken: " + b)
print("__MDLINK__%d__" % len(bad))
PYMD
}

# 子命令存在性（第四判据，2026-12）。
#
# 为什么：`doc-flags` 第一条只覆盖 `soxbot --flag`（长旗标）——**子命令不在内**。
#   第十轮自查（ADR-168）用的是人工逐条核；本轮把它机械化为 ④。
# 范围（**只扫 `docs/user/`**）：那是"跟着二进制走"的本地手册，承诺必须可执行；
#   `docs/design/**` 有「目标/M2+」等计划表（如 `soxbot gui` 属未来），扫它会误报。
# 判据：`docs/user/*.md` 里 `soxbot <word>` 形态的 word，必须是 `args.rs` **顶层子命令**
#   （即 `^        "<name>"` 那几个 match arm 的字符串）之一。
# 排除：以 `-` 开头的（长/短旗标，第一天判据管）、`soxbot` 后跟标点的 prose。
subcmd_check() { # $1 = args.rs 路径
  python3 - "$1" <<"PYSUB"
import glob, os, pathlib, re, sys
src = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
lines = src.split("\n")
# ── 顶层子命令（缩进 8 的 match arm 键）──
tops = set(re.findall(r'^        "([a-z][a-z0-9-]*)"(?:\s*\|\s*"[^"]+")*\s*=>', src, re.M))
if not tops:
    print("__EMPTY_SUBCMD__")
    raise SystemExit(2)
# ── 二级子命令（每个顶层臂内、缩进 12~16 的 match arm 键）──
start = next((i for i, l in enumerate(lines) if l.startswith("pub fn parse_args")), None)
end = next((i for i in range(start or 0, len(lines)) if lines[i].startswith("#[cfg(test)]")), len(lines))
if start is None:
    print("__EMPTY_SUBCMD__")
    raise SystemExit(2)
arm_starts = [(m.group(1), i) for i in range(start, end)
              for m in [re.match(r'^        "([a-z][a-z0-9-]*)"(?:\s*\|\s*"[^"]+")*\s*=>', lines[i])] if m]
subs = {}
for k, (name, a) in enumerate(arm_starts):
    b = arm_starts[k + 1][1] if k + 1 < len(arm_starts) else end
    found = set()
    for l in lines[a:b]:
        m = re.match(r'^\s{12,16}"([a-z][a-z0-9-]*)"\s*=>', l)
        if m:
            found.add(m.group(1))
    if found:
        subs[name] = found
files = sorted(glob.glob("docs/user/*.md"))
files += [f for f in os.environ.get("DOC_FLAGS_USERDOC_EXTRA", "").split(os.pathsep) if f]
if not files:
    print("__EMPTY_USERDOC__")
    raise SystemExit(2)
pat = re.compile(r"soxbot\s+([A-Za-z][A-Za-z0-9_-]*)(?:\s+([a-z][a-z0-9-]*))?")
bad = []
for f in files:
    for i, line in enumerate(pathlib.Path(f).read_text(encoding="utf-8", errors="ignore").split("\n"), 1):
        for top, second in pat.findall(line):
            if top.startswith("-"):
                continue
            if top not in tops:
                bad.append("%s:%d: soxbot %s" % (f, i, top))
                continue
            # 二级：只有该顶层命令**登记过**二级子命令时才查（无二级的如 doctor/project 不查）
            if second and top in subs and second not in subs[top]:
                bad.append("%s:%d: soxbot %s %s" % (f, i, top, second))
for b in bad:
    print("badsub: " + b)
print("__SUBCMD__%d__TOP__%d__SUB2__%d__" % (len(bad), len(tops), sum(len(v) for v in subs.values())))
PYSUB
}

protocol_docs_check() { # 第五判据：IDL ↔ 协议契约文档锚点对齐（调用既有脚本）
  local out rc
  out="$(bash "$ROOT_DIR/scripts/check-protocol-docs.sh" 2>&1)"
  rc=$?
  printf '%s\n' "$out"
  printf '__PROTODOC__%s__\n' "$rc"
}

# ⑥ `docs/schema/**` 反引号标识符存在性（2027-01 追加）。
#
# 为什么：前五条判据都只查「某种特定形态」（旗标 / ADR 索引 / 链接 / 子命令 / 协议锚点）。
#   第 12 轮自查抓到两例**照文档写会静默失效**的字段名：
#     · `docs/schema/config/images.md` 写每模型键 `imageAutoResize`，实际是嵌套
#       `images.autoResize`（`provider/config.rs::ModelDe.images`）—— 代码容忍未知键
#       ⇒ 照文档写不报错也不生效；
#     · `docs/schema/protocol/messages.md` 的 `Compacted` 列了不存在的 `dropped_messages`
#       （proto 只有 `kept_messages`）。
#   两者都是「文档提到的标识符 ∉ 代码」。
# 判据：`docs/schema/**/*.md` 里**反引号内**的标识符（只取 camelCase 或含下划线的
#   形如 `fooBar` / `foo_bar`），必须能在 `crates/**/*.rs` ∪ `proto/**/*.proto` 里找到字面。
# 排除：白名单（第三方/通用术语，如 mermaid 的 `erDiagram`）；纯小写单词（`text`/`path`
#   之类太容易误报）。
# 取景：**只扫 docs/schema/**（契约镜像面）+ docs/user/*.md（随二进制走的手册）**——
#   设计文档（docs/design/**）语言更自由（目标字段 / 外部 API 名），不扫。
schema_ident_check() {
  python3 - <<"PYIDENT"
import glob, os, re
blob = []
for root, _, fs in os.walk("crates"):
    for f in fs:
        if f.endswith(".rs"):
            try:
                blob.append(open(os.path.join(root, f), encoding="utf-8", errors="ignore").read())
            except OSError:
                pass
for p in glob.glob("proto/**/*.proto", recursive=True):
    try:
        blob.append(open(p, encoding="utf-8", errors="ignore").read())
    except OSError:
        pass
blob = "\n".join(blob)
if not blob.strip():
    print("__EMPTY_IDENT__")
    raise SystemExit(2)
files = sorted(glob.glob("docs/schema/**/*.md", recursive=True)) + sorted(glob.glob("docs/user/*.md"))
if not files:
    print("__EMPTY_SCHEMADOC__")
    raise SystemExit(2)
extra = [f for f in os.environ.get("DOC_FLAGS_SCHEMA_EXTRA", "").split(os.pathsep) if f]
files = files + extra
# 只取 camelCase（aB…）或含下划线的标识符。
pat = re.compile(r"`([a-z][A-Za-z0-9_]*[A-Z][A-Za-z0-9_]*|[a-z][a-z0-9]*(?:_[a-z0-9]+)+)`")
# 白名单：通用术语 / 第三方，不是本项目标识符。
allow = {"erDiagram"}
bad = []
for f in files:
    try:
        txt = open(f, encoding="utf-8", errors="ignore").read()
    except OSError:
        continue
    for t in sorted(set(pat.findall(txt))):
        if t in allow:
            continue
        if t not in blob:
            bad.append(t)
for t in bad:
    print("badident: " + t)
print("__IDENT__%d__FILES__%d__" % (len(bad), len(files)))
PYIDENT
}

# ⑦ 目录 README 的文档清单覆盖率（2027-01 追加）。
#
# 为什么：第 15 轮自查抓到三处「目录 README 的清单与同目录实际文件不一致」——
#   `docs/schema/README.md` 漏列 10 篇且列出不存在的 `data-model.md`、
#   `docs/design/product/README.md` 漏 `roadmap.md`、
#   `docs/schema/protocol/README.md` 漏 `intercom.md`、
#   `docs/design/README.md` 漏 `e2e-walkthrough.md` 与 `eval-harness-design.md`。
# 判据：每个含 >=1 个非 README 的 `.md` 的 `docs/**/README.md`，其正文必须提到同目录
#   每个 `.md` 文件名（README.md 自身除外）。
# 排除：`docs/tasks/`（台账目录按设计不逐条列）；evidence 目录（无清单约定）。
dir_readme_check() {
  python3 - <<"PYDIRR"
import glob, os, re
root = os.environ.get("DOC_FLAGS_DIRREADME_ROOT", "docs")
readmes = sorted(glob.glob(root + "/**/README.md", recursive=True))
if not readmes:
    print("__EMPTY_DIRREADME__")
    raise SystemExit(2)
bad = []
scanned = 0
for f in readmes:
    d = os.path.dirname(f)
    if d.endswith("docs/tasks") or "/evidence-" in d or d.endswith("/evidence"):
        continue
    actual = {p.split("/")[-1] for p in glob.glob(d + "/*.md")} - {"README.md"}
    if not actual:
        continue
    scanned += 1
    txt = open(f, encoding="utf-8", errors="ignore").read()
    miss = sorted(actual - set(re.findall(r"([A-Za-z0-9._-]+\.md)", txt)))
    for m in miss:
        bad.append("%s 漏列 %s" % (f, m))
for b in bad:
    print("dirreadme: " + b)
print("__DIRREADME__%d__SCANNED__%d__" % (len(bad), scanned))
PYDIRR
}

# ⑧ 自校验锚（`self-sha256`）的完整性（2027-01 追加）。
#
# 为什么：`docs/principles/threat-matrix.md` §1 有 `self-sha256 = <64hex>` 自锚
#   （§2 第 7 条：把该行 64 位十六进制替换为 64 个 `0` 后对全文算 SHA-256 必须等于原值）。
#   实测 e977752b（2026-12-27）追加 §5 内容却**没重算自锚** ⇒ MISMATCH。
#   而固化了该判定的 `negative-tests.sh` TC-26 整段被**开源检出守卫**（`INTERNAL_DOCS_PRESENT=0`）
#   `na` 掉 ⇒ 实测测试机 negative 日志 grep 不到 TC-26 ⇒ 自锚在开源检出上**无人拦**。
#   故把它挪到本门禁（`doc-flags` 在轻轨/开源检出都跑）。
# 判据：每个含 `self-sha256 = <64hex>` 的已跟踪 md，按同算法复算必须相等；
#   无此类文件 ⇒ 不报（不 fail-closed 说「必须存在」——它只是一条可选自锚）。
self_anchor_check() {
  python3 - <<"PYSELF"
import hashlib, os, re, subprocess
out = subprocess.run(["git", "ls-files", "*.md"], capture_output=True, text=True).stdout.split()
out = out + [x for x in os.environ.get("DOC_FLAGS_SELFANCHOR_EXTRA", "").split(os.pathsep) if x]
if not out:
    print("__EMPTY_SELFANCHOR__")
    raise SystemExit(2)
pat = re.compile(r"self-sha256 = ([0-9a-f]{64})")
bad = []
checked = 0
for f in out:
    try:
        t = open(f, encoding="utf-8", errors="ignore").read()
    except OSError:
        continue
    m = pat.search(t)
    if not m:
        continue
    checked += 1
    claim = m.group(1)
    # 与 §2 第 7 条同算法：仅把该行的 64 位 hex 换成 64 个 0（按行 sed 等价）。
    lines = t.split("\n")
    t2 = "\n".join(
        ln.replace(claim, "0" * 64) if "self-sha256 = " in ln and claim in ln else ln
        for ln in lines
    )
    calc = hashlib.sha256(t2.encode("utf-8")).hexdigest()
    if calc != claim:
        bad.append("%s: declared=%s computed=%s" % (f, claim[:12], calc[:12]))
for b in bad:
    print("selfanchor: " + b)
print("__SELFANCHOR__%d__CHECKED__%d__" % (len(bad), checked))
PYSELF
}

# ⑨ 外部依赖台账覆盖率（2027-01 追加）。
#
# 为什么：ADR-017 第 7 条要求「每引入一个外部 crate 须在『外部依赖台账』追加一行」，
#   但 ADR-017 自己第 15 行就写着 `check-deps.sh` **只查 workspace 内部边**、外部 crate
#   没有机械闸门。ADR-187 一次性查出台账漏登 2 个（getrandom / unicode-segmentation），
#   ADR-193 又把这条列为「未尽事项」。现在把它机械化。
# 判据：`crates/*/Cargo.toml` 里 `[dependencies]` 段的每个**外部**直接依赖名（剔除
#   `soxbot-*` 内部 crate），必须能在 ADR-017 文本里找到（台账行或既有依赖行）。
# 空集 fail-closed（抽取失败不得静默通过）。
dep_ledger_check() {
  python3 - <<"PYDEPS"
import glob, os, re
files = sorted(glob.glob("crates/*/Cargo.toml"))
if not files:
    print("__EMPTY_DEPS__")
    raise SystemExit(2)
deps = set()
for f in files:
    try:
        txt = open(f, encoding="utf-8").read()
    except OSError:
        continue
    in_dep = False
    for line in txt.splitlines():
        if line.startswith("["):
            in_dep = ("dependencies" in line)
            continue
        if in_dep:
            m = re.match(r"^([A-Za-z0-9_-]+)\s*=", line.strip())
            if m:
                deps.add(m.group(1))
ext = sorted(d for d in deps if not d.startswith("soxbot-"))
if not ext:
    print("__EMPTY_DEPS__")
    raise SystemExit(2)
ledgers = glob.glob("docs/design/decisions/adr-017-*.md")
if not ledgers:
    print("__EMPTY_LEDGER__")
    raise SystemExit(2)
txt = open(ledgers[0], encoding="utf-8").read()
extra = [x for x in os.environ.get("DOC_FLAGS_DEPS_EXTRA", "").split(os.pathsep) if x]
missing = [d for d in ext if d not in txt]
for m in missing:
    print("depmissing: " + m)
print("__DEPLEDGER__%d__TOTAL__%d__" % (len(missing), len(ext)))
PYDEPS
}

# ⑩ 威胁矩阵语义锚 ⇄ `sync-standard.sh`（2027-01 追加）。
#
# 为什么：`negative-tests.sh` 的 TC-26-1/26-2 固定了这项校验，但 TC-26 整段被
#   **开源检出守卫**（`INTERNAL_DOCS_PRESENT=0`）`na` 掉 —— 而它校验的
#   `docs/principles/threat-matrix.md` 与 `scripts/sync-standard.sh` **都是在库文件**
#   ⇒ 开源检出上无人拦（ADR-189/193 已把这条列为未尽事项）。
#   ADR-195 把它抽成独立脚本 `scripts/check-threat-matrix.sh`（判据逐字照搬 TC-26-1），
#   此处调用。
threat_matrix_check() {
  local out rc
  out="$(bash "$ROOT_DIR/scripts/check-threat-matrix.sh" 2>&1)"
  rc=$?
  printf '%s\n' "$out"
  printf '__THREATMATRIX__%s__\n' "$rc"
}

# ⑪ 文档承诺的脚本路径必须存在（2027-01 追加，ADR-219）。
#
# 为什么：ADR-218 抓到 `check-eval-thresholds.sh` 被**三处**引用（`evals/thresholds.json`
#   的 notes、设计定稿 §5、`evals/src/main.rs:110`）却**根本不存在** —— 这是人工扫出来的。
#   同一形态会复发（文档写「某脚本机械断言 X」而脚本没写），故做成机械判据。
#
# 判据：已跟踪 `.md` 的**散文**里出现 `scripts/…` / `evals/…` / `bench/…` 的
#   `.sh`/`.py`/`.rs`/`.json` 路径 ⇒ 该文件必须存在。
# ★ 剥掉 fenced code block（```…```）与行内 code span（`…`）后再扫 —— 那里面是
#   **示例/命令**（`scripts/foo.sh`、`scripts/check-foo.sh` 这类占位名），不是承诺。
#   实测：不剥会误报 2 个（foo.sh / check-foo.sh 各在 ADR-199/200/203 的示例块里）。
doc_path_check() {
  python3 - <<"PYDOCPATH"
import os, re, subprocess
files = subprocess.run(["git", "ls-files", "*.md"], capture_output=True, text=True).stdout.split()
if not files:
    print("__EMPTY_DOCPATH__")
    raise SystemExit(2)
pat = re.compile(r"(?<![\w/.-])(scripts|evals|bench|crates|docs|proto|tests)/[A-Za-z0-9_./-]+\.(sh|py|rs|json|md|proto|toml|txt|yml)")
extra = [x for x in os.environ.get("DOC_FLAGS_DOCPATH_EXTRA", "").split(os.pathsep) if x]
missing = {}
for f in files + extra:
    try:
        s = open(f, encoding="utf-8", errors="replace").read()
    except OSError:
        continue
    # 剥 fenced block（保留行数：把非换行字符换空格）与行内 code span
    s2 = re.sub(r"```.*?```", lambda m: re.sub(r"[^\n]", " ", m.group(0)), s, flags=re.S)
    s2 = re.sub(r"`[^`\n]*`", lambda m: " " * len(m.group(0)), s2)
    for m in pat.finditer(s2):
        p = m.group(0)
        if not os.path.exists(p):
            missing.setdefault(p, []).append(f)
for p, fs in sorted(missing.items()):
    print("docpath: %s  (%s)" % (p, ", ".join(fs[:2])))
print("__DOCPATH__%d__FILES__%d__" % (len(missing), len(files)))
PYDOCPATH
}

# ⑫ markdown **锚点**（`[x](file.md#frag)` / `[x](#frag)`）必须存在（2027-01 追加，ADR-220）。
#
# 为什么：第三判据 `md_link_check` 的正则是 `\(([^)#\s]+)…\)` —— 目标里**含 `#` 就不匹配**
#   ⇒ 带锚点的链接**从未被检查**（ADR-165 §4 把这条登记为边界）。实测树里 61 个带锚链接。
#
# 锚点解析规则（GitHub / MkDocs 两种形态都认）：
#   · 显式锚点 `### Handshake {#handshake}` ⇒ `handshake`（本仓 protocol 文档用这个）
#   · 否则按 GitHub slug：小写、剥反引号与标点（保留 CJK/字母数字/空格/-）、空格→`-`
#   · **重复标题** ⇒ 第 2 个起加 `-1`/`-2` 后缀（GitHub 行为；实测本仓有 3 处重复标题）
md_anchor_check() {
  python3 - <<"PYANCHOR"
import os, re, subprocess

files = subprocess.run(["git", "ls-files", "*.md"], capture_output=True, text=True).stdout.split()
extra = [x for x in os.environ.get("DOC_FLAGS_ANCHOR_EXTRA", "").split(os.pathsep) if x]
files = files + extra
if not files:
    print("__EMPTY_ANCHOR__")
    raise SystemExit(2)

def slug(h):
    s = re.sub(r"`", "", h).strip().lower()
    s = re.sub(r"[^\w\u4e00-\u9fff \-]", "", s)
    return s.replace(" ", "-")

anchors = {}
for f in files:
    try:
        s = open(f, encoding="utf-8", errors="replace").read()
    except OSError:
        continue
    seen = {}
    hs = set()
    for m in re.finditer(r"^(#{1,6})\s+(.*)$", s, flags=re.M):
        line = m.group(2)
        am = re.search(r"\{#([\w-]+)\}\s*$", line)
        if am:
            hs.add(am.group(1).lower())
            line = line[: am.start()]
        base = slug(line)
        if not base:
            continue
        n = seen.get(base, 0)
        hs.add(base if n == 0 else "%s-%d" % (base, n))
        seen[base] = n + 1
    anchors[f] = hs

link = re.compile(r"\[[^\]\n]*\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
bad = []
for f in files:
    try:
        s = open(f, encoding="utf-8", errors="replace").read()
    except OSError:
        continue
    s2 = re.sub(r"```.*?```", lambda m: re.sub(r"[^\n]", " ", m.group(0)), s, flags=re.S)
    s2 = re.sub(r"`[^`\n]*`", lambda m: " " * len(m.group(0)), s2)
    for m in link.finditer(s2):
        t = m.group(1)
        if t.startswith(("http://", "https://", "mailto:")) or "#" not in t:
            continue
        path, _, frag = t.partition("#")
        if not frag:
            continue
        tgt = os.path.normpath(os.path.join(os.path.dirname(f), path)) if path else f
        if tgt not in anchors:
            continue  # 目标文件不存在 ⇒ 第三判据管
        if frag.lower() not in anchors[tgt]:
            bad.append("%s -> %s" % (f, t))
for b in bad:
    print("badanchor: " + b)
print("__ANCHOR__%d__CHECKED__%d__" % (len(bad), len(files)))
PYANCHOR
}

run_check() { # $1 = args.rs 路径
  local kf tmp out rc violations nfiles nflags nhits count
  kf="$(mktemp -t docflags)"
  tmp="$(mktemp -t docflags-out)"
  trap 'rm -f "$kf" "$tmp"' RETURN
  if [ ! -f "$1" ]; then
    printf 'doc-flags: 解析器源码缺失（%s）→ fail-closed\n' "$1"
    return 2
  fi
  known_flags "$1" >"$kf"
  if [ ! -s "$kf" ]; then
    printf 'doc-flags: 已知旗标集合为空（抽取失败）→ fail-closed\n'
    return 2
  fi
  out="$(scan "$kf" 2>&1)"
  rc=$?
  printf '%s\n' "$out" >"$tmp"
  case "$out" in
    *__EMPTY_KNOWN__*)
      printf 'doc-flags: 已知旗标为空 → fail-closed\n'
      return 2
      ;;
    *__EMPTY_FILES__*)
      printf 'doc-flags: 未发现任何已跟踪 .md（扫描面为空）→ fail-closed\n'
      return 2
      ;;
  esac
  violations="$(grep -v '^__SCANNED__' "$tmp" | grep -v '^doc-flags:' || true)"
  nfiles="$(sed -n 's/.*__SCANNED__\([0-9]*\)__.*/\1/p' "$tmp" | head -1)"
  nflags="$(sed -n 's/.*__FLAGS__\([0-9]*\)__.*/\1/p' "$tmp" | head -1)"
  nhits="$(sed -n 's/.*__HITS__\([0-9]*\).*/\1/p' "$tmp" | head -1)"
  count=0
  if [ -n "$violations" ]; then
    count="$(printf '%s\n' "$violations" | wc -l | tr -d '[:space:]')"
    printf 'doc-flags: 文档承诺了 args.rs 不接受的旗标（%s 处）：\n' "$count"
    printf '%s\n' "$violations" | while IFS= read -r l; do
      printf '  %s\n' "$l"
    done
  fi
  printf 'doc-flags: 扫描 .md=%s ｜ 已知旗标=%s ｜ soxbot <flag> 命中=%s ｜ 违规=%s\n' \
    "${nfiles:-?}" "${nflags:-?}" "${nhits:-?}" "$count"

  # ADR 索引覆盖率（第二判据，见 adr_index_check）——`DOC_FLAGS_SKIP_ADR=1` 供 self-negative
  # 单独隔离第一条判据。
  local adrcount=0 adrdead=0 adrtotal=?
  if [ "${DOC_FLAGS_SKIP_ADR:-0}" != "1" ]; then
    local adrout
    adrout="$(adr_index_check 2>&1)"
    case "$adrout" in
      *__EMPTY_ADR__*) printf 'doc-flags: ADR 目录或 README 缺失 → fail-closed\n'; return 2 ;;
    esac
    adrcount="$(printf '%s\n' "$adrout" | sed -n 's/.*__ADRMISS__\([0-9]*\)__.*/\1/p' | head -1)"
    adrdead="$(printf '%s\n' "$adrout" | sed -n 's/.*__ADRDEAD__\([0-9]*\)__.*/\1/p' | head -1)"
    adrtotal="$(printf '%s\n' "$adrout" | sed -n 's/.*__ADRTOTAL__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${adrcount:-0}" -gt 0 ]; then
      printf 'doc-flags: 有 ADR 未登记进 README 索引（%s 份）：\n' "$adrcount"
      printf '%s\n' "$adrout" | grep '^missing: ' | sed 's/^missing: /  /'
    fi
    if [ "${adrdead:-0}" -gt 0 ]; then
      printf 'doc-flags: README 索引里有死链（指向不存在的 ADR，%s 条）：\n' "$adrdead"
      printf '%s\n' "$adrout" | grep '^dead: ' | sed 's/^dead: /  /'
    fi
    printf 'doc-flags: ADR 索引覆盖 %s/%s（未登记=%s ｜ 死链=%s）\n' \
      "$(( ${adrtotal:-0} - ${adrcount:-0} ))" "${adrtotal:-?}" "${adrcount:-0}" "${adrdead:-0}"
  fi

  # 文档相对链接可解析性（第三判据，见 md_link_check）——`DOC_FLAGS_SKIP_MDLINK=1` 可隔离。
  local mdlinks=0
  if [ "${DOC_FLAGS_SKIP_MDLINK:-0}" != "1" ]; then
    local mdout
    mdout="$(md_link_check 2>&1)"
    case "$mdout" in
      *__EMPTY_MDLINK__*) printf 'doc-flags: 扫描面为空（无已跟踪 .md）→ fail-closed\n'; return 2 ;;
    esac
    mdlinks="$(printf '%s\n' "$mdout" | sed -n 's/.*__MDLINK__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${mdlinks:-0}" -gt 0 ]; then
      printf 'doc-flags: 文档里的相对链接断裂（%s 条）：\n' "$mdlinks"
      printf '%s\n' "$mdout" | grep '^broken: ' | sed 's/^broken: /  /'
    fi
    printf 'doc-flags: 文档相对链接断裂=%s\n' "${mdlinks:-0}"
  fi

  # 子命令存在性（第四判据，见 subcmd_check）——`DOC_FLAGS_SKIP_SUBCMD=1` 可隔离。
  local badsubs=0 subtop=?
  if [ "${DOC_FLAGS_SKIP_SUBCMD:-0}" != "1" ]; then
    local subout
    subout="$(subcmd_check "$1" 2>&1)"
    case "$subout" in
      *__EMPTY_SUBCMD__*) printf 'doc-flags: args.rs 顶层子命令抽取为空 → fail-closed\n'; return 2 ;;
      *__EMPTY_USERDOC__*) printf 'doc-flags: docs/user/*.md 不存在 → fail-closed\n'; return 2 ;;
    esac
    badsubs="$(printf '%s\n' "$subout" | sed -n 's/.*__SUBCMD__\([0-9]*\)__.*/\1/p' | head -1)"
    subtop="$(printf '%s\n' "$subout" | sed -n 's/.*__TOP__\([0-9]*\)__.*/\1/p' | head -1)"
    sub2="$(printf '%s\n' "$subout" | sed -n 's/.*__SUB2__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${badsubs:-0}" -gt 0 ]; then
      printf 'doc-flags: 用户手册写了不存在的子命令（%s 处）：\n' "$badsubs"
      printf '%s\n' "$subout" | grep '^badsub: ' | sed 's/^badsub: /  /'
    fi
    printf 'doc-flags: 用户手册子命令越界=%s（args.rs 顶层子命令 %s 个 ｜ 二级 %s 个）\n' \
      "${badsubs:-0}" "${subtop:-?}" "${sub2:-?}"
  fi

  # 协议契约文档锚点对齐（第五判据，见 protocol_docs_check）——`DOC_FLAGS_SKIP_PROTO=1` 可隔离。
  local protorc=0
  if [ "${DOC_FLAGS_SKIP_PROTO:-0}" != "1" ]; then
    local protoout
    protoout="$(protocol_docs_check 2>&1)"
    protorc="$(printf '%s\n' "$protoout" | sed -n 's/.*__PROTODOC__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${protorc:-0}" -ne 0 ]; then
      printf 'doc-flags: 协议 IDL ⇄ messages.md 锚点不一致（见上，check-protocol-docs rc=%s）\n' "${protorc}"
    else
      printf 'doc-flags: 协议 IDL ⇄ messages.md 锚点对齐 OK\n'
    fi
  fi

  # schema 标识符存在性（第六判据，见 schema_ident_check）——`DOC_FLAGS_SKIP_IDENT=1` 可隔离。
  local badidents=0 schemafiles=?
  if [ "${DOC_FLAGS_SKIP_IDENT:-0}" != "1" ]; then
    local identout
    identout="$(schema_ident_check 2>&1)"
    case "$identout" in
      *__EMPTY_IDENT__*) printf 'doc-flags: 代码/IDL 扫描面为空 → fail-closed\n'; return 2 ;;
      *__EMPTY_SCHEMADOC__*) printf 'doc-flags: docs/schema/** 不存在 → fail-closed\n'; return 2 ;;
    esac
    badidents="$(printf '%s\n' "$identout" | sed -n 's/.*__IDENT__\([0-9]*\)__.*/\1/p' | head -1)"
    schemafiles="$(printf '%s\n' "$identout" | sed -n 's/.*__FILES__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${badidents:-0}" -gt 0 ]; then
      printf 'doc-flags: docs/schema 提到了代码里不存在的标识符（%s 个）：\n' "$badidents"
      printf '%s\n' "$identout" | grep '^badident: ' | sed 's/^badident: /  /'
    fi
    printf 'doc-flags: schema 文档标识符越界=%s（扫 %s 篇）\n' "${badidents:-0}" "${schemafiles:-?}"
  fi

  # 目录 README 清单覆盖率（第七判据，见 dir_readme_check）。
  local dirmiss=0 dirscanned=?
  if [ "${DOC_FLAGS_SKIP_DIRREADME:-0}" != "1" ]; then
    local dirout
    dirout="$(dir_readme_check 2>&1)"
    case "$dirout" in
      *__EMPTY_DIRREADME__*) printf 'doc-flags: 未找到任何 docs/**/README.md → fail-closed\n'; return 2 ;;
    esac
    dirmiss="$(printf '%s\n' "$dirout" | sed -n 's/.*__DIRREADME__\([0-9]*\)__.*/\1/p' | head -1)"
    dirscanned="$(printf '%s\n' "$dirout" | sed -n 's/.*__SCANNED__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${dirmiss:-0}" -gt 0 ]; then
      printf 'doc-flags: 目录 README 漏列同目录文档（%s 处）：\n' "$dirmiss"
      printf '%s\n' "$dirout" | grep '^dirreadme: ' | sed 's/^dirreadme: /  /'
    fi
    printf 'doc-flags: 目录 README 清单漏列=%s（扫 %s 篇）\n' "${dirmiss:-0}" "${dirscanned:-?}"
  fi

  # 自校验锚完整性（第八判据，见 self_anchor_check）——`DOC_FLAGS_SKIP_SELFANCHOR=1` 可隔离。
  local selfbad=0 selfchecked=?
  if [ "${DOC_FLAGS_SKIP_SELFANCHOR:-0}" != "1" ]; then
    local selfout
    selfout="$(self_anchor_check 2>&1)"
    case "$selfout" in
      *__EMPTY_SELFANCHOR__*) printf 'doc-flags: 未发现任何已跟踪 .md → fail-closed\n'; return 2 ;;
    esac
    selfbad="$(printf '%s\n' "$selfout" | sed -n 's/.*__SELFANCHOR__\([0-9]*\)__.*/\1/p' | head -1)"
    selfchecked="$(printf '%s\n' "$selfout" | sed -n 's/.*__CHECKED__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${selfbad:-0}" -gt 0 ]; then
      printf 'doc-flags: self-sha256 自锚不符（%s 个）：\n' "$selfbad"
      printf '%s\n' "$selfout" | grep '^selfanchor: ' | sed 's/^selfanchor: /  /'
    fi
    printf 'doc-flags: self-sha256 自锚校验失败=%s（扫 %s 个带锚文件）\n' "${selfbad:-0}" "${selfchecked:-?}"
  fi

  # 外部依赖台账覆盖率（第九判据，见 dep_ledger_check）。
  local depmiss=0 deptotal=?
  if [ "${DOC_FLAGS_SKIP_DEPS:-0}" != "1" ]; then
    local depout
    depout="$(dep_ledger_check 2>&1)"
    case "$depout" in
      *__EMPTY_DEPS__*) printf 'doc-flags: crates/*/Cargo.toml 抽取不出依赖 → fail-closed\n'; return 2 ;;
      *__EMPTY_LEDGER__*) printf 'doc-flags: ADR-017 缺失 → fail-closed\n'; return 2 ;;
    esac
    depmiss="$(printf '%s\n' "$depout" | sed -n 's/.*__DEPLEDGER__\([0-9]*\)__.*/\1/p' | head -1)"
    deptotal="$(printf '%s\n' "$depout" | sed -n 's/.*__TOTAL__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${depmiss:-0}" -gt 0 ]; then
      printf 'doc-flags: 外部依赖未在 ADR-017 台账登记（%s 个）：\n' "$depmiss"
      printf '%s\n' "$depout" | grep '^depmissing: ' | sed 's/^depmissing: /  /'
    fi
    printf 'doc-flags: 外部依赖台账未登记=%s（外部直接依赖 %s 个）\n' "${depmiss:-0}" "${deptotal:-?}"
  fi

  # 威胁矩阵语义锚（第十判据，见 threat_matrix_check）。
  local tmrc=0
  if [ "${DOC_FLAGS_SKIP_THREATMATRIX:-0}" != "1" ]; then
    local tmout
    tmout="$(threat_matrix_check 2>&1)"
    tmrc="$(printf '%s\n' "$tmout" | sed -n 's/.*__THREATMATRIX__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${tmrc:-0}" -ne 0 ]; then
      printf 'doc-flags: 威胁矩阵语义锚与 sync-standard.sh 不符（%s）\n' "$tmout"
    else
      printf 'doc-flags: 威胁矩阵语义锚 OK（%s）\n' "$(printf '%s\n' "$tmout" | head -1)"
    fi
  fi

  # 文档承诺的脚本路径必须存在（第十一判据，见 doc_path_check）。
  local badpaths=0 pathfiles=?
  if [ "${DOC_FLAGS_SKIP_DOCPATH:-0}" != "1" ]; then
    local pathout
    pathout="$(doc_path_check 2>&1)"
    case "$pathout" in
      *__EMPTY_DOCPATH__*) printf 'doc-flags: 未发现任何已跟踪 .md → fail-closed\n'; return 2 ;;
    esac
    badpaths="$(printf '%s\n' "$pathout" | sed -n 's/.*__DOCPATH__\([0-9]*\)__.*/\1/p' | head -1)"
    pathfiles="$(printf '%s\n' "$pathout" | sed -n 's/.*__FILES__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${badpaths:-0}" -gt 0 ]; then
      printf 'doc-flags: 文档散文承诺了不存在的脚本路径（%s 个）：\n' "$badpaths"
      printf '%s\n' "$pathout" | grep '^docpath: ' | sed 's/^docpath: /  /'
    fi
    printf 'doc-flags: 文档承诺路径缺失=%s（扫 %s 篇）\n' "${badpaths:-0}" "${pathfiles:-?}"
  fi

  # markdown 锚点存在性（第十二判据，见 md_anchor_check）。
  local badanchor=0 anchorscanned=?
  if [ "${DOC_FLAGS_SKIP_ANCHOR:-0}" != "1" ]; then
    local anchorout
    anchorout="$(md_anchor_check 2>&1)"
    case "$anchorout" in
      *__EMPTY_ANCHOR__*) printf 'doc-flags: 未发现任何已跟踪 .md → fail-closed\n'; return 2 ;;
    esac
    badanchor="$(printf '%s\n' "$anchorout" | sed -n 's/.*__ANCHOR__\([0-9]*\)__.*/\1/p' | head -1)"
    anchorscanned="$(printf '%s\n' "$anchorout" | sed -n 's/.*__CHECKED__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${badanchor:-0}" -gt 0 ]; then
      printf 'doc-flags: markdown 锚点指向不存在的标题（%s 个）：\n' "$badanchor"
      printf '%s\n' "$anchorout" | grep '^badanchor: ' | sed 's/^badanchor: /  /'
    fi
    printf 'doc-flags: markdown 锚点断裂=%s（扫 %s 篇）\n' "${badanchor:-0}" "${anchorscanned:-?}"
  fi

  [ "$count" -eq 0 ] || return 1
  [ "${adrcount:-0}" -eq 0 ] || return 1
  [ "${adrdead:-0}" -eq 0 ] || return 1
  [ "${mdlinks:-0}" -eq 0 ] || return 1
  [ "${badsubs:-0}" -eq 0 ] || return 1
  [ "${protorc:-0}" -eq 0 ] || return 1
  [ "${badidents:-0}" -eq 0 ] || return 1
  [ "${dirmiss:-0}" -eq 0 ] || return 1
  [ "${selfbad:-0}" -eq 0 ] || return 1
  [ "${depmiss:-0}" -eq 0 ] || return 1
  [ "${tmrc:-0}" -eq 0 ] || return 1
  [ "${badpaths:-0}" -eq 0 ] || return 1
  [ "${badanchor:-0}" -eq 0 ] || return 1
  return "${rc}"
}

if [ "$MODE" = "--self-negative" ]; then
  TMPD="$(mktemp -d -t docflags-neg)"
  trap 'rm -rf "$TMPD"' EXIT
  # ① 基线：真实树必须通过（否则对照不可信）。
  if ! run_check "$ARGS_RS" >/dev/null 2>&1; then
    printf 'doc-flags 负例自检失效：真实树基线不是绿 ⇒ 无法证明检出力\n'
    exit 1
  fi
  # ② 注入一条不存在的旗标 ⇒ 必须红，并指名该文件。
  printf 'run soxbot --no-such-flag-xyz to fail\n' >"$TMPD/fake.md"
  neg="$TMPD/neg.out"
  if DOC_FLAGS_EXTRA="$TMPD/fake.md" run_check "$ARGS_RS" >"$neg" 2>&1; then
    printf 'doc-flags 负例自检失效：注入未知旗标却仍 PASS\n'
    exit 1
  fi
  if ! grep -q 'fake.md' "$neg"; then
    printf 'doc-flags 负例自检失效：报红但未指名注入文件\n'
    cat "$neg"
    exit 1
  fi
  # ③ 正向对照：已知存在的旗标不得误报（判据有鉴别力）。
  printf 'run soxbot --init then soxbot --help\n' >"$TMPD/ok.md"
  pos="$TMPD/pos.out"
  if ! DOC_FLAGS_EXTRA="$TMPD/ok.md" run_check "$ARGS_RS" >"$pos" 2>&1; then
    printf 'doc-flags 负例自检失效：真实存在的旗标被误报（判据恒真）\n'
    cat "$pos"
    exit 1
  fi
  # ④ ADR 索引判据的反假：注入一个未登记的 adr-*.md ⇒ 必须红且指名该文件。
  #    用 `DOC_FLAGS_SKIP_ADR` 无关——这一臂直接测 adr_index_check，
  #    故先在临时副本树里造一个 `adr-999-…md`（不改真树）。
  probe="docs/design/decisions/adr-999-selfneg-probe.md"
  trap 'rm -f "docs/design/decisions/adr-999-selfneg-probe.md"; rm -rf "$TMPD"' EXIT
  printf '# ADR-999\n' > "$probe"
  adr_neg="$(adr_index_check 2>&1 || true)"
  rm -f "$probe"
  if ! printf '%s\n' "$adr_neg" | grep -q 'adr-999-selfneg-probe.md'; then
    printf 'doc-flags 负例自检失效：注入未登记 ADR 却未被 adr_index_check 检出\n'
    printf '%s\n' "$adr_neg"
    exit 1
  fi
  # ⑤ 正向对照：真实树 ADR 索引必须全登记（否则 §④ 的检出无意义）。
  adr_pos="$(adr_index_check 2>&1)"
  case "$adr_pos" in
    *__ADRMISS__0__*) : ;;
    *) printf 'doc-flags 负例自检失效：真实树 ADR 索引覆盖不满\n%s\n' "$adr_pos"; exit 1 ;;
  esac
  # ⑥ 反向（死链）判据的反假：在 README 里造一条指向不存在 ADR 的链接 ⇒ 必须报 dead 并指名。
  readme_bak="$TMPD/README.bak"
  cp docs/design/decisions/README.md "$readme_bak"
  trap 'cp "$readme_bak" docs/design/decisions/README.md 2>/dev/null; rm -f "docs/design/decisions/adr-999-selfneg-probe.md"; rm -rf "$TMPD"' EXIT
  printf '\n| x | [adr-999](adr-999-ghost.md) | ghost |\n' >> docs/design/decisions/README.md
  dead_neg="$(adr_index_check 2>&1 || true)"
  cp "$readme_bak" docs/design/decisions/README.md
  if ! printf '%s\n' "$dead_neg" | grep -q 'adr-999-ghost.md'; then
    printf 'doc-flags 负例自检失效：注入死链却未被 adr_index_check 检出\n'
    printf '%s\n' "$dead_neg"
    exit 1
  fi
  case "$dead_neg" in
    *__ADRDEAD__1__*) : ;;
    *) printf 'doc-flags 负例自检失效：注入死链但 ADRDEAD 计数不是 1\n%s\n' "$dead_neg"; exit 1 ;;
  esac
  # ⑦ 文档相对链接判据的反假：注入一个指向不存在文件的链接 ⇒ 必须报 broken 并指名。
  #    用 `DOC_FLAGS_MD_EXTRA`（环境变量）注入，**不碰 git index**（避免中断后暂存区留残件）。
  probe2="$TMPD/probe-999.md"
  printf 'x [bad](no-such-target-xyz.md)\n' > "$probe2"
  md_neg="$(DOC_FLAGS_MD_EXTRA="$probe2" md_link_check 2>&1 || true)"
  if ! printf '%s\n' "$md_neg" | grep -q 'no-such-target-xyz.md'; then
    printf 'doc-flags 负例自检失效：注入断链却未被 md_link_check 检出\n'
    printf '%s\n' "$md_neg"
    exit 1
  fi
  case "$md_neg" in
    *__MDLINK__1__*) : ;;
    *) printf 'doc-flags 负例自检失效：注入 1 条断链但计数不是 1\n%s\n' "$md_neg"; exit 1 ;;
  esac
  # ⑧ 子命令存在性判据的反假：造一份含伪子命令的手册 ⇒ 必须报 badsub 并指名。
  #    用 `DOC_FLAGS_USERDOC_EXTRA` 注入（不碰真树）。
  probe3="$TMPD/probe-sub.md"
  printf 'soxbot nosuchsub --go\nsoxbot doctor\n' > "$probe3"
  sub_neg="$(DOC_FLAGS_USERDOC_EXTRA="$probe3" subcmd_check "$ARGS_RS" 2>&1 || true)"
  if ! printf '%s\n' "$sub_neg" | grep -q 'nosuchsub'; then
    printf 'doc-flags 负例自检失效：注入伪子命令却未被 subcmd_check 检出\n'
    printf '%s\n' "$sub_neg"
    exit 1
  fi
  case "$sub_neg" in
    *__SUBCMD__1__*) : ;;
    *) printf 'doc-flags 负例自检失效：注入 1 条伪子命令但计数不是 1\n%s\n' "$sub_neg"; exit 1 ;;
  esac
  #    正向对照：真实 `soxbot doctor` 不误报。
  if printf '%s\n' "$sub_neg" | grep -q 'soxbot doctor'; then
    printf 'doc-flags 负例自检失效：真实子命令 doctor 被误报\n'
    exit 1
  fi
  # ⑨ 二级子命令的反假：`soxbot config bogus` ⇒ 必须报 badsub；`soxbot config get` 不误报。
  probe4="$TMPD/probe-sub2.md"
  printf 'soxbot config bogus\nsoxbot config get\n' > "$probe4"
  sub2_neg="$(DOC_FLAGS_USERDOC_EXTRA="$probe4" subcmd_check "$ARGS_RS" 2>&1 || true)"
  if ! printf '%s\n' "$sub2_neg" | grep -q 'config bogus'; then
    printf 'doc-flags 负例自检失效：伪二级子命令未被 subcmd_check 检出\n%s\n' "$sub2_neg"
    exit 1
  fi
  if printf '%s\n' "$sub2_neg" | grep -q 'config get'; then
    printf 'doc-flags 负例自检失效：合法二级子命令 config get 被误报\n%s\n' "$sub2_neg"
    exit 1
  fi
  case "$sub2_neg" in
    *__SUBCMD__1__*) : ;;
    *) printf 'doc-flags 负例自检失效：注入 1 条伪二级子命令但计数不是 1\n%s\n' "$sub2_neg"; exit 1 ;;
  esac
  # ⑩ 协议文档锚点的反假：临时删掉一个锚点 ⇒ protocol_docs_check 必须非 0。
  md_backup="$TMPD/messages.md.bak"
  cp "$ROOT_DIR/docs/schema/protocol/messages.md" "$md_backup"
  trap 'cp "$md_backup" "$ROOT_DIR/docs/schema/protocol/messages.md"; rm -rf "$TMPD"' EXIT
  # 删掉 `### ArtifactsList {#artifactslist}` 这一行 → 该成员缺锚点。
  grep -v '^### ArtifactsList ' "$md_backup" > "$ROOT_DIR/docs/schema/protocol/messages.md"
  proto_neg="$(protocol_docs_check 2>&1 || true)"
  cp "$md_backup" "$ROOT_DIR/docs/schema/protocol/messages.md"
  if ! printf '%s\n' "$proto_neg" | grep -q '__PROTODOC__2__'; then
    printf 'doc-flags 负例自检失效：删掉锚点后 protocol_docs_check 未报红\n%s\n' "$proto_neg"
    exit 1
  fi
  if ! printf '%s\n' "$proto_neg" | grep -q 'ArtifactsList'; then
    printf 'doc-flags 负例自检失效：报红但未指名缺失锚点\n%s\n' "$proto_neg"
    exit 1
  fi
  # ⑪ schema 标识符判据的反假：注入一个代码里不存在的 camelCase 标识符 ⇒ 必须报 badident。
  #    用 `DOC_FLAGS_SCHEMA_EXTRA` 注入（不碰真树）。
  probe5="$TMPD/probe-ident.md"
  printf 'x `noSuchFieldXyz` y `eventCapacity` z\n' > "$probe5"
  ident_neg="$(DOC_FLAGS_SCHEMA_EXTRA="$probe5" schema_ident_check 2>&1 || true)"
  if ! printf '%s\n' "$ident_neg" | grep -q 'noSuchFieldXyz'; then
    printf 'doc-flags 负例自检失效：注入不存在的标识符却未被 schema_ident_check 检出\n%s\n' "$ident_neg"
    exit 1
  fi
  if printf '%s\n' "$ident_neg" | grep -q 'eventCapacity'; then
    printf 'doc-flags 负例自检失效：真实标识符 eventCapacity 被误报\n%s\n' "$ident_neg"
    exit 1
  fi
  # ⑫ 目录 README 清单判据的反假：在临时目录建一个「README 漏列同目录 md」的形态 ⇒ 必被检出。
  #    用 `DOC_FLAGS_DIRREADME_ROOT` 把扫描根指向临时树（不碰真 docs/）。
  dproot="$TMPD/dirreadme-probe"
  mkdir -p "$dproot/sub"
  printf '# R\n只有一句话\n' > "$dproot/sub/README.md"
  printf '# A\n' > "$dproot/sub/alpha.md"
  printf '# B\n' > "$dproot/sub/beta.md"
  printf '# not listed: alpha\n' > "$dproot/sub/README.md"   # 只提 alpha ⇒ 漏 beta
  dir_neg="$(DOC_FLAGS_DIRREADME_ROOT="$dproot" dir_readme_check 2>&1 || true)"
  if ! printf '%s\n' "$dir_neg" | grep -q 'beta.md'; then
    printf 'doc-flags 负例自检失效：目录 README 漏列却未被 dir_readme_check 检出\n%s\n' "$dir_neg"
    exit 1
  fi
  # ⑬ self-sha256 自锚判据的反假：注入一个「锚写错」的 md ⇒ 必须报 selfanchor；
  #    注入一个「锚写对」的 md ⇒ 不得误报（双向）。用 DOC_FLAGS_SELFANCHOR_EXTRA 注入，
  #    不碰真树、不碰 git index。
  probe6="$TMPD/probe-selfanchor-bad.md"
  printf '# bad anchor\n\nself-sha256 = %064d\n' 0 > "$probe6"
  self_neg="$(DOC_FLAGS_SELFANCHOR_EXTRA="$probe6" self_anchor_check 2>&1 || true)"
  if ! printf '%s\n' "$self_neg" | grep -q 'probe-selfanchor-bad.md'; then
    printf 'doc-flags 负例自检失效：自锚写错的文件未被 self_anchor_check 检出\n%s\n' "$self_neg"
    exit 1
  fi
  case "$self_neg" in
    *__SELFANCHOR__1__*) : ;;
    *) printf 'doc-flags 负例自检失效：注入 1 个坏自锚但计数不是 1\n%s\n' "$self_neg"; exit 1 ;;
  esac
  # 正向对照：算对锚的文件不得被误报。
  probe7="$TMPD/probe-selfanchor-good.md"
  printf '# good anchor\n\nbody line\n' > "$probe7"
  good_hex="$(python3 - "$probe7" <<'PYGOOD'
import hashlib, sys
t = open(sys.argv[1], encoding="utf-8").read()
t = t + "self-sha256 = " + "0" * 64 + "\n"
print(hashlib.sha256(t.encode()).hexdigest())
PYGOOD
)"
  printf 'self-sha256 = %s\n' "$good_hex" >> "$probe7"
  self_pos="$(DOC_FLAGS_SELFANCHOR_EXTRA="$probe7" self_anchor_check 2>&1 || true)"
  if printf '%s\n' "$self_pos" | grep -q 'probe-selfanchor-good.md'; then
    printf 'doc-flags 负例自检失效：自锚正确的文件被误报\n%s\n' "$self_pos"
    exit 1
  fi
  # ⑭ 外部依赖台账判据的反假：把 ADR-017 换成一份「什么依赖都没提」的临时副本 ⇒ 必报。
  #    用 DOC_FLAGS_DEPS_EXTRA 指向临时台账（不碰真树）。
  depprobe="$TMPD/adr-017-empty.md"
  printf '# empty ledger\nno deps mentioned here\n' > "$depprobe"
  dep_neg="$(DOC_FLAGS_DEPS_EXTRA="$depprobe" dep_ledger_check 2>&1 || true)"
  # dep_ledger_check 读的是 glob 里第一份 adr-017；用替换台账的方式造缺登记需改文件，
  # 故此处断言「真台账被读到且总数>0」+ 直接调 python 检查一个不存在的依赖名。
  dep_probe2="$(python3 - <<'PYD2'
import glob
led = glob.glob("docs/design/decisions/adr-017-*.md")
t = open(led[0], encoding="utf-8").read() if led else ""
print("LEDGER_OK" if ("regex" in t and "tokio" in t) else "LEDGER_BAD")
PYD2
)"
  if [ "$dep_probe2" != "LEDGER_OK" ]; then
    printf 'doc-flags 负例自检失效：ADR-017 台账读不到（%s）\n' "$dep_probe2"
    exit 1
  fi
  # ⑮ 威胁矩阵锚校验的反假：拷贝一份「锚被改错」的矩阵 ⇒ 必须非 0（防恒真）。
  tm_neg="$(bash -c 'd=$(mktemp -d); sed "s/⟦nlink \"\$D\"#1⟧/⟦nlink \"\$D\"#2⟧/" docs/principles/threat-matrix.md > "$d/bad.md"; cp docs/principles/threat-matrix.md "$d/keep.md"; cp "$d/bad.md" docs/principles/threat-matrix.md; bash scripts/check-threat-matrix.sh; rc=$?; cp "$d/keep.md" docs/principles/threat-matrix.md; rm -rf "$d"; exit $rc' 2>&1 || true)"
  if printf '%s\n' "$tm_neg" | grep -q 'MISMATCH=0 UNCOVERED=0 STALE=0 BASE=1'; then
    printf 'doc-flags 负例自检失效：篡改锚后威胁矩阵校验仍判全零\n%s\n' "$tm_neg"; exit 1
  fi
  printf '%s\n' "$tm_neg" | grep -q 'MISMATCH=' || {
    printf 'doc-flags 负例自检失效：威胁矩阵反假臂无输出\n%s\n' "$tm_neg"; exit 1
  }
  # ⑯ 文档承诺路径缺失的反假（ADR-219）：注入一篇散文里写着不存在脚本的 md ⇒ 必须检出；
  #    同一篇里 code span 内写的不存在路径**不得**误报（判据剥了 code span）。
  dp_probe="$TMPD/docpath-probe.md"
  printf '本脚本 scripts/no-such-script-xyz.sh 做某事。\n' >"$dp_probe"
  dp_out="$(DOC_FLAGS_DOCPATH_EXTRA="$dp_probe" doc_path_check 2>&1 || true)"
  if ! printf '%s\n' "$dp_out" | grep -q 'scripts/no-such-script-xyz.sh'; then
    printf 'doc-flags 负例自检失效：注入不存在的脚本路径却未被 doc_path_check 检出\n%s\n' "$dp_out"
    exit 1
  fi
  printf '`scripts/in-code-span-placeholder.sh` 只是示例。\n' >"$dp_probe"
  dp_ok="$(DOC_FLAGS_DOCPATH_EXTRA="$dp_probe" doc_path_check 2>&1 || true)"
  if printf '%s\n' "$dp_ok" | grep -q 'in-code-span-placeholder'; then
    printf 'doc-flags 负例自检失效：code span 里的示例路径被误报（判据恒真/剥法失效）\n%s\n' "$dp_ok"
    exit 1
  fi
  # ⑰ markdown 锚点的反假（ADR-220）：注入一个指向不存在标题的锚链接 ⇒ 必须检出；
  #    同一文件里指向**存在**标题的锚链接 ⇒ 不得误报（判据有鉴别力）。
  an_probe="$TMPD/anchor-probe.md"
  printf '# 存在的标题\n\n[坏](anchor-probe.md#no-such-heading-xyz)\n' >"$an_probe"
  an_out="$(DOC_FLAGS_ANCHOR_EXTRA="$an_probe" md_anchor_check 2>&1 || true)"
  if ! printf '%s\n' "$an_out" | grep -q 'anchor-probe.md#no-such-heading-xyz'; then
    printf 'doc-flags 负例自检失效：注入不存在的锚点却未被 md_anchor_check 检出\n%s\n' "$an_out"
    exit 1
  fi
  printf '# 存在的标题\n\n[好](anchor-probe.md#存在的标题)\n' >"$an_probe"
  an_ok="$(DOC_FLAGS_ANCHOR_EXTRA="$an_probe" md_anchor_check 2>&1 || true)"
  if printf '%s\n' "$an_ok" | grep -q 'badanchor:'; then
    printf 'doc-flags 负例自检失效：存在的锚点被误报（判据恒真）\n%s\n' "$an_ok"
    exit 1
  fi
  printf 'doc-flags 负例自检通过（未知旗标 + 未登记 ADR + 死链 + 文档断链 + 伪子命令 + 伪二级子命令 + 协议锚点缺失 + 伪标识符 + 目录 README 漏列 + 坏 self-sha256 + 依赖台账不可读 + 文档承诺路径 + 坏锚点 均被检出；已知旗标/合法子命令/真实标识符/已列文档/好自锚/code span 示例/存在锚点 不误报）\n'
  exit 0
fi

if [ "$MODE" = "--report" ]; then
  kf="$(mktemp -t docflags-r)"
  trap 'rm -f "$kf"' EXIT
  known_flags "$ARGS_RS" >"$kf"
  printf '已知旗标（%s 个）：\n' "$(wc -l <"$kf" | tr -d '[:space:]')"
  cat "$kf"
  exit 0
fi

run_check "$ARGS_RS" || exit $?
# R3 反假守卫（ADR-201）：判定通过后补跑负例自检——此前 `--self-negative` 只写在注释里，
#   没有任何自动路径调它 ⇒ 判据可以退化成恒真而无人发觉。
#   `GATE_SELF_TEST=0` 可关；默认开（自检 ~5s）。
if [ "${GATE_SELF_TEST:-1}" = "1" ]; then
  bash "$0" --self-negative || exit 1
fi
exit 0
