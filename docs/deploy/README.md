# 部署与运维（deploy/）

存放部署架构、环境说明、运维手册与回滚预案。**待技术栈确定后填充。**

## 一键安装器（sox.bot/install.sh）

落地页承诺 `curl -fsSL https://sox.bot/install.sh | sh`（Linux/macOS）。安装器脚本在
[`web/install/`](../../web/install/)，部署约定：

| 路径 | 内容 | 来源 |
| ---- | ---- | ---- |
| `sox.bot/install.sh` | 安装器（随网站一起发布：`website` 仓库的 `public/install.sh`，由 `web/install/install.sh` 同步） | `web/install/install.sh` |
| `sox.bot/install.ps1` | Windows 安装器（同上：`website` 仓库的 `public/install.ps1`，由 `web/install/install.ps1` 同步） | `web/install/install.ps1` |
| `get.sox.bot`（可选别名，**尚未配置 DNS**） | 若日后配置该子域，指向同一份 `install.sh` 即可；文档与页面当前不依赖它 | 同上 |

> **同步纪律**：`web/install/install.sh`（与 `.ps1`）是唯一真源。修改后须同步复制到
> `website` 仓库的 `public/`（`cp web/install/install.sh ../www.sox.bot/public/install.sh`；
> `.ps1` 同理），否则两个地址分发的安装器会不一致。

> **原生 Windows 支持状态（#223，2026-12-30 更新）**：**构建 + 打包 + 安装器已打通**——
> M1/T1 传输抽象 · M2 Windows 传输（回环 TCP + 端点端口文件）· M3 shell 选择与路径根前缀 ·
> M4 MSVC 构建 + 发布资产（`scripts/build-windows-release.sh` → `soxbot-x86_64-pc-windows-msvc.zip`
> + `SHA256SUMS.txt`）· M5 `install.ps1` **已启用**。
>
> 实测（Windows 11 x64 / MSVC / Rust 1.96.0）：`cargo build --release --workspace` exit 0 ·
> `soxbot.exe --version` → `soxbot 0.13.0-8ed499c5` · `runtime start` + `runtime status` → `running` ·
> `-p "say hi"` → 端到端跑通 · shell 工具真跑（PowerShell）· 打包两次 SHA-256 一致。
>
> **一键安装已端到端实测**（AC-2，ADR-130）：干净 Windows 上
> `irm https://sox.bot/install.ps1 | iex` → 解析 latest `v0.13.0` → 下载 →
> `checksum OK` → `%LOCALAPPDATA%\soxbot\soxbot.exe` → 用户 PATH 追加 →
> `soxbot --version` = `soxbot 0.13.0-8ed499c5`（rc=0）。
> 注意：该 Windows 资产的构建基线是 `8ed499c5` 而非 tag `v0.13.0`（Windows 移植落地在 tag 之后），
> 详见 ADR-130 §3.1。
>
> **仍未覆盖**（如实登记）：ARM64 资产未产出 ·
> 回环 TCP 传输**无 token 鉴权**（已把 `~/.soxbot` 收紧到 0700 ⇒ 同机其他用户进不去，ADR-129）· Windows 上有 12 个 cli 测试因平台语义差异被跳过。

- 安装器**下载 GitHub Release 二进制**（`soxbot-<arch>-<os>.tar.gz`），
  按 `SHA256SUMS.txt` 校验后装入 PATH——不从源码构建、不要求 Rust 工具链。
  （源码构建版安装器是 [`scripts/install.sh`](../../scripts/install.sh)，面向开发者，二者不同。）
- 发布新版本时：打 tag → GitHub Release 附 `SHA256SUMS.txt`（含每个资产的 SHA-256）
  → 安装器自动取 `releases/latest`，无需改动。
- 环境变量：`SOXBOT_VERSION`（锁定版本）、`SOXBOT_INSTALL_DIR`（覆盖安装目录）。

## 计划内容

| 路径 | 内容 |
| ------ | ------ |
| `environments.md` | 环境矩阵（dev/staging/prod）：入口、依赖、凭据来源、差异说明 |
| `deployment.md` | 部署流程：构建、配置、启动、健康检查、灰度与发布步骤 |
| `rollback.md` | 回滚预案：触发条件、步骤、验证、数据兼容处理 |
| `operations.md` | 日常运维：启停、扩容、备份恢复、常见故障处置 |
| `observability.md` | 日志/指标/追踪规范、关键 SLI/SLO、告警阈值与处置流程 |
| `security.md` | 密钥管理、最小权限、网络与访问控制、审计要求 |
| `testing/` | 门禁与测试的执行环境说明（真机/模拟器矩阵、性能基线） |

## 硬性要求

1. **禁止使用 GitHub Actions 或任何托管 CI pipeline**；门禁与流水线只能由本地脚本或自建 runner 执行。
2. 所有发布必须可回滚；回滚步骤必须被实际演练或至少给出可复现命令。
3. 配置必须可外置（环境变量/配置文件），禁止硬编码环境相关值。
4. 每个服务的启动必须伴随健康检查与就绪检查。
5. 运维手册必须"照做即可"：命令可直接复制执行，含预期输出。
6. 版本号规则见 [`../AGENTS.example.md`](../../AGENTS.example.md)（完整版/用户友好版/简化版；项目工作规范模板，本地复制为 `AGENTS.md` 生效）。
