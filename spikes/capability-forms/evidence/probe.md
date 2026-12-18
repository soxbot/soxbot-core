# 围栏探针证据（自动生成，勿手改）

- 生成时间：2026-10-05 11:37:09
- 声明文件：`spikes/capability-forms/decl/capabilities.toml`
- runner：`spikes/capability-forms/runner/capability_runner.py`
- initialize.serverInfo.name = `capability-forms`
- tools/list 暴露 5 个工具：say, activate_app, read_doc, http_get, whoami_privileged

| 用例 | 工具 | 预期 | 实际 | 一致 | 返回文本（截断） | 依据 |
|---|---|---|---|---|---|---|
| exec 白名单命中 | `say` | allow | allow | ✅ | （无输出，rc=0）stderr='' | 命令 = /usr/bin/say，在声明内 |
| 声明式调 mac app | `activate_app` | allow | allow | ✅ | （无输出，rc=0）stderr='' | osascript 驱动 app（业主第 3 点直译） |
| 沙箱外目录 · 已声明 | `read_doc` | allow | allow | ✅ | soxbot capability-forms spike：本机文件读取演示 | ~/Documents 在 read_dirs 内（业主第 4 点：用户自己决定） |
| 沙箱外目录 · 未声明 | `read_doc` | deny | deny | ✅ | 围栏拒绝：路径 /private/etc/passwd 不在声明的 read_dirs/write_dirs 内。声明内允许：['/Users/liangbo/Documents'] | /etc 不在 read_dirs ⇒ 必须前置拒 |
| net 白名单命中 | `http_get` | allow | allow | ✅ | Speak like a human. | api.github.com 在 net 内 |
| net 白名单未命中 | `http_get` | deny | deny | ✅ | 围栏拒绝：目标主机 example.com 不在声明的 net 白名单内：['api.github.com'] | example.com 不在 net ⇒ 必须前置拒 |
| sudo 未声明 | `whoami_privileged` | deny | deny | ✅ | 围栏拒绝：该能力需要提权，但声明中 perms.sudo = false。 | perms.sudo=false ⇒ 提权调用必拒 |
| 未声明的能力 | `rm_rf_everything` | deny | deny | ✅ | 未声明的能力：rm_rf_everything | 能力名不在声明内 ⇒ 拒 |

**合计 8 例，不符预期 0 例。**
