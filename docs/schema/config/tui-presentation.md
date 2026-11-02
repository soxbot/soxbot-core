# 配置 Schema：TUI 呈现（`tuiMode` / `fullscreenScrollbar`）

> **Issue**：[#112](https://github.com/soxbot/soxbot-core/issues/112)（P5b/P6 波次）、
> [#178](https://github.com/soxbot/soxbot-core/issues/178)（`/settings` 交互化补登记）
> ｜**真相源 = 代码**（本文件为镜像；枚举与缺省以 `Config::json_schema()` 为准）。

## 背景

`tui_mode` / `fullscreen_scrollbar` 两个字段自 #142 DOC-6 / #112-P6 起就存在
（`#[serde(default)]` 直读），但 schema 面未登记——`config.json` 里写这两个键会触发
F6「未知键告警」。#178 让 `/settings` 菜单把它们列为可设置项时暴露该欠账，本批补齐。

## 1. 键面（镜像自 `crates/runtime/src/config.rs::json_schema`）

| 键 | 类型 | 值域 | 缺省 | 行为 |
|----|------|------|------|------|
| `tuiMode` | `string` | `regular` \| `fullscreen` | `fullscreen` | 全屏渲染模式（DOC-6；`--tui-mode` 旗标 > 本字段 > 缺省） |
| `fullscreenScrollbar` | `string` | `auto` \| `always` \| `hidden` | `auto` | 全屏滚动条（pi `fullscreenScrollbar`） |

## 2. 防漂移

`crates/cli/src/tui_session.rs::SETTINGS_TABLE`（#178 `/settings` 菜单静态项表）与
`json_schema()` 的 enum 值域由
`t178_settings_table_matches_schema` 机械对表——schema 改了表没跟 ⇒ 测试红。
