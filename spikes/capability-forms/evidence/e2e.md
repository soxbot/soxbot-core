# 真实模型端到端证据（AC-1）

- 生成时间：2026-10-05 11:36:54
- 二进制：`soxbot 0.3.0`
- 调用：`soxbot -p "<prompt>" --mcp cap=/Users/liangbo/Development/onedotnet/sox.bot/spikes/capability-forms/runner/capability_runner.py --approval-policy auto`
- **注意**：workspace 未改一行代码；能力全部来自声明文件 + 通用 runner 桩。

## 模型侧输出

```text
I'll read that file using the specified path.读取成功。文件内容（原样）：

```
soxbot capability-forms spike：本机文件读取演示
```

补充说明：`mcp_cap_read_doc` 走的是围栏内声明的 `~/Documents` 读取白名单（执行 `/bin/cat`），路径按你要求原样传了 `~/Documents/soxbot-spike-demo.txt`，未替换为绝对路径。
── 交付契约 ──
① 结论：I'll read that file using the specified path.读取成功。文件内容（原样）：
② 产物：（无产物）
③ 未完成/风险：（无）

```

## runner 侧日志（证明调用真的到了 runner 并被围栏放行）

```text
=== runner 启动 :: decl=/Users/liangbo/Development/onedotnet/sox.bot/spikes/capability-forms/decl/capabilities.toml :: 5 个能力 = ['activate_app', 'http_get', 'read_doc', 'say', 'whoami_privileged']
[ALLOW] read_doc argv=['/bin/cat', '/Users/liangbo/Documents/soxbot-spike-demo.txt'] rc=0
```
