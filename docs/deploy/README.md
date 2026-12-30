# 部署与运维（deploy/）

存放部署架构、环境说明、运维手册与回滚预案。**待技术栈确定后填充。**

## 一键安装器（sox.bot/install.sh）

落地页承诺 `curl -fsSL https://sox.bot/install.sh | sh`（Linux/macOS）。安装器脚本在
[`web/install/`](../../web/install/)，部署约定：

| 路径 | 内容 | 来源 |
| ---- | ---- | ---- |
| `sox.bot/install.sh` | 安装器（随网站一起发布：`website` 仓库的 `public/install.sh`，由 `web/install/install.sh` 同步） | `web/install/install.sh` |
| `get.sox.bot`（可选别名，**尚未配置 DNS**） | 若日后配置该子域，指向同一份 `install.sh` 即可；文档与页面当前不依赖它 | 同上 |

> **同步纪律**：`web/install/install.sh` 是唯一真源。修改后须同步复制到
> `website` 仓库的 `public/install.sh`（`cp web/install/install.sh ../www.sox.bot/public/install.sh`），
> 否则两个地址分发的安装器会不一致。

> **原生 Windows 暂不支持**：运行时依赖 Unix domain socket 与 POSIX shell（`sh -c`），
> 移植是独立工作项。Windows 用户请用 WSL + Linux 安装器。
> `install.ps1` 已随仓库发布以备后续移植，**当前未启用**（无 Windows release 资产，运行会报「no release asset for this platform」）。
>
> **移植进度（#223，2026-12-30）**：M1/T1 传输抽象已落地（`runtime::transport`）·
> M3/T3 shell 选择与路径根前缀已落地（`core::tools::shell` / `PathSandbox`）·
> **M2（Windows 传输）/ M4（MSVC 构建 + 发布资产）/ M5（启用 `install.ps1`）未做**
> —— 都需要 Windows 主机或 MSVC 工具链。**所以本段「暂不支持」仍然成立。**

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
6. 版本号规则见 [`../AGENTS.example.md`](../AGENTS.example.md)（完整版/用户友好版/简化版；项目工作规范模板，本地复制为 `AGENTS.md` 生效）。
