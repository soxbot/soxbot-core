# ADR-164：ADR 索引守卫补反向判据（死链）+ 一处自伤修复

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=1`，`gates=locale-robust,ci-check,doc-flags`）
- 状态：accepted

## 1. 背景

ADR-163 把「每个 `adr-*.md` 必须被 README 索引链接一次」入 `doc-flags` 守卫（前向判据），
但**反向不查**——索引里指向不存在 ADR 的链接（死链）当时登记为「待补，当下 0 例」。
本 ADR 补上。

## 2. 改法

`adr_index_check` 增加 `dead = sorted(listed - files)`：

- 输出 `dead: <file>` 逐条 + 汇总行变为
  `__ADRMISS__<n>__ADRDEAD__<n>__ADRTOTAL__<n>__`；
- `run_check` 增加第二个失败条件 `[ "${adrdead:-0}" -eq 0 ] || return 1`；
- 汇总行：`doc-flags: ADR 索引覆盖 163/163（未登记=0 ｜ 死链=0）`；
- 违规时点名：`doc-flags: README 索引里有死链（指向不存在的 ADR，N 条）：` + 逐条。

## 3. 补上它立刻抓到一例（自伤）

**第一次跑就报 `死链=1`：`adr-….md`**——那是我在 ADR-163 的说明文字里写的
「`(adr-….md)` 形态链接一次」被 `re.findall(r"\((adr-[^)]+\.md)\)")` 当成了链接。

- **处置**：改**文档措辞**，不是放松判据 —— README 与 ADR-163 两处 `(adr-….md)` 改成
  「索引表里被链接一次（markdown 链接目标）」。
- **这条正是判据有鉴别力的证据**：它在真实文档上立刻命中了非预期的写法（说明文字
  与索引用同一语法时会被误认为链接）。副产品结论：**写文档时勿在正文里写那种
  括号包住的 adr-…md 字样**——描述形态时改用无括号写法。
- **同一自伤在同一轮里犯了两次**：写完本 ADR 后，README 的 adr-164 索引行里我又写了
  一次那个形态，守卫再次报 `死链=1`。第二次也改措辞 ⇒ 说明这个形态**很容易在
  「描述判据」时被复现**，是这条判据的真实摩擦成本。

## 4. 反假守卫（`--self-negative` 5 臂 → **6 臂**）

新增 **⑥ 死链臂**：备份 README → 追加一行 `| x | [adr-999](adr-999-ghost.md) | ghost |`
→ 断言 `adr_index_check` 报出 `adr-999-ghost.md` 且 `__ADRDEAD__1__` → 从备份还原。
`trap` 同时还原 README、删除 adr-999 probe 与 ④ 臂的注入文件。

## 5. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/check-doc-flags.sh` | `ADR 索引覆盖 163/163（未登记=0 ｜ 死链=0）`，rc=0 |
| `bash scripts/check-doc-flags.sh --self-negative` | **6 臂全过** |
| 手工负例（追加 ghost 链接） | **rc=1** + `README 索引里有死链（1 条）：adr-999-ghost.md`；还原后 rc=0 |
| `bash scripts/classify-change.sh` | `files=3 track=light contract_check=1 gates=locale-robust,ci-check,doc-flags` |

## 6. 边界

- 判据只认 `\((adr-[^)]+\.md)\)` 这一个形态：用别的链接语法（`[text](adr-x.md "t")` 带
  title、reference 式 `[adr-1]: adr-1.md`）**测不出**。当前索引表是单一形态，故够用。
- 与 ADR-163 同样：它挡的是「索引与 ADR 文件不同步」这一类，**不是**「ADR 边界段过期」
  那一类（后者已证明做不成机械判据，见 ADR-163 §1）。
- 死链判据当下 0 例**仍是零检出能力**——它的价值靠 ⑥ 臂的注入证明（否则是恒真守卫）。
