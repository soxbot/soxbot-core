# #217 独立复核记录（code-review 四维审查）

> 日期：2026-12-14 ｜ 范围：`9f097bc1`（S1–S6 实现）＋ `fb1f8fa2`（S6 回退）
> 方法：`code-review` 四维清单（正确性 / 安全 / 可测性 / 风格），逐行读码 + 用真实
> `classify` 跑绕过样本实测（探针 `crates/core/tests/lcc_review_probe.rs`，评审后删除）。
> 结论：**发现 2 项 blocker，均已修复（`ecfc8eba`）；复核后门禁全绿。**

## 1. 发现

### B1（blocker · 安全回归）结构化匹配只看整串首 token

**现象**（用真实 `classify` 实测，非推断）：

| 命令 | 旧实现（子串） | S1 实现（首 token） | 危害 |
| --- | --- | --- | --- |
| `ls && git push --force origin main` | Lane C | **Lane A** | 免审批直放 |
| `echo hi; git push origin --delete feature-x` | Lane C | **Lane A** | 免审批直放 |
| `true \|\| pkill -f soxbot` | Lane C | **Lane A** | 免审批直放 |
| `env FOO=1 git push --force origin main` | Lane C | **Lane A** | 免审批直放 |
| `(git push --force origin main)` | Lane C | **Lane A** | 免审批直放 |
| `echo hi\nrm -rf /tmp/build` | Lane C | **Lane A** | 免审批直放 |

**根因**：`lane_c_hit` 把整条命令 `split_tokens` 后只看 `tokens.first()`（`git_subcommand`
/ `RmRfOutside` / `KillOther` 同此）。旧实现是整串 `contains`，任意位置的 Lane C 命令
都会命中。`assess_bash` 自己按 `;` `&&` `||` `|` 切段逐段判定，`lane_c_hit` 没有复用。

**为什么单测没抓到**：`t_lcc_1_*` 全部是单条命令；负例集也是单条；没有一条
「只读命令 + Lane C 命令」的复合样本。

**修复**（`ecfc8eba`）：
- `bash_assess::split_segments` 放宽为 `pub(crate)`，`lane_c_hit` 逐段复用同一口径
  （两处切段规则不得漂移：Lane C 判定与写类判定必须看到相同的段边界）。
- 每段剥**前缀 wrapper** 至稳定（上限 8 轮）：`env` + `K=V` 赋值、`sudo` / `command`
  / `exec` / `xargs` / `nohup` / `time`、控制关键字 `then` / `do`、子壳 `(…)` / `{…}`。
- 换行 `\n` 规范化为 `;`（`split_segments` 原本不按换行切）。
- **L4 例外**：`|` 本身是切段符，切段会丢掉「谁管道给谁」，故 L4 仍在整串上判定。

**顺带补的等价形态漏判**（复核实测发现，旧实现与 S1 均漏）：
- `rm` 的「递归 + 强制」旗标族：`-fr` 合写、`-r -f` 分写、`--recursive --force` 长选项。
  原实现只认 `-rf` 合写 ⇒ `rm -fr /` 漏判。
- `git push origin +<ref>`：refspec 前缀 `+` 是 `--force` 的等价写法（`git push origin +main`
  原判 Lane A）。`--force-with-lease` 仍不判（带校验，设计如此）。

### B2（blocker · 功能失效）`approval.laneCConfirm` 未接线到运行时

**现象**：`new_with_lane_c_confirm` 在 `crates/runtime` 与 `crates/cli` **零引用**。
`crates/runtime/src/run.rs` 三个分支仍调 `ApprovalStack::new(...)`（内部传 `Vec::new()`）。

**危害**：配置项解析、校验、schema 全部就绪，文档与 ADR 也写了，但运行时**永远传空集**
⇒ 交互档下即便配了 `["L2"]`，`git push origin --delete x` 仍硬拒且理由说「未配置」。
#217 的核心交付（S3 人工确认通道）实际不可用。

**为什么单测没抓到**：`t_lcc_3_*` 六个用例全部在 core 层直接
`ApprovalStack::new_with_lane_c_confirm(...)`，不经过 `run.rs`，故全绿。

**修复**（`ecfc8eba`）：
- `run.rs` 三分支改调 `new_with_lane_c_confirm`，传入 `config.approval.lane_c_confirm`。
  非交互档由 `BlastRadiusGate` 自行 fail-closed（配置无效，仍硬拒）。
- `check-lane-c.sh` 新增第 ⑥ 条结构断言：`run.rs` 必须含 `new_with_lane_c_confirm`
  且**无残留**裸 `ApprovalStack::new(`——防接线被再次静默丢弃（与 ② 同范式）。

### 其他（已核，非缺陷）

| 项 | 结论 |
| --- | --- |
| `lane_c_decision` 取 `why` 首词当 L 编号 | 隐式约定；S4 标签用 `LC ` 前缀，而配置值域校验限定 `L1..L6`（`validate_lane_c_confirm`），`LC` 进不了配置 ⇒ **当前安全**。建议后续显式化（minor，未改） |
| L6 `kill`/`pkill` 旧版也只看首部 | **既有缺口**，非 #217 引入；本次逐段判定已顺带覆盖（`true \|\| pkill -f x` 现在命中） |
| `--force-with-lease` 不判 L1 | 设计如此（带校验的强制推），注释已声明 |
| `git push origin +main` | 真实漏判，已修（见上） |
| 白名单 L1–L6 条目 | 未变（`check-lane-c.sh` ③ 字符串级比对通过） |

## 2. 四维评估

| 维度 | 结论 |
| --- | --- |
| 正确性 | B1/B2 修复后通过；fail-closed 方向正确（未知形态归 Lane B/硬拒，不放行） |
| 安全 | B1 是安全回归（免审批直放），已修复并加 3 组回归测试；S4 的「写配置键判 Lane C」自指面被值域校验挡住 |
| 可测性 | 新增 `t_lcc_review_b1_*`（14 个复合/wrapper 样本 + 4 个反向只读样本）、`t_lcc_review_rm_flag_forms`、`t_lcc_review_push_plus_refspec`；B2 由 `check-lane-c.sh` ⑥ 结构断言守卫 |
| 风格 | 判定函数保持纯静态、无模型输入（`classify_signature_has_no_model_input` 仍在册）；注释解释「为什么」（B1 的回归背景写进测试 doc） |

## 3. 门禁证据

| 门禁 | 结果 |
| --- | --- |
| unit | PASS |
| coverage | PASS（区域 94.01% ≥ 94%） |
| i18n | PASS |
| locale-robust | PASS（5/0） |
| ci-check | PASS |
| contract | PASS（2/0） |
| check-lane-c | PASS（①②③④⑥ 六条断言 + `--self-negative`） |
| negative | PASS（214/214，rc=0，worktree 无残留；见 fastlane `ed623edb` 行） |

## 4. 遗留（建议另立 Issue，不阻塞 #217）

1. `lane_c_decision` 的「首词 = L 编号」隐式约定应显式化（改为返回结构化 `(编号, 键)`）。
2. `split_tokens` 不识别反引号：`` `…` `` 内的 `|` 会被当作分隔符（属 Lane B「展开不可静态
   判定」口径，未扩大本次范围）。
3. 覆盖率余量仅 0.01pp（94.01% vs 94% 下限），后续任一未覆盖分支都可能翻红。
