# ADR-129：#223 收尾——运行时根目录收紧到 0700（daemon 端点不可被同机其他用户连）

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #223；ADR-123（Windows 回环 TCP 传输）

## 1. 背景（核实出来的事实，不是猜测）

ADR-123 §2.1 写「本轮不加鉴权（与 Unix 侧同口径——那边的 socket 也是 0600 由目录权限保护）」。
本轮**实测**（`ls -la ~/.soxbot/runtime/`）：

```
drwxr-xr-x  24 ... /Users/liangbo/.soxbot/          ← 0755
drwxr-xr-x  13 ... /Users/liangbo/.soxbot/runtime/  ← 0755
srwxr-xr-x   1 ... tui-10523.sock                   ← 0755
```

**所以 ADR-123 那句不准**：socket 不是 0600，目录也不是 0700 ⇒ **同机其他用户能连上 daemon**
（Unix socket 无鉴权；Windows 回环 TCP 也无鉴权）。这不是 Windows 特有的问题，但它是
「同一用户信任模型」这个假设被打破的地方，两边一起加固。

## 2. 裁定

`RuntimePaths::ensure_root()` 创建根目录后**收紧到 `0700`**（`harden_root_permissions`）：

- **Unix**：`set_permissions(root, 0o700)` ⇒ 非属主进不了 `~/.soxbot` ⇒ 下面的
  `runtime/`（socket / Windows 端口文件）都不可达。
- **Windows**：不做（没有 POSIX mode；`%USERPROFILE%` 本就是用户私有目录，ACL 由系统继承）。
- **失败不阻断启动**（`let _ =`，但打一行警告）：FAT/网络盘可能不支持 chmod——
  把启动搞崩比「权限没收紧」更糟；警告保留可诊断性。
- 这是**加固**不是**鉴权**：同机同用户仍可连（那本来就是允许的）。

## 3. 判据

`paths::tests::ensure_root_hardens_permissions_to_0700`（Unix）：`ensure_root()` 后
`metadata(root).mode() & 0o777 == 0o700`——**直接比对最终 mode**，不是只看「有没有设」
（否则设成 0755 也会过）。macOS 实测：`paths` 9 passed / 0 failed。

## 4. 不做 / 边界

- **没有加 token 鉴权**：那要改协议（`Handshake` 加字段或塞 `capabilities`）⇒ 属协议面
  变更，需单独裁定（本 ADR 不改协议）。
- **Windows 的目录 ACL** 未显式设置（依赖 `%USERPROFILE%` 的默认 ACL）。
- 同机**同用户**的其它进程仍可连（设计如此：TUI 与 daemon 就是同用户通信）。
- 实测只在 macOS 上；Linux 上同一 API 语义一致（未单跑）。
