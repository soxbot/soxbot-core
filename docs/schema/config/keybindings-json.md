# keybindings.json（#177 T2）

> TUI 键位自定义：物理键（键串）→ 动作（camelCase）。**覆盖先行、默认表兜底**。

## 1. 位置

`$SOXBOT_HOME/keybindings.json`（单一根；工作区级不设——键位是个人偏好）。

## 2. 形态

```json
{
  "bindings": {
    "ctrl+shift+f": "searchToggle",
    "ctrl+b": "pageUp"
  }
}
```

- 键串：`[modifier+…+]<key>`；修饰符 `ctrl`/`shift`/`alt`（大小写不敏感、`control`/`option` 别名）；`<key>` = 单字符（`f`）或命名键（`enter`/`tab`/`esc`/`backspace`/`delete`/`left`/`right`/`up`/`down`/`home`/`end`/`pageup`/`pagedown`，大小写不敏感）；
- 匹配是**精确三元组**（ctrl/shift/alt + 码）：`ctrl+f` 与 `ctrl+shift+f` 是两个不同的键，互不影响；
- 同键重复声明 ⇒ 后条替换前条（JSON 对象语义下键天然唯一，无重复面）。

## 3. 可绑定动作（`bindings` 值域，camelCase 大小写敏感）

| 动作 | 默认键 | 说明 |
|---|---|---|
| `searchToggle` | `ctrl+shift+f` | 转录内搜索开关 |
| `searchNext` | `ctrl+g` | 下一个匹配 |
| `searchPrevious` | `ctrl+shift+g` | 上一个匹配 |
| `toolsToggle` | `ctrl+o` | 折叠/展开工具输出 |
| `thinkingToggle` | `ctrl+t` | 折叠/展开思考块 |
| `newLine` | `shift+enter` / `ctrl+j` | 插入换行 |
| `pageUp` / `pageDown` | `pageup` / `pagedown` | 整页滚动 |
| `docTop` / `docBottom` | `ctrl+home` / `ctrl+end` | 跳顶/跳底 |
| `halfPageUp` / `halfPageDown` | 默认无绑定（占槽待绑） | 半页滚动 |
| `lineUp` / `lineDown` | 默认无绑定（占槽待绑） | 单行滚动 |
| `modelSelect` | `ctrl+l` | 打开模型选择器 |
| `modelNext` / `modelPrevious` | `ctrl+p` / `ctrl+shift+p` | 循环到下/上一个模型 |
| `thinkingCycle` | `shift+tab` | 循环思考档位 |
| `promptPrevious` / `promptNext` | `ctrl+↑` / `ctrl+↓` | 跳到上/下一条提问 |
| `wordLeft` / `wordRight` | `alt+←` / `alt+b`、`alt+→` / `alt+f` | 编辑器词移动 |
| `deleteWordBackward` / `deleteWordForward` | `ctrl+w`、`alt+d` | 编辑器删词 |
| `deleteToLineStart` / `deleteToLineEnd` | `ctrl+u` / `ctrl+k` | 编辑器删到行首/尾 |
| `yank` / `yankPop` | `ctrl+y` / `alt+y` | kill 环粘贴/轮换 |
| `undo` | `ctrl+-` | 编辑器撤销 |
| `deleteForward` | `delete` / `ctrl+d` | 删光标处字符 |

## 4. fail-closed（AC-3）与缺省（AC-4）

- 文件**不存在** = 纯默认表（零声明非错误）；
- 文件**存在但非法**（坏 JSON / 顶层非对象 / `bindings` 非对象 / 非法键串 / 未知动作名 / 值非字符串）⇒ 逐条错误**定位到键串或动作名**，stderr 回显后 exit 1——不静默回默认表（静默 = 用户以为绑上了）；
- 覆盖命中 ⇒ 该物理键的默认动作**完全替换**（不叠加别名）；
- **键串大小写归一**（评审 n-C10）：`KeySpec::parse` 对修饰符与键名做大小写归一 ⇒ `"CTRL+F"` 与 `"ctrl+f"` 是两个 JSON 键、同一 `KeySpec`——同键大小写变体视为**同一绑定**，后条静默覆盖前条（JSON 对象本身不保证唯一性语义）。

## 5. 真相源

代码 = `crates/shell-tui/src/keymap.rs`（KeySpec/BindAction/Keymap + `translate_event_with` 覆盖查找）+ `crates/cli/src/keybindings.rs`（读盘/解析/fail-closed）。本文件是可读镜像，不一致以代码为准并须修复镜像。
