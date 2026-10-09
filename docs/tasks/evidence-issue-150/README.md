# #150 T5 —— 真机 PTY 冒烟证据

- 二进制：`target/debug/soxbot`（本提交前的 HEAD 构建）
- 模式：`--tui-mode regular --skill /tmp/p4c-skills`（附加技能根 ⇒ 不写用户全局技能目录）
- 技能：`/tmp/p4c-skills/demo/SKILL.md` = `# 演示技能\n\n回答必须以「演示中：」开头，然后一句话说明。`
- 驱动：python `pty`（`/tmp/p4c_pty.py`、`/tmp/p4c_pty2.py`）；`.raw.log` 含 ANSI，`.clean.log` 已剥离

## 断言（全部通过）

| # | AC | 操作 | 观测 | 结论 |
| --- | --- | --- | --- | --- |
| 1 | AC-1 | `/demo 用一句话介绍你自己` 回车 | 上行出现 `ⓘ 技能：demo（extra）` | ✅ 回显如实（含来源 `extra`） |
| 2 | AC-1/AC-2 | 同上，看模型回答 | 回答以 **`演示中：`** 开头 | ✅ **技能正文真注入**（模型读并照做，非仅回显） |
| 3 | AC-5 | 敲 `/de` | 输入框上方候选出现 **`/demo`** | ✅ 技能名进补全菜单 |
| 4 | AC-3/AC-10 | 敲 `/nope` 回车 | `✘ 无此技能：nope——可用技能：extra/demo（可用命令：/new /resume /model …）` | ✅ fail-loud，**同时**列技能与内置命令；**未发起运行** |

> 注：`clean.log` 第 4 项里 `无此技能：de/nope` 的 `de/` 是驱动脚本按 Esc 关菜单后**未清行**所致（输入行残留 `/de`），**非产品缺陷**；产品文案本身正确。
