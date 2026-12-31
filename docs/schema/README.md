# 数据 Schema（schema/）

存放数据模型、数据库 Schema、消息与配置 Schema。**待技术栈确定后填充。**

## 计划内容

| 路径 | 内容 |
| ------ | ------ |
| `data-model.md` | 领域模型与 ER 图（Mermaid `erDiagram`） |
| `database/` | 建表 DDL、索引设计、约束说明 |
| `database/sessions.md` | **已落地**：会话索引库 DDL（**v5**，含 `cwd` 工作区作用域、`project_memory` / `session_bindings`、`session_tombstones`）+ 迁移与回滚 |
| `migrations/` | 迁移说明：变更内容、兼容性、回滚步骤、数据修复脚本 |
| `messages/` | 消息/事件 Schema（含版本与兼容策略） |
| `messages/journal-message-v1.md` | **已落地**：会话 journal 消息（含多模态内容块；真相源 = `session/model.rs`） |
| `config/` | 配置项 Schema（键、类型、默认值、必填、敏感标记） |
| `config/images.md` | **已落地**：图像输入开关与体积/尺寸约束（镜像自 `tools/decode.rs`） |
| `config/compact.md` | **已落地**：上下文压缩参数化（#175：reserveTokens / keepRecentTokens / modelOverrides；镜像自 `runtime/config.rs`） |
| `config/auth-command.md` | **已落地**：`auth list\|check` 子命令输出契约与 exit code（#176 T2） |
| `config/models-api.md` | **已落地**：models.json `api` 枚举与各形态传输契约（#176 T3：azure-openai 现行；bedrock/vertex 已识别未实现 fail-loud） |
| `config/prompt-templates.md` | **已落地**：prompt 模板（#177 T1：markdown 即模板 + `$ARGS` + 填入输入框语义；优先级第四级） |
| `config/keybindings-json.md` | **已落地**：`keybindings.json` 键位自定义（#177 T2：键串→动作；覆盖先行、默认表兜底；fail-closed） |
| `config/decision.md` | **已落地**：决策模型段（decision-model：models.json `role: "decision"` + `decision.{model,high,mid,low}` 分层；旧 `jev` 段自动迁移；装配期 fail-open） |
| `config/tasks-board.md` | **已落地**：看板 task 文件 Schema（agent-autonomy-loop S1：`.soxbot/tasks/T-xxxx.md` frontmatter 键 / 三轴词表 / ID 计数器 / acceptance 守卫；镜像自 `core/src/tasks/`） |

## 硬性要求

1. 破坏性变更（删列、改类型、改语义）必须提供：迁移脚本、双写/灰度策略、回滚方案、数据校验查询。
2. 每个 Schema 变更必须在对应 Issue 中声明并经过 `issue-reviewer` 评审。
3. 敏感字段必须标注（加密、脱敏、访问控制要求），日志中禁止输出。
4. Schema 与代码保持一致：**除 `messages/` 外**以本目录为准，代码变更必须同步更新。
   **`messages/` 的例外**：协议**消息/事件** Schema 的**唯一真相源是 `proto/` 下的 `.proto`**（ADR-005 决策 1：Protobuf 为 schema 唯一真相源）⇒
   `messages/*.md` 是**可读镜像**，两者不一致时**以 `.proto` 为准**并须修复镜像（镜像头部必须写明该声明，见 `messages/protocol-v1.md`）。
5. 索引与约束变更必须给出对现有查询/写入性能的影响评估。
