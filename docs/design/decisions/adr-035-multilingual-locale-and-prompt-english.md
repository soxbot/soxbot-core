# ADR-035：多语言（locale 判定 + prompt 面统一英文 + `lang` 覆盖）

- 状态：`accepted`（2026-10-21 业主裁定：①token 口径修法选 A ②判定链认可但须覆盖 Linux/Windows ③第一刀只做 prompt 面，UI 文案另立 Issue）
- 日期：2026-10-21
- 关联：Epic #3 §4.4（六层装配）、[ADR-023](adr-023-tui-presentation-fidelity.md)（D-24 = 本文顺带修的 footer 口径）、
  [ADR-032](adr-032-context-compaction.md)（压缩模板同属 prompt 面）、[ADR-034](adr-034-skill-progressive-disclosure.md)（层 4 索引的 description 同属 prompt 面）、
  pi `dist/core/system-prompt.js`、Claude Code 的系统提示语种策略

## 1. 背景

仓库内 prompt 面（基座提示 / 能力段 / 角色段 / 技能段 / 压缩模板 / 工具描述 / 6 个内置 SKILL.md）
此前**全中文写死**，与「用户用什么语言提问」无关。三个后果：

1. **中文模板把非中文会话拉回中文**——prompt 本身就是最强的语种暗示，用户用英文提问仍会被中文回答；
2. **无 locale 感知**：不读 `LC_ALL` / `LANG` / 平台设置，也没有用户可显式指定的开关；
3. **无「按用户输入语言回答」的显式指令**，模型在这件事上没有明确行为约束。

同时发现并顺带修正一个**口径缺陷**（见 §6）：footer 的 `pct%/窗口` 用了「跨轮累计计费量」做分子，
实测 `125.9%/1.0M`——必然 >100%，且 80%/95% 告警恒亮。

## 2. 决策

### 2.1 语言判定链（`core::i18n`）

优先级（高 → 低），**列表外一律回落 `en`**：

| 优先级 | 来源 | 说明 |
| --- | --- | --- |
| ① | `config.lang` | 用户经 `/settings` / `sox config set lang <v>` 显式覆盖；**最高** |
| ② | `LC_ALL` | POSIX 标准的最强环境变量 |
| ③ | `LC_MESSAGES` | 次之 |
| ④ | `LANG` | 最弱的环境变量 |
| ⑤ | 平台探测 | macOS `defaults read -g AppleLocale` / Windows `GetUserDefaultLocaleName`（经 `powershell`）。**只读、失败静默跳过** |
| ⑥ | `en` | 全未命中 ⇒ 确定性回落 |

值域 `zh` / `en` / `ja`；解析容忍真实世界形态（`zh_CN.UTF-8`、`zh-Hans-CN`、`ja_JP@mod`、
大小写与 `-`/`_` 差异）；`C` / `POSIX` **视作 `en`**（语义上就是「无本地化」）。

**边界（诚实登记）**：

- **Linux/BSD 只读环境变量**，**不读** `/etc/locale.conf`——那是**系统默认**而非**会话选择**，
  读它会把「这台机器装的是 zh_CN」误判成「用户要说中文」；
- macOS 的 `LANG` 常为空（Terminal 默认不导出）⇒ 故补 `AppleLocale`；Windows 同理补用户默认 locale；
- 平台探测失败 ⇒ 静默跳过（探测是**尽力而为**，不 fail-loud），最终回落 `en`。

### 2.2 prompt 面统一英文（**不做三份平行 prompt**）

**决策**：基座提示 / 能力段 / 角色段 / 技能段 / 压缩模板 / 工具描述 / 内置 SKILL.md
**只有英文一份**，不按语言翻译。

**理由**：

1. **缓存前缀**：本仓缓存判据是前缀 byte-identical（TC-AC3-2）。三份平行 prompt 会让
   语言切换时**整个前缀失效**，且三份文案必然漂移（改一处漏两处）；
2. **指令遵循**：英文是模型指令遵循最稳的基线（也是 pi / Claude Code 的实际选择）；
3. **维护成本**：一份文案 + 一条语言指令 ≪ 三份平行文案 + 三条同步纪律。

**多语言由「一条指令」承担**（基座提示末段 `## Language`）：

