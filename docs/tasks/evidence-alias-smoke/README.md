# `/plan` 短名别名真机 PTY 冒烟证据（A 里程碑收口）

- 日期：2026-11-30（提交 `7a989e0` 之后）
- 二进制：`target/debug/soxbot`（含 `7a989e0` 别名实现，构建后复验）
- 模式：`--tui-mode regular`（pty winsize **24×80**，`termios.TIOCSWINSZ` 符号名）
- 环境：隔离 `SOXBOT_HOME=/tmp/soxbot-alias-smoke`（先 `--init`；无 API key ⇒ Run 前置失败属预期，不影响断言面）
- 驱动：`smoke_alias_pty.py`（python `pty` 模块；`LC_ALL=zh_CN.UTF-8`）
- 日志：`smoke.log`（4/4 过；复跑幂等）

## 断言与结果

| # | 操作 | 断言 | 结果 |
| --- | --- | --- | --- |
| 1 | 键入 `/pl` | 补全菜单出现 `/plan`（别名可达，裁定 3） | ✅ |
| 2 | 提交 `/plan 用一句话确认你已进入规划模式` | 上行回显 `ⓘ 技能：socratic-plan（builtin）`（别名解析到全名技能，注入路径走通） | ✅ |
| 3 | 提交 `/debug` | 回显 `ⓘ 技能：systematic-debug` | ✅ |
| 4 | 提交 `/review` | fail-loud 歧义提示（code-review / pr-review），**未发起运行**（裁定 1=C） | ✅ |

## 排障记录（两处假阳性来源，供后人复用）

1. **pty 未设 winsize ⇒ 补全菜单不渲染**：`pty.fork()` 不带 `TIOCSWINSZ` 时列数为 0，
   菜单渲染退化 ⇒ `/plan` 字节不出现在输出流（`grep` 假阴性）。首次跑 ① FAIL 即此因，
   显式 `fcntl.ioctl(fd, TIOCSWINSZ, 24×80)` 后转 PASS。**与 #150/#172 脚本均设 winsize 的先例一致。**
2. **Ctrl-C 两步语义（M1 F2）踩坑**：提交后输入行已空 ⇒ 第一次 Ctrl-C 直接退出进程
   （EIO）。驱动脚本改用 Ctrl-U（`\x15`）清行，退出放末尾两步 Ctrl-C。

## 结论

别名机制端到端成立：补全可达（短名先于全名）、提交解析（`/plan` ⇒ `socratic-plan`）、
fail-loud（歧义名不猜）。Run 体内的模型响应需真实 provider，不在本次冒烟范围
（与 #150 T5 的「模型读并照做」属同一分层，注入面已实证）。
