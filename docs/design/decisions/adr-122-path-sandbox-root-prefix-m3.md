# ADR-122：#223 M3/T3 —— 路径沙箱的根前缀保留（Windows 盘符不再被丢）

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #223 M3（shell 与路径语义）；接 ADR-121（M3/T3 的 shell 半边）

## 1. 背景（一个真缺陷，不是重构）

`PathSandbox::lexically_absolute` 拼回绝对路径时**无条件**用 `PathBuf::from("/")`：

```rust
let mut abs = PathBuf::from("/");
for c in stack { abs.push(c); }
```

在 Unix 上这是对的（根就是 `/`）。在 Windows 上 `C:\proj\a` 会被压成 `\proj\a` ——
**盘符被丢掉**，于是随后的 `starts_with(&self.root)`（root 是 `C:\proj` 的 canonicalize 形态）
永远对不上，`canonicalize` 也拿不到同一个路径。原代码注释写着「Windows 前缀原样跳过
（M1a 只服务类 Unix）」——那是**已知但未修**的洞，M3 正是它的归属格。

## 2. 裁定

### 2.1 保留根前缀，而不是「跳过」

`lexically_absolute` 现在把 `Component::RootDir | Component::Prefix(_)` **收集**成
`root_prefix` 而不是丢弃：

- 有根前缀 ⇒ 用它拼（Unix 得 `/`，Windows 得 `C:\` / `\\?\C:\`）；
- 无根前缀（纯相对路径）⇒ 用 `Self::lexical_root_of(&self.root)`（root 自己的词法根）。

新增 `fn lexical_root_of(abs: &Path) -> PathBuf`：**纯词法**取根（剥到第一个非根组件为止，
不 canonicalize——那要碰盘）。兜底 `/`（空路径/纯相对时不返回空串，否则拼出来是相对路径）。

### 2.2 Unix 行为逐字不变

Unix 上 `lexical_root_of("/a/b/c") == "/"`，与旧的 `PathBuf::from("/")` 完全一致；
`..` 弹空仍判 `PathDotDotEscapes`、`starts_with(root)` 判据不变。

## 3. 诚实边界

- **没做**：Windows 的**路径大小写不敏感**（`C:\Proj` 与 `c:\proj` 是同一目录，而
  `starts_with` 是逐字节比较）；**8.3 短名**；`\\?\` 长路径前缀的规范化差异。
  这些要在 Windows 主机上验，属 M3 剩余 / M4。
- **没做**：Windows 的 symlink / junction 解析（`canonicalize` 在 Windows 上会解
  junction，但**未在本机验证**）。
- **没做**：`PathSandbox::new` 的 root canonicalize 在 Windows 上的形态（UNC 路径等）。
- 本轮的判据在 Unix 上可测（`lexical_root_of` 是纯词法函数）——**Windows 的实际形态
  仍未在 Windows 主机上验过**。

## 4. 测试

`tools::sandbox::tests::lexical_root_prefix_is_preserved`：
- `lexical_root_of("/a/b/c") == "/"`（根保得住）；
- 空路径 / 纯相对 ⇒ 兜底 `/`（不返回空串）；
- 端到端：相对路径 `sub/x.txt` 仍落在 root 下；`../outside` 仍判 `PathOutsideWorkspace`。

回归：`cargo test -p soxbot-core tools::sandbox` 13 条全绿（原 12 + 新 1）；
`cargo test -p soxbot-core` 全绿。

## 5. 后果

- Windows 上 `lexically_absolute` 不再丢盘符（`starts_with(root)` 有机会对上了）。
- 这条是**修缺陷**而非新增能力：Unix 行为零变化。
- 下一步 #223 剩余：**M2**（Windows 传输，需 Windows 主机）· **M4**（MSVC 构建 + 发布资产）·
  **M5**（`install.ps1`）· 以及 M3 在 Windows 上的实测（大小写/短名/junction）。
