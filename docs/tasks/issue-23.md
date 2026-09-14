# Issue #23 任务文档（本地真相源，R5）

对应 Issue：**#23**「`.standard-version` 在全新安装路径记录不存在的 `backup_dir`」。
发现载体：Epic #7 批 3（真实安装 `~/.pi/agent` 时）；属 **Q9**（清单与事实不一致）同类。

## 承载表

| id | 内容 | 覆盖方式 | TC | 证据 |
| --- | --- | --- | --- | --- |
| A1 | `sync-standard.sh`：`backup_used` 门控 —— 仅在**确有内容**时记 `backup_dir`，否则记空值 + `backup_note=本次无需备份…` | 已实现（+TC） | TC-23-1 / AC-BK-1 | 本 PR：`scripts/sync-standard.sh`（清单 410-415 行、摘要 429-433 行条件化） |
| A2 | 摘要与清单**口径一致**：未创建备份目录时不得声称「备份: &lt;路径&gt;」 | 已实现（+TC） | TC-23-3 / AC-BK-3 | 实测：全新安装摘要为「本次无需备份（无文件被覆盖）」；`grep -c '备份: .'` = 0 |
| A3 | `docs/agents/standard-sync.md` §5 的溯源清单 / 备份 / 回滚三处语义对齐（`backup_dir` 可为空） | 已实现（+TC） | — | 本 PR 该文件 +7/−1 |
| A4 | **防恒真负例**（AC-BK-4）：人为构造悬空 `backup_dir` 的 manifest → 「所记目录必须存在」的判定须**非 0** | 已实现（+TC） | TC-23-4 | 实测悬空场景判定 = **1** |

## 证据

**TDD（先红后绿）**：`71b9f11`（仅加测试）= `passed=83 failed=2`（TC-23-1 全新安装记悬空、TC-23-3 摘要虚称）；
`cd43953`（实现后）= **`passed=85 failed=0`**。

**AC 实测**（主 Agent 独立逐字重跑，非采信实现者回执）：

```text
AC-BK-1 全新安装        → BK1=0；清单 backup_dir=（空）+ backup_note=…；摘要「本次无需备份」；悬空路径出现 0 次
AC-BK-2 覆盖场景        → BK2=0；所记目录存在、含被覆盖的 roles.md 副本、2 文件；摘要路径确实存在
AC-BK-3 摘要与清单一致   → 未创建备份时摘要不含「备份: <路径>」
AC-BK-4 防恒真负例      → 悬空 manifest 判定 = 1（非 0）
back-compat            → --dry-run 不写盘 ✓｜--list-orphans 只读 ✓｜--uninstall 清空标准文件 ✓
回归                    → 隔离模式 `run-epic7-acs.sh --write-real-home --no-sessions` = passed=20 failed=0 skipped=3
```

## 排除项（本 Issue 不含，如实登记）

| 项 | 理由 |
| --- | --- |
| 同秒 + 同 PID 的备份目录名碰撞 | 属 #8 的 m1 范畴（现有 `$$` 已缓解同秒多次同步），**不在本 Issue 范围** |
| 备份**机制**本身的其他语义（何时备份、备份哪些、`--allow-dirty` 等） | 本 Issue 只改**记录语义**，机制未动（diff 可核） |
| 真实 `~/.pi/agent` 的同步 | 本 PR 改了**映射内**文档 → 由主 Agent 在**合并后**统一 resync（§6 的终态要求） |
