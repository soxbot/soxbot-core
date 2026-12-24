# ADR-078：`check-i18n-hardcoded.py` 的 `target/` 排除改按「相对 root 的路径分量」

- 状态：Accepted（2026-12-24）
- 关联：ADR-077（同批工作）；`scripts/negative-tests.sh` 的 `NEG_CACHE_DIR`

## 背景：一个由「路径形状」决定的确定性假红

排查 0.12.1/0.12.2/0.12.3 的 negative 偶发时，我手工在 negative 的**缓存 worktree**
（`target/neg-cache/wt`，`NEG_CACHE_DIR` 决定的固定路径）里跑了一次 i18n 门禁：

```
$ cd target/neg-cache/wt && python3 scripts/check-i18n-hardcoded.py
i18n 硬编码扫描：**扫不到任何受管文件**（crates/*/src/**/*.rs）→ fail-closed
RC=1
```

该 worktree 里明明有 163 个 `crates/*/src/**/*.rs`（`git ls-files 'crates/*/src/*.rs'` = 210 条）。
根因在 `managed_files()` / `all_crate_rs()` 的排除判据：

```python
if os.sep + "target" in dirpath:   # 对**绝对路径**做子串查找
    continue
```

`dirpath` 是 `os.walk` 给的**绝对路径**。缓存 worktree 的根路径本身就含 `/target/`
（`<repo>/target/neg-cache/wt`）⇒ 每一个 `dirpath` 都命中该子串 ⇒ 整棵受管面被判成
`target` 子树 ⇒ `managed_files()` 返回空 ⇒ 主流程 fail-closed。

**同一因素的第二个后果**（同样可稳定复现）：把两件事串起来，`gate.sh all` 的 BEFORE 汇总
从正常的 `passed=9 failed=0` 偏移成 `passed=8 failed=1 not_implemented=3`（`i18n` 记入 failed）。

## 决定

把 `target/` 排除改为**相对 root 的路径分量**判定，并抽成单一函数：

```python
def is_under_target(root: str, dirpath: str) -> bool:
    rel = os.path.relpath(dirpath, root)
    return "target" in rel.split(os.sep)
```

`managed_files()` 与 `all_crate_rs()` 都改调该函数（同一事实只有一处判据）。

### 为什么按分量而不是子串

- 子串判据对**绝对路径**做匹配，root 自身在 `target/` 下时必然全中——这正是本缺陷。
- 分量判据只看 root 之下的结构：`crates/<c>/src/lib.rs` 不含 `target` 分量 ⇒ 照常入面；
  `crates/<c>/src/target/gen.rs` 含 `target` 分量 ⇒ 仍被排除。**排除面没有放宽**。

### 非恒真（已反向验证）

`--self-test` 新增第 ⑥ 组，**双向**断言（缺一侧就会给出假守卫）：

- 根路径含 `target` 的 `root`（`<tmp>/target/neg-cache/wt`）⇒ `crates/core/src/lib.rs` **仍在面内**；
- 同树里的 `crates/core/src/target/gen.rs` ⇒ **仍被排除**。

实测：把 `is_under_target` 临时改回 `os.sep + "target" in dirpath` ⇒ self-test **1 项失败**
（「受管面被整体判掉（实测 0 个文件）」）；恢复后全部通过。
在真实缓存 worktree 上复跑主流程：从 rc=1「扫不到任何受管文件」变为
`受管 160 个 .rs 文件 … 实测裸中文界面文案：0 行`、**rc=0**。

## ★ 这个缺陷**不**解释 `TC-AC3-2 M2 复用未生效` 的 `91/1`（如实纠正）

排查中我曾把这个 i18n 假红与 0.12.1~0.12.3 的 `91/1` 串联成因果，**这是错的**，核对日志后纠正：

| 运行 | worktree 路径 | failed 的门禁 | 结果 |
|---|---|---|---|
| `neg-out.txt`（16:56，`53f1bb7`，**91/1**） | `/var/folders/.../soxbot-negatives.bA3oJn/wt`（**不含** `/target/`） | `coverage` | `91/1`（M2 红） |
| `neg-cache-1.log`（21:26，`b1daa29`，缓存 on） | `<repo>/target/neg-cache/wt` | `i18n` | **92/0**（M2 绿） |

- `91/1` 那次的假红是 `coverage`，它的 worktree 路径不含 `/target/` ⇒ 与本缺陷无关；
- 本缺陷那次（缓存 worktree）虽然让 `i18n` 记入 `failed=1`，但 `TC-AC3-2` 的断言都是
  **delta 式**（passed +1、NI −1、failed 前后相等），`failed` 恒为 1 ⇒ 断言不红，最终仍是 `92/0`。

⇒ **`91/1` 的确定性根因仍未定位**（本 ADR 不声称解决了它）。本 ADR 修的是一个**独立存在、
已确定为真**的缺陷：任何检出路径含 `/target/` 的树上 `gate.sh i18n` 都会假红（fail-closed，
会把「没扫到」误读成「没有硬编码」）。本仓的缓存 worktree 恰好命中该形状。

## 边界

- `grep` 过 `scripts/*.py` 与 `scripts/*.sh`：只有这两行匹配 `os.sep + "target"`，已全部改掉；
  `gate.sh` 的扫描面用 `git ls-files` 与 `llvm-cov` 输出，不受影响。
- 负例缓存 worktree 仍在 `target/` 下（这是 ADR 之外既有决定，本轮未动）。
- `tc_ac9_2_mapping_matrix_machine_checked` 的「找不到映射矩阵行」是**另一条**独立原因
  （`docs/tasks/issue-3.md` 被 `.gitignore` 管），与本 ADR 无因果关系，未处置。
