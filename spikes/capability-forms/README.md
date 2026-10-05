# capability-forms spike（#123 · T2）

> **一次性验证 · 不入 workspace · 结论落 ADR 后整体丢弃**（#123 §0）。
> `spikes/` 不在 workspace 内 ⇒ **天然不计入覆盖率门禁**。

## 1. 这个 spike 要回答什么

业主 2026-10-05 的五条需求口径（#123 §1.0）把原「A/B/C 三选一」框架推翻了。收敛后的方向是
「**声明式 + 既有原子操作**」，于是本 spike 要验的不是「选哪条机制」，而是：

> **只用一份声明（用户不写逻辑代码），能不能让真实模型调起本机 app / CLI，
> 并且权限由用户声明、由 soxbot 前置围栏拦截？**

对应 #123 的 **AC-1**（骨干实验）与 **AC-2**（覆盖矩阵，待 T3）。

## 2. 怎么做的

soxbot 现状（本 spike 的出发点，均已核实）：

| 项 | 现状 | 证据 |
|---|---|---|
| 工具本体 | **编译期常量** `TOOL_TABLE`（13 项），用户不能经配置新增 | `crates/core/src/tools/registry.rs:359` |
| MCP 客户端（A 侧握手） | ✅ 已落地 | `McpPool::spawn_all` / `McpClient::initialize`（`crates/core/src/mcp.rs`） |
| **文件式声明（C 侧）** | ❌ **未实现** | MCP 只能 `--mcp name=path`（`crates/cli/src/main.rs:220`）；`mcp.json` 仍是目标态 |

⇒ 本 spike **不碰 workspace**，而是给缺失的 **C 侧打一个通用桩**：

```
decl/capabilities.toml   ← 用户写的东西（声明：命令 + 参数 + 权限）
        │
        ▼
runner/capability_runner.py   ← 通用引擎（写一次）：声明 → MCP 工具 + 前置围栏 + 执行
        │  JSONL/stdio（MCP 2024-11-05）
        ▼
soxbot --mcp cap=<runner>     ← **既有**通道，零改动
        │
        ▼
真实模型 ── tool_call ──▶ /usr/bin/say · /usr/bin/osascript · /bin/cat · /usr/bin/curl
```

**为什么用 MCP 做桩**：它证明「声明式」这条路**不需要新协议、不需要内嵌脚本引擎**——
现有 MCP 通道 + 一份声明就够。真正该做的是把桩的职责**内化进 workspace**（改动量见 #123 MR-1.2）。

## 3. 目录

| 路径 | 内容 |
|---|---|
| `decl/capabilities.toml` | **声明文件（提案格式）**：5 个能力（4 正例 + 1 sudo 负例） |
| `runner/capability_runner.py` | 通用 runner：读声明 → 暴露 MCP 工具 → **前置围栏** → 执行 |
| `harness/probe.py` | 围栏探针（**不经模型**，直驱动 JSONL 协议）→ `evidence/probe.md` |
| `harness/e2e.sh` | 真实模型端到端（AC-1）→ `evidence/e2e.md` |
| `evidence/` | 证据（小体积，入 git）；`runner.log` 由 runner 追加 |

## 4. 围栏（对应 #123 §4.2 五维）

**声明之外一律拒**，且拒绝理由是 fail-loud 回传的（不静默放行）：

| 维度 | 规则 | 拒绝时 |
|---|---|---|
| `exec` | 命令**绝对路径**（`realpath` 后）必须在白名单内 | 拒 + 列出白名单 |
| `sudo` | 命令 basename 为 `sudo`/`doas` ⇒ 必须 `perms.sudo = true` | 拒（缺省不许提权） |
| `read_dirs` / `write_dirs` | 参数中 `~` 或 `/` 开头的路径必须落在白名单目录之下 | 拒 + 列出白名单 |
| `net` | 网络命令（`curl`/`wget`）的 URL 主机必须在白名单内；**识别不出主机的网络命令 fail-closed 拒** | 拒 + 列出白名单 |
| `env` | 子进程环境只保留 `PATH` + 白名单项，其余一律剥离 | — |

## 5. 已验结论

### 5.1 AC-1 达成 ✅

真实模型（`deepseek-v4.1-flash` @ `jingyuan`）**仅凭声明**调起了 `~/Documents`（**沙箱外**）的文件读取
并原样返回内容。workspace **零改动**。证据：`evidence/e2e.md`。

### 5.2 围栏机械验真 8/8 ✅

`python3 harness/probe.py` ⇒ 8 例全符预期（4 allow / 4 deny）。证据：`evidence/probe.md`。

### 5.3 本 spike 自己抓到的缺陷（2 条）

| # | 缺陷 | 性质 | 状态 |
|---|---|---|---|
| 1 | **围栏用 `expand()` 判定，但下发执行的 argv 没展开 `~`** —— 面板按展开后判、命令却收到字面 `~/...`（`cat: No such file or directory`） | 本 spike 桩的实现缺陷（**不对称**） | **已修**（`run_cap` 执行前展开 `~`）；E2E 复跑通过 |
| 2 | `-p` 的**交付契约「① 结论」把模型前言一并吞入**（例：`① 结论：I'll read that file as requested.文件内容原样如下：…`） | **soxbot workspace 侧缺陷**，**超出本 spike 范围** | **仅记录**，未改代码；待业主决定是否立案 |

## 6. 复现

```bash
cd spikes/capability-forms

# ① 围栏探针（不需要模型 / API key）
printf 'demo\n' > ~/Documents/soxbot-spike-demo.txt
python3 harness/probe.py            # 期望：8 例，不符预期 0 例

# ② 真实模型端到端（需要 target/release/soxbot + JINGYUAN_API_KEY）
bash harness/e2e.sh
```

## 7. 与 #123 的关系

- 本目录服务于 **T2**（搭建 + 骨干实验）；**T3** 起在其上加 F-1～F-7 覆盖度试验与 MR 采数。
- **MR-1.2（改动成本）注意**：本 spike 不碰 workspace，故「workspace 净新增行数」是**估算**而非实测
  （方法：逐文件列出需改函数 + 行数估）。若业主需要**实测**，须另批「在一次性分支上实现并 `git diff --stat`」。
