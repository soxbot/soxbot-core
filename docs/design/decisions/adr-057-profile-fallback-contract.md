# ADR-057：S5 profile/fallback 声明与 models sync 的契约兼容说明

- 状态：Accepted（2026-12-10）
- 关联：`docs/tasks/backlog-agent-autonomy-loop.md`（S5）、ADR-056（同判例先例）

## 背景

S5 切片（profile/fallback + models sync）触及契约面（models.json schema 扩展、
task frontmatter 新键、新 CLI 子命令），按 L2 准入要求补本兼容说明。

## 契约面清单与兼容性

1. **models.json 新增可选 `profiles` 表**（与 `providers` 平级；本切片未启用加载接线，
   声明层先行）：`{ "profiles": { "<名>": { "provider": "...", "model": "...",
   "temperature": "…", "maxTokens": n, "fallback": ["…"] } } }`。
   兼容性：**只增不改**——不声明 `profiles` 时 models.json 逐字节不变仍有效；
   解析器对未知顶层键的容忍度不受影响（`profiles` 不会被旧代码读取）。
2. **task frontmatter 新增可选 `profile` 键**：旧 task 文件（无此键）解析行为
   逐字节不变；新键出现时按 S5 语义解析（未声明引用 ⇒ fail-loud）。
3. **`models sync` 新子命令**：纯新增命令面，不改变任何既有命令行为；
   无网络时 fail-closed（exit 1 + 明确错误），不产出半个文件。
4. **help golden 更新**：`--url`/`--out`/`models sync` 登记进总览帮助——
   AC-10 冻结的是「中文帮助与声明行为一致」，新增命令属合法基线演进，
   golden 与实现同提交更新。

## 兼容性结论

全部为**只增不改**：旧配置、旧 task 文件、旧调用点零迁移零变化；
新能力全部 opt-in（声明 profile 才生效）。
