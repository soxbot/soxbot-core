# tests/e2e/ —— 端到端用例登记（T13，#85）

入口：`scripts/e2e.sh`（无参=自检；`--real`=真云执行，需 `SOXBOT_API_KEY`）。
每用例独立 `SOXBOT_HOME` 隔离；非交互一律 `-a` 显式（§4.12），**不管道应答**。

| 用例 | TC | 判据 | 断言 |
|---|---|---|---|
| `case-tc-ac7-2-init-usable.sh` | TC-AC7-2 | `--init` 后**按生成配置**直接完成最小对话，无需手工编辑 | 退出码 0 + 契约标记 ① 在位 |
| `case-file-edit-diff.sh` | AC-10/§4.11 委托形态 | 真实委托：改文件 + 跑命令 | `E2E_ASSERT_FILE_DIFF`：目标文件 diff 命中 + 契约在位 |
| `case-tc-ac12-mock-hang.sh` | TC-AC12-1（#152） | mock 异常网关（banner）四面一致：`-p`/`--mode json`/`--mode rpc`/TUI-PTY | 四面预算内终态（无「无终态驻留」）；契约 ①/③ 含 banner 摘要；TUI 重试提示（AC-6）；对端连接计数 == 4 面 × 4 |
| `case-adr030-provenance.sh` | ADR-030（provenance） | mock tool-call provider + 真实 soxbot `-p`/`-a`：工具结果在 wire body 包边界、user 不包 | 第 2 请求（`Role::Tool`）body 含边界哨兵 + 原文；第 1 请求（`Role::User`）不含边界 |
| `case-tc5-bg-wake.sh` | ADR-031 TC-5（bash_bg 唤醒） | mock bg-task provider + 真实 soxbot `-p`/`-a`：agent 调 `bash_bg`（sleep 2）后台启动，不阻塞回合 | 退出码 0 + 总耗时 < 2s（不阻塞）+ 第 2 请求 body 含 `bg-` task_id |
| `case-tui-fullscreen-vt100.sh` | 方案A item 4（fullscreen E2E；ADR-024 D-60） | mock canned provider + 真实 soxbot TUI（缺省 fullscreen；PTY 钉死 24×80 + `LC_ALL` 钉 zh）；`vt100-replay.py` 把备用屏字节流回放成屏幕文本 | 协议面 `?1049h`/`?1049l` + 自绘屏最终帧（用户回显 / 思考头行 / 正文 / 交付契约 / 状态栏）+ 退出 dump 转录含正文（8 断言） |
| `case-render-gallery.sh` | 渲染画廊（业主 2026-10-28：每种段落真实渲染一遍供人眼验证） | `soxbot --render-gallery` 纯 stdout 直出：18 节 fixture 走真实 `TuiDocument` 管道（markdown 全结构 / 思考两态 / user / 12 类工具名 / 三态矩阵 / D-61 间距） | 18 分节头连续 + 各节锚点 + 默认档 ≡ NO_COLOR 逐字节 + 零真彩/背景码 + `--color` 豁免档有色 + 行宽 ≤82（剥 ESC 计列）（16 断言） |

**真机走查**（TC-AC6-1/2、并发客户端、验收评级）：`docs/design/e2e-walkthrough.md`。
