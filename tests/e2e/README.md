# tests/e2e/ —— 端到端用例登记（T13，#85）

入口：`scripts/e2e.sh`（无参=自检；`--real`=真云执行，需 `SOXBOT_API_KEY`）。
每用例独立 `SOXBOT_HOME` 隔离；非交互一律 `-a` 显式（§4.12），**不管道应答**。

| 用例 | TC | 判据 | 断言 |
|---|---|---|---|
| `case-tc-ac7-2-init-usable.sh` | TC-AC7-2 | `--init` 后**按生成配置**直接完成最小对话，无需手工编辑 | 退出码 0 + 契约标记 ① 在位 |
| `case-file-edit-diff.sh` | AC-10/§4.11 委托形态 | 真实委托：改文件 + 跑命令 | `E2E_ASSERT_FILE_DIFF`：目标文件 diff 命中 + 契约在位 |

**真机走查**（TC-AC6-1/2、并发客户端、验收评级）：`docs/design/e2e-walkthrough.md`。
