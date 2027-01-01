# ADR-206：`SkillsList.roots` 覆盖全部发现层（收 ADR-134 §4 的最后一条边界）

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-134 §4（登记的边界）、ADR-205（同批的 `is_decision`）

## 1. 问题

ADR-134 §4 登记的最后一条边界：

> **`SkillsList.roots` 只放用户根**：`SkillRoots` 有四层
> （official/community/user/workspace/extra），应答只带一个路径
> （诊断够用，但**不是**全量根清单）。

而 `proto` 对该字段的规格写的是：

```proto
message SkillsPage {
  repeated SkillInfo skills = 1;
  // 技能根列表（诊断用；顺序 = 发现层序）。
  repeated string roots = 2;
}
```

即**规格早就要求「顺序 = 发现层序」的全量根列表**，而实现只回了 `roots.user` 一个。
实际层序（`prompt::skills::discover` 的扫描顺序）：`user → workspace → extra`，
且**去重**（`identical_roots_are_scanned_once`：与 user/workspace 同路径的 extra 不再重复扫）。

## 2. 改法

`crates/runtime/src/server.rs` 的 `SkillsList` 分支按**同一层序**构造 `roots`：

```rust
let mut roots_out: Vec<String> = Vec::new();
let mut push_root = |p: &std::path::Path| {
    let s = p.display().to_string();
    if !roots_out.contains(&s) { roots_out.push(s); }
};
if let Some(u) = roots.user.as_deref() { push_root(u); }
if let Some(w) = roots.workspace.as_deref() { push_root(w); }
for e in &roots.extra { push_root(e); }
```

**去重与 `discover` 同口径**（与 user/workspace 同一路径的 extra 不重复列出）——
否则「诊断用的根列表」会比「实际扫过的根」多出一行，读的人会以为扫了两次。

**判据** `tc_ac3_1_skills_list_roots_covers_all_discovery_layers`：断言
① `roots.len() >= 2`（防「只回一个」）② `roots[0]` 含 `skills`（user 层）、
`roots[1]` 含 `.soxbot`（workspace 层）⇒ **顺序也是层序**。

## 3. 实测

```
$ cargo test -p soxbot-runtime --lib tc_ac3_1_skills_list
test ... tc_ac3_1_skills_list_roots_covers_all_discovery_layers ... ok

$ cargo test -p soxbot-runtime --lib server::
test result: ok. 63 passed; 0 failed
```

**非恒真验证**：把 `roots` 改回 `vec![roots.user…]`（改前行为）⇒ 判据立刻 FAILED
（`roots 必须覆盖 user + workspace 两层`）；恢复 ⇒ ok。

## 4. 边界

- `roots` 是**诊断字段**（proto 注释明确写「诊断用」）——它不参与判定，
  改它不影响技能发现语义（发现仍走 `discover_skills(&roots)`）。
- `official`/`community` 两层**不在 `SkillRoots` 里**（`SkillRoots` 只有
  `user`/`workspace`/`extra` 三个字段；official 由 `skills/official/` 的清单机制
  另行管理）。ADR-134 §4 原文提到的「四层」措辞不准确（实际 3 个字段，
  加上 official 的清单机制才是「四层」）——已在本 ADR 记正。
- `SkillsList` 的 `no_skills` 恒传 `false`（协议面无该开关）——保持既有行为未动。