> Reply in the language the user writes in. If the user writes Chinese, answer in Chinese;
> if Japanese, answer in Japanese; if English, answer in English. Switch language immediately
> when the user switches. If a message carries no language signal (a bare path, a single command,
> a one-word acknowledgement), default to `<生效语言>`. Keep code, identifiers, file paths,
> shell commands, and error messages verbatim — do not translate them.

★ 末句的 `<生效语言>` 是 `config.lang` / locale 判定的**唯一落点**——没有它，`lang` 就只是个
界面字符串。其余字节在三种取值下**完全一致**（有测试钉死），故语言选择**不是**前缀漂移源。

### 2.3 `lang` 覆盖面

- `config.json` 新增 `lang`（`zh`/`en`/`ja`，缺省 `None` = 不覆盖）；
- **写入即 fail-closed**：`sox config set lang fr` 直接报错并列值域（不静默存脏值）；
  手改配置留下脏值时由判定链回落 `en`，且 `/settings` **显式标注**「值不在值域 ⇒ 已回落 en」；
- `/settings` 的 `lang` 行同时给**生效值 + 判定来源**（`config.lang` / `LC_ALL` / … / 回落）
  ——只给值不给出处，用户无法判断「凭什么给我英文」。

### 2.4 范围切分（业主裁定 ③）

**第一刀（本 ADR）**：语言判定链 + prompt 全面英文化 + 「按用户输入语言回答」+ `config.lang`。

**第二刀（另立 Issue，#169，不在本文范围）**：TUI **界面文案** i18n（斜杠命令描述、状态行、
`/settings` 输出、错误文案）。非测试代码含 CJK 字符串的规模，**立案时**（`7c8e2b3` 树、
初版扫描器 `2a95a98`）实测为 **1285 行**（`core 431 / cli 524 / runtime 264 / shell-tui 51 / protocol 6`）；
本文初稿记的「**947 行**（core 443 / cli 245 / …）」是**早期人工粗测、未复核的错误数字**，
特此更正（更正过程见 ADR-037）。
该面是独立子系统（文案表 + 键 + 回退），不属轻轨一次能收口的量。

### 2.5 已知未覆盖面（**诚实登记，勿当已做**）

第一刀改的是**「告诉模型怎么做的文字」**（system prompt 各层 + 工具**描述/schema**）。
以下**仍是中文**，且其中一部分**会进入模型上下文**：

| 面 | 现状 | 是否进模型上下文 | 归属 |
| --- | --- | --- | --- |
| 工具**返回**文本（`fs_write` 的「已写入」、错误信息「工具错误」、截断尾注、`bash_bg` 启动提示…） | 中文 | **是**（作 tool result） | 第二刀 |
| 压缩**摘要正文**（模型按模板产出） | 取决于模型；模板已英文、段头固定英文 | 是 | 已尽量收口（段头/标记英文） |
| TUI 界面（命令描述/状态行/`/settings` 输出） | 中文 | 否 | 第二刀 |
| `AGENTS.md` 等**项目上下文** | 中文（项目自撰） | 是 | **不在本仓职权内**（用户自己的文件） |

★ 判断口径：**「指令」英文、「数据/反馈」暂留中文**。模型被英文指令约束行为，
但看到的工具反馈仍是中文——这**不影响**「按用户输入语言作答」，只是反馈语种与指令语种
不一致。第二刀把反馈面也纳入文案表后即可收敛。

## 3. 实现落点

| 面 | 文件 | 变化 |
| --- | --- | --- |
| 判定链 | `crates/core/src/i18n.rs`（新） | `Lang` / `EnvSource` / `Resolved` / `Source` / `detect_platform_locale` / `language_directive` |
| 基座提示 | `crates/core/src/prompt/builtin.rs` | 全英文 + `## Language` 段；`base_prompt(lang)`；版本 v5→**v6** |
| 装配 | `crates/core/src/prompt/assembly.rs` | 能力段/角色段/上下文段/注记全英文；`AssemblyConfig.lang`；黄金快照重打 |
| 技能段 | `crates/core/src/prompt/skills.rs` | 段头与指引全英文 |
| 工具描述 | `crates/core/src/tools/registry.rs` | 14 个 `description` + 全部 schema 参数说明全英文 |
| 压缩 | `crates/core/src/agent/compact.rs` | 模板全英文；`SUMMARY_MARKER = "[conversation summary]"` |
| 压缩标记 | `crates/core/src/session/store.rs` | 复用 `SUMMARY_MARKER`（单一真源，防两处漂移） |
| 内置技能 | `crates/core/skills/*/SKILL.md` | 6 项全文英文 + frontmatter description 英文 |
| 配置 | `crates/runtime/src/config.rs` | `lang` 字段 + `validate` 值域 + `known_keys` + `json_schema` |
| 装配贯通 | `crates/runtime/src/run.rs` | `run_once` 解析 `config.lang` 并传入装配；`/view-prompt` 同源 |
| `/settings` | `crates/cli/src/tui_session.rs` | `lang` 行（生效值 + 来源 + 值域） |

