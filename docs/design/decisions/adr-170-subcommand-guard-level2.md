# ADR-170：子命令守卫扩到二级子命令（`soxbot <top> <sub>`）

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=1`，`gates=locale-robust,ci-check,doc-flags`）
- 状态：accepted

## 1. 背景

ADR-169 的诚实边界：「只认 `soxbot <word>` 形态：`/update skills`（斜杠命令）与
`soxbot update skills` 之类的**二级子命令**不在判据内（只查顶层词是否属于 9 个）。」
本轮补上二级。

## 2. 二级子命令怎么抽

`args.rs::parse_args` 的 `match` 里，顶层臂（缩进 8 的键）之后是该臂的体；二级臂是
**缩进 12~16 的 `"<name>" =>`**。抽出来当前 **15 个**：

| 顶层 | 二级 |
| --- | --- |
| `runtime` | `dream` / `logs` / `restart` / `start` / `status` / `stop` |
| `config` | `edit` / `get` / `list` / `path` / `set` |
| `auth` | `check` / `list` |
| `models` | `sync` |
| `update` | `skills` |
| `doctor` / `project` / `onboard` / `install` | **无二级臂** ⇒ 不查 |

**为什么「无二级的顶层命令不查」**：`soxbot doctor --export` 里的 `--export` 是**旗标**
不是子命令；若对 doctor 也查二级，会把 `doctor` 后面跟的任意词当子命令判红。
判据只在该顶层命令**登记过**二级臂时才生效。

## 3. 判据

`subcmd_check` 扩为两段：

1. 顶层词不在 9 个内 ⇒ `badsub: <f>:<line>: soxbot <top>`；
2. 顶层词在 9 个内、**且该顶层登记过二级臂**、且 `<sub>` 不在该臂集合内 ⇒
   `badsub: <f>:<line>: soxbot <top> <sub>`。

汇总行加 `__SUB2__N__`（二级总数）；输出改为
`doc-flags: 用户手册子命令越界=0（args.rs 顶层子命令 9 个 ｜ 二级 15 个）`。

**`--self-negative` 8 臂 → 9 臂**：新增 **⑨ 伪二级臂** —— 造一份含
`soxbot config bogus` + `soxbot config get` 的手册 ⇒ 断言 `bogus` 被检出
（`__SUBCMD__1__`）且 **`config get` 不得被误报**（双向，防恒真）。

**判据有鉴别力（手工验证）**：往 `docs/user/README.md` 追加 `soxbot config bogus`
⇒ `docs/user/README.md:76: soxbot config bogus` + **rc=1**；同份里的 `soxbot config get`
未误报；恢复后四条判据全绿、rc=0。

## 4. 顺带修：ADR-169 正文里的两处示例

接入后第一条判据（旗标）报 `adr-169:9` 与 `:44` 两处违规——是我在 ADR-169 里**引用
「程序名 + 旗标」的字面示例**描述判据，被旗标扫描当成真承诺（第三次踩同一个坑）。
改措辞（「长旗标形态」），**不改判据**。

## 5. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/check-doc-flags.sh` | **四条判据全绿**：旗标违规 0 · ADR 索引 169/169 · 断链 0 · 子命令越界 0（顶层 9 ｜ 二级 15），.md=291 |
| `bash scripts/check-doc-flags.sh --self-negative` | **9 臂全过** |
| 手工负例（追加 `soxbot config bogus`） | **rc=1** + 指名行；`config get` 不误报；恢复 rc=0 |
| `bash scripts/classify-change.sh` | `files=2 track=light contract_check=1 gates=locale-robust,ci-check,doc-flags` |

## 6. 边界

- **只扫 `docs/user/*.md`**（理由同 ADR-169：`docs/design/**` 有 M2+ 目标表会误报）。
- **`update --skills` / `update --all` / `update --self` 这类「旗标形式的二级目标」不查**
  （以 `-` 开头 ⇒ 归第一条判据的旗标面；实测这三个旗标都真实存在）。
- **`/update skills`（斜杠命令）不查**——那是 TUI 面，不在 `soxbot <...>` 形态内。
- **抽取靠缩进**：若 `args.rs` 的顶层/二级分派改写成 `if` 链或表驱动，二级抽取会为空
  （`__SUB2__0__`）——此时判据对二级**静默失效**（顶层仍 fail-closed）。这是本判据的
  已知脆弱点，已在输出里显式打印二级计数（0 时一眼可见）。
