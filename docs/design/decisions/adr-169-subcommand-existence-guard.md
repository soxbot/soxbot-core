# ADR-169：子命令存在性入守卫（doc-flags 第四条判据）

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=1`，`gates=locale-robust,ci-check,doc-flags`）
- 状态：accepted

## 1. 背景

ADR-168 的诚实边界写着：「`doc-flags` 只管 `soxbot --flag` 形态的存在性；**子命令**
（`update skills` / `install path:`）与文件形状都不在守卫内 ⇒ 这类仍靠人工。」
本轮把「子命令存在性」机械化（第四条判据）。

## 2. 判据设计（为什么不扫全仓）

| 候选范围 | 结果 | 结论 |
| --- | --- | --- |
| 全仓 `*.md` | `soxbot gui`（3 处）、`soxbot version`、`soxbot runs` 等被扫出——它们是**计划表**（`cli-surface.md` 的 M2+ 目标）与 **prose**（「soxbot runs」） | **误报率高，不能用** |
| **`docs/user/*.md`** | `soxbot <word>` 全部落在 `args.rs` 的 9 个顶层子命令内，**0 违例** | 采用 |

**为什么只扫用户手册**：`docs/user/` 是「跟着二进制走」的本地手册（安装/更新时写入
`~/.soxbot/docs/`），**承诺必须可执行**；`docs/design/**` 里有「目标 / M2+」，扫它必误报。

**抽子命令的方式**：`args.rs` 顶层 `match` arm 的字符串字面量（`^        "<name>"`）——
+ 当前 9 个：`auth` / `config` / `doctor` / `install` / `models` / `onboard` / `project` /
`runtime` / `update`。以 `-` 开头的由第一条判据（旗标）管，跳过。

## 3. 实现

`scripts/check-doc-flags.sh` 增 `subcmd_check "$ARGS_RS"`（**不新增门禁**；
`GATES_ALL` / `EXPECTED_GATE_COUNT=11` 一字未改）：

- 输出 `badsub: <file>:<line>: soxbot <word>` + 汇总 `__SUBCMD__N__TOP__M__`；
- `run_check` 增加第四个失败条件；`DOC_FLAGS_SKIP_SUBCMD=1` 可隔离；
- `--self-negative` 由 **7 臂 → 8 臂**：新增 **⑧ 伪子命令臂** —— 造一份含
  `soxbot nosuchsub --go` 的手册 ⇒ 断言 `subcmd_check` 报出且 `__SUBCMD__1__`；
  并**正向对照**：同一份里的 `soxbot doctor` **不得**被误报（防恒真）。
  注入用 `DOC_FLAGS_USERDOC_EXTRA`（环境变量），**不碰 git index**、不写真树。

**判据有鉴别力（手工验证）**：往 `docs/user/README.md` 追加一行 `soxbot nosuchcmd` ⇒
输出 `docs/user/README.md:76: soxbot nosuchcmd` + **rc=1**；恢复后四条判据全绿、rc=0。

## 4. 顺带修一处自己写的示例

接入前，第一条判据报 `adr-168:57` 的 `soxbot --flag` 违规——那是我在 ADR-168 正文里
**拿它当例子描述判据**，被 flag 扫描当成了真承诺（与前几轮同一形态：文档里别写
`soxbot <flag>` 示例，要写就说「长旗标形态」）。改措辞，不改判据。

## 5. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/check-doc-flags.sh` | **四条判据全绿**：旗标违规 0 · ADR 索引 168/168 · 断链 0 · 用户手册子命令越界 0（args.rs 顶层 9 个），.md=290 |
| `bash scripts/check-doc-flags.sh --self-negative` | **8 臂全过** |
| 手工负例（追加 `soxbot nosuchcmd`） | **rc=1** + 指名 `docs/user/README.md:76`；恢复 rc=0 |
| `bash scripts/classify-change.sh` | `files=2 track=light contract_check=1 gates=locale-robust,ci-check,doc-flags` |

## 6. 边界

- **只认 `soxbot <word>` 形态**：`/update skills`（斜杠命令）与 `soxbot update skills`
  之类的**二级子命令**不在判据内（只查顶层词是否属于 9 个）。
- **只扫 `docs/user/*.md`**：`docs/design/**` / `docs/schema/**` 仍靠人工（有「目标」表，扫会误报）。
- **实现靠正则抽 match arm**：若 `args.rs` 的顶层分派改成别的写法（`if` 链、表驱动），
  抽取会为空 ⇒ 代码 fail-closed（`__EMPTY_SUBCMD__` ⇒ rc=2），不会静默放行。