## 4. 验证

- `i18n::tests`：值域解析（真实 locale 形态）/ 列表外回落 / 判定链优先级逐级 /
  非法 `config` 值留痕 / 环境变量不支持语言**不阻断**判定链 / `C`·`POSIX` = `en`；
- `assembly::tests::t173_lang_only_changes_the_language_default_sentence`：
  三种取值除该句外**逐字节相同**（结构不变 ⇒ 不是前缀漂移源）；
- `assembly::tests::t173_builtin_prompt_layers_are_ascii_english`：内置段**零 CJK**
  （防「忘了翻译」回归——这条会当场抓住任何漏网的中文）；
- `assembly::tests::golden_prefix_literal_snapshot`：v6 前缀字面量钉死；
- `config::tests::t173_lang_*`：值域 fail-closed + 已知键 + schema enum；
- `tui_session::tests::t173_settings_shows_lang_with_source`：只给值不给出处即红。

## 5. 后果

- **正面**：模型行为层面支持 zh/en/ja 三语；`lang` 可覆盖 locale 且来源可核；
  prompt 单一份 ⇒ 前缀缓存与文案一致性都更稳；顺带修掉 footer 口径缺陷（§6）。
- **负面 / 代价**：中文用户在**界面**（斜杠命令描述、`/settings` 输出）仍是中文——
  界面 i18n 属第二刀；prompt 英文化后，中文用户读 `/view-prompt` 会看到英文
  （这是**刻意的**：prompt 是给模型看的，不是给用户看的）。
- **待验证**：平台探测在真实 Linux/Windows 机器上的取值（本机 macOS 已实测 `AppleLocale` 路径；
  Linux 只有环境变量路径，Windows 的 `powershell` 分支未在真机跑过——已登记为已知未验证项）。

## 6. 顺带修正：footer 上下文占用口径（ADR-023 D-24）

`RunEvent::Usage.used` 原为**跨轮累计计费量**（各轮 input+output 之和），却被当作
`pct = used / context_window` 的分子 ⇒ 必然 >100%（业主实测 `125.9%/1.0M`），
且 80%/95% 阈值告警**恒亮**。属**口径错配**（两个量纲不同的量相除），非数据不准。

**修法（业主裁定 A）**：`used` 改为**最近一轮请求的上下文占用**（provider 真值优先，
无真值 ⇒ 轮首估算），口径对齐 pi `getContextUsage`（**不跨轮累加**）；累计量只喂
footer 的 `↑in ↓out` 计数段。`cumulative_real` 与其两个分项冗余，已删除。

判定：新增测试断言 `used <= limit` 恒成立（跨轮累加的错误特征即破此不变量）。

## 7. 替代方案

| 方案 | 否决理由 |
| --- | --- |
| 三份平行 prompt（zh/en/ja 各一份） | 缓存前缀在语言切换时整体失效；三份文案必然漂移；维护成本 ×3 |
| prompt 跟随 locale 翻译（运行时拼） | 同上，且引入运行时依赖与不确定性 |
| 界面文案一并做（一刀切） | 1400+ 行 CJK 生产字符串 = 独立子系统（文案表 + 键 + 回退），轻轨一次收口必然糊 |
| 读 `/etc/locale.conf` 做 Linux 探测 | 那是**系统默认**而非**会话选择**，会把机器配置误判成用户意图 |
| 保留累计口径、只改文案（ADR-023 方案 B） | 等于承认「上下文占用」这个指标位不存在，且 80%/95% 告警失去意义 |
