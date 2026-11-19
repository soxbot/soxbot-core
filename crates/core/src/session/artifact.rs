//! Artifact 库（#100-T4，D-3 方案 C 业主裁定：**原位文件 + 库内索引**）。
//!
//! **语义**（Issue #100 §2.2/§4.2）：
//! * 产物文件**原位**留在工作目录（大文件零拷贝、程序员直觉友好）；库只记索引
//!   （引用/路径/指纹/版本/字节/missing），**不搬移不复制**。
//! * 引用寻址：`artifact://{session}/{run}/{node}/{name}`；**段值白名单**
//!   `[A-Za-z0-9._-]+`（每段非空，`.`/`..` 拒——F-11 路径穿越防护，解析与构造同闸）。
//! * 失效（原位丢失 / 内容指纹不符）标 `missing`，可判定；清理 = 索引条目移除，
//!   **不动原位文件**（AC-4）。
//! * 内容指纹为 **FNV-1a 64**（非密码学）——失效检测/版本语义，非完整性对抗
//!   （接受面登记；密码学需求出现时换实现不动 API）。
//!
//! **事件体积保护**：事件载荷只带引用（`ArtifactCreated`），内容经本库解析——
//! 引用字符串恒定小（§4.2）。

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 非密码学内容指纹：FNV-1a 64，16 位小写 hex。
///
/// 库内共用（Artifact 指纹 / T5 幂等键目标指纹）：同实现防两套口径。
#[must_use]
pub fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// 引用段白名单：非空、非 `.`/`..`、仅 `[A-Za-z0-9._-]`（F-11）。
fn valid_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Artifact 库错误（闭合枚举；信息含违规元素定位）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactError {
    /// 非 `artifact://` 方案。
    BadScheme(String),
    /// 段数不是 4（{session}/{run}/{node}/{name}）。
    BadShape(String),
    /// 段值越界（空段 / `..` / 非法字符——F-11）。
    BadSegment { segment: String },
    /// 引用未登记。
    NotFound(String),
    /// 产物失效（原位丢失或指纹不符，已标 missing）。
    Missing(String),
    /// 索引/原位 IO 失败。
    Io(String),
}

impl ArtifactError {
    /// 按语言渲染（唯一取词入口；zh 面与迁移前逐字节一致）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::BadScheme(s) => Key::SesArtBadScheme.render(lang, &[&format!("{s:?}")]),
            Self::BadShape(s) => Key::SesArtBadSegments.render(lang, &[&format!("{s:?}")]),
            Self::BadSegment { segment } => {
                Key::SesArtBadSegment.render(lang, &[&format!("{segment:?}")])
            }
            Self::NotFound(r) => Key::SesArtUnregistered.render(lang, &[r]),
            Self::Missing(r) => Key::SesArtMissing.render(lang, &[r]),
            Self::Io(e) => Key::SesArtIo.render(lang, &[&e.to_string()]),
        }
    }
}

impl fmt::Display for ArtifactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 恒 zh（契约面）；多语言走 [`Self::message`]。
        f.write_str(&self.message(crate::i18n::Lang::Zh))
    }
}

impl std::error::Error for ArtifactError {}

/// artifact 引用（四段寻址；构造与解析同过白名单——F-11 双闸）。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ArtifactRef {
    pub session: String,
    pub run: String,
    pub node: String,
    pub name: String,
}

impl ArtifactRef {
    /// 构造（段值白名单校验）。
    ///
    /// # Errors
    /// 任一段越界返回 [`ArtifactError::BadSegment`]。
    pub fn new(session: &str, run: &str, node: &str, name: &str) -> Result<Self, ArtifactError> {
        for (field, seg) in [
            ("session", session),
            ("run", run),
            ("node", node),
            ("name", name),
        ] {
            if !valid_segment(seg) {
                return Err(ArtifactError::BadSegment {
                    segment: format!("{field}={seg}"),
                });
            }
        }
        Ok(Self {
            session: session.into(),
            run: run.into(),
            node: node.into(),
            name: name.into(),
        })
    }

    /// 解析引用字符串（方案 + 段数 + 段值三闸）。
    ///
    /// # Errors
    /// 方案/段数/段值任一非法即拒（F-11）。
    pub fn parse(s: &str) -> Result<Self, ArtifactError> {
        let rest = s
            .strip_prefix("artifact://")
            .ok_or_else(|| ArtifactError::BadScheme(s.to_string()))?;
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() != 4 {
            return Err(ArtifactError::BadShape(s.to_string()));
        }
        for p in &parts {
            if !valid_segment(p) {
                return Err(ArtifactError::BadSegment {
                    segment: (*p).to_string(),
                });
            }
        }
        Ok(Self {
            session: parts[0].into(),
            run: parts[1].into(),
            node: parts[2].into(),
            name: parts[3].into(),
        })
    }
}

impl fmt::Display for ArtifactRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "artifact://{}/{}/{}/{}",
            self.session, self.run, self.node, self.name
        )
    }
}

/// 索引条目（D-3 字段定形：引用/原位路径/指纹/版本/字节/missing）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactEntry {
    /// 规范引用串（`artifact://…`）。
    pub reference: String,
    /// 所属会话（AC-4 会话检索键；冗余自引用，登记口径）。
    pub session: String,
    /// 原位路径（相对 workspace；文件不搬移）。
    pub path: PathBuf,
    /// 内容指纹（FNV-1a 64 hex）。
    pub hash: String,
    /// 同键覆盖版本（从 1 起；重登记内容变 ⇒ 递增）。
    pub version: u64,
    /// 字节数（登记时）。
    pub bytes: u64,
    /// 失效标记（原位丢失/指纹不符 ⇒ true；由 [`ArtifactStore::audit`]/`resolve` 判定）。
    pub missing: bool,
}

/// 失效审计报告（AC-4 可判定）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditReport {
    /// 审计条目数。
    pub checked: usize,
    /// 原位丢失数。
    pub missing: usize,
    /// 指纹不符（内容被改）数。
    pub hash_mismatch: usize,
}

/// 库内索引（登记序；JSON 持久化——`save`/`load`）。
#[derive(Debug, Default)]
pub struct ArtifactStore {
    entries: Vec<ArtifactEntry>,
    by_ref: HashMap<String, usize>,
}

impl ArtifactStore {
    /// 从索引文件加载；**文件不存在 = 空库**（首用语义，非错误）。
    ///
    /// # Errors
    /// 存在但解析失败 / IO 失败。
    pub fn load(path: &Path) -> Result<Self, ArtifactError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)
            .map_err(|e| ArtifactError::Io(format!("{}: {e}", path.display())))?;
        let entries: Vec<ArtifactEntry> = serde_json::from_str(&text).map_err(|e| {
            ArtifactError::Io(
                crate::i18n::Key::SesArtIndexParse.render(crate::i18n::Lang::Zh, &[&e.to_string()]),
            )
        })?;
        let mut store = Self {
            by_ref: HashMap::with_capacity(entries.len()),
            entries: Vec::with_capacity(entries.len()),
        };
        for (i, e) in entries.into_iter().enumerate() {
            store.by_ref.insert(e.reference.clone(), i);
            store.entries.push(e);
        }
        Ok(store)
    }

    /// 持久化索引（全量覆写）。
    ///
    /// # Errors
    /// IO 失败。
    pub fn save(&self, path: &Path) -> Result<(), ArtifactError> {
        let text = serde_json::to_string_pretty(&self.entries).map_err(|e| {
            ArtifactError::Io(
                crate::i18n::Key::SesArtIndexSer.render(crate::i18n::Lang::Zh, &[&e.to_string()]),
            )
        })?;
        std::fs::write(path, text)
            .map_err(|e| ArtifactError::Io(format!("{}: {e}", path.display())))
    }

    /// 登记产物（写入后调用）：读原位文件算指纹/大小；同键重登记 ⇒ 版本递增。
    /// 原位文件**必须已存在**（登记即校验——不存在/不可读即错）。
    ///
    /// # Errors
    /// 原位不可读 / IO 失败。
    pub fn register(
        &mut self,
        reference: &ArtifactRef,
        path_in_ws: &Path,
        workspace: &Path,
    ) -> Result<(), ArtifactError> {
        let abs = workspace.join(path_in_ws);
        let bytes = std::fs::read(&abs)
            .map_err(|e| ArtifactError::Io(format!("{}: {e}", abs.display())))?;
        let hash = fnv1a_hex(&bytes);
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let reference_str = reference.to_string();
        if let Some(&i) = self.by_ref.get(&reference_str) {
            let e = &mut self.entries[i];
            e.path = path_in_ws.to_path_buf();
            e.hash = hash;
            e.bytes = size;
            e.version += 1;
            e.missing = false;
        } else {
            self.by_ref
                .insert(reference_str.clone(), self.entries.len());
            self.entries.push(ArtifactEntry {
                reference: reference_str,
                session: reference.session.clone(),
                path: path_in_ws.to_path_buf(),
                hash,
                version: 1,
                bytes: size,
                missing: false,
            });
        }
        Ok(())
    }

    /// 引用解析（AC-3 读取闭环）：索引查找 + **live 存在性检查**（丢文件即标 missing 并报错）。
    /// 返回条目（含原位相对路径，调用方 `workspace.join(path)` 读取）。
    ///
    /// # Errors
    /// 未登记 / 已失效。
    pub fn resolve(
        &mut self,
        reference: &str,
        workspace: &Path,
    ) -> Result<&ArtifactEntry, ArtifactError> {
        let idx = *self
            .by_ref
            .get(reference)
            .ok_or_else(|| ArtifactError::NotFound(reference.to_string()))?;
        let entry = &mut self.entries[idx];
        if !workspace.join(&entry.path).exists() {
            entry.missing = true;
            return Err(ArtifactError::Missing(reference.to_string()));
        }
        if entry.missing {
            // 曾失效但文件回来了：清标（审计语义以盘上事实为准）。
            entry.missing = false;
        }
        Ok(&self.entries[idx])
    }

    /// 全量失效审计（AC-4）：逐条目读原位 + 指纹比对；丢失/不符 ⇒ `missing=true`
    /// （恢复 ⇒ 清标）。哈希不符**不改内容、不搬移**，只记账。
    #[must_use]
    pub fn audit(&mut self, workspace: &Path) -> AuditReport {
        let mut report = AuditReport {
            checked: self.entries.len(),
            missing: 0,
            hash_mismatch: 0,
        };
        for e in &mut self.entries {
            let abs = workspace.join(&e.path);
            match std::fs::read(&abs) {
                Err(_) => {
                    e.missing = true;
                    report.missing += 1;
                }
                Ok(bytes) => {
                    if fnv1a_hex(&bytes) != e.hash {
                        e.missing = true;
                        report.hash_mismatch += 1;
                    } else {
                        e.missing = false; // 盘上事实为准：恢复即清标
                    }
                }
            }
        }
        report
    }

    /// 会话检索（AC-4；含 missing 条目——失效也是会话资产台账的一部分）。
    #[must_use]
    pub fn by_session(&self, session: &str) -> Vec<&ArtifactEntry> {
        self.entries
            .iter()
            .filter(|e| e.session == session)
            .collect()
    }

    /// 清理 = 索引条目移除；**原位文件不动**（AC-4）。返回是否移除了条目。
    pub fn remove(&mut self, reference: &str) -> bool {
        let Some(i) = self.by_ref.remove(reference) else {
            return false;
        };
        self.entries.remove(i);
        // 重排 by_ref 位次（登记序数组删除后的索引修正）。
        for (j, e) in self.entries.iter().enumerate().skip(i) {
            self.by_ref.insert(e.reference.clone(), j);
        }
        true
    }

    /// 条目数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 空库判定。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-B3-1（AC-3）：写入 → 引用 → 读取闭环 + 版本递增（同键重登记）。
    #[test]
    fn tc_b3_1_register_resolve_round_trip() {
        let ws = tempfile::tempdir().expect("tmpdir");
        let root = ws.path();
        let out = root.join("out");
        std::fs::create_dir_all(&out).expect("mkdir");
        std::fs::write(out.join("report.md"), "# 报告 v1").expect("write");

        let r = ArtifactRef::new("s1", "r1", "n1", "report.md").expect("合法段");
        let mut store = ArtifactStore::default();
        store
            .register(&r, Path::new("out/report.md"), root)
            .expect("登记");
        assert_eq!(store.len(), 1);

        // 读取闭环：解析给回原位相对路径。
        let entry = store.resolve(&r.to_string(), root).expect("闭环可解析");
        assert_eq!(entry.path, Path::new("out/report.md"));
        assert_eq!(entry.version, 1);
        assert!(!entry.missing);
        let content = std::fs::read_to_string(root.join(&entry.path)).expect("读取");
        assert_eq!(content, "# 报告 v1");

        // 同键重登记（内容变）⇒ 版本递增 + 指纹更新。
        std::fs::write(out.join("report.md"), "# 报告 v2 更长").expect("rewrite");
        store
            .register(&r, Path::new("out/report.md"), root)
            .expect("重登记");
        let e2 = store.resolve(&r.to_string(), root).expect("仍可解析");
        assert_eq!(e2.version, 2);
        assert_ne!(e2.hash, fnv1a_hex("# 报告 v1".as_bytes()));
    }

    /// TC-B3-2（F-11）：段值穿越负向逐格 + 合法段放行。
    #[test]
    fn tc_b3_2_traversal_rejected() {
        // 方案闸。
        assert_eq!(
            ArtifactRef::parse("file:///etc/passwd"),
            Err(ArtifactError::BadScheme("file:///etc/passwd".into()))
        );
        // 段数闸（5 段 / 3 段）。
        assert!(matches!(
            ArtifactRef::parse("artifact://s/r/n/a/b"),
            Err(ArtifactError::BadShape(_))
        ));
        assert!(matches!(
            ArtifactRef::parse("artifact://s/r/n"),
            Err(ArtifactError::BadShape(_))
        ));
        // 穿越闸：`..` / 空段 / 空白 / 非白名单字符。
        for bad in [
            "artifact://s/r/../x",
            "artifact://../r/n/x",
            "artifact://s/r/n/",
            "artifact:///r/n/x",
            "artifact://s/r/n/a b",
            "artifact://s/r/n/x~",
            "artifact://s/r/n/x/y",
        ] {
            assert!(
                matches!(
                    ArtifactRef::parse(bad),
                    Err(ArtifactError::BadSegment { .. }) | Err(ArtifactError::BadShape(_))
                ),
                "{bad} 必须被拒"
            );
        }
        // 构造侧同闸（双闸）。
        assert!(ArtifactRef::new("s", "r", "..", "x").is_err());
        assert!(ArtifactRef::new("s", "r", "n", "").is_err());
        // 合法段：点/横线/下划线/数字母混合。
        let ok = ArtifactRef::parse("artifact://s.1/r-x/n_y/report.md.v2").expect("合法段放行");
        assert_eq!(ok.name, "report.md.v2");
    }

    /// TC-B4-1（AC-4）：会话检索 + 失效判定（丢失/篡改）+ 清理不动原位 + 持久化往返。
    #[test]
    fn tc_b4_1_lifecycle_retrieval_and_missing() {
        let ws = tempfile::tempdir().expect("tmpdir");
        let root = ws.path();
        std::fs::create_dir_all(root.join("out")).expect("mkdir");
        std::fs::write(root.join("out/a.txt"), "AAAA").expect("write");
        std::fs::write(root.join("out/b.txt"), "BBBB").expect("write");
        std::fs::write(root.join("out/c.txt"), "CCCC").expect("write");

        let mut store = ArtifactStore::default();
        let ra = ArtifactRef::new("s1", "r1", "n1", "a.txt").expect("段合法");
        let rb = ArtifactRef::new("s1", "r2", "n2", "b.txt").expect("段合法");
        let rc = ArtifactRef::new("s2", "r3", "n3", "c.txt").expect("段合法");
        for (r, p) in [(&ra, "out/a.txt"), (&rb, "out/b.txt"), (&rc, "out/c.txt")] {
            store.register(r, Path::new(p), root).expect("登记");
        }
        // 会话检索（AC-4）：s1 两条，跨会话不串。
        assert_eq!(store.by_session("s1").len(), 2);
        assert_eq!(store.by_session("s2").len(), 1);
        assert_eq!(store.by_session("s9").len(), 0);

        // 失效判定：a 丢失 + b 内容被篡改。
        std::fs::remove_file(root.join("out/a.txt")).expect("删 a");
        std::fs::write(root.join("out/b.txt"), "被篡改").expect("改 b");
        let report = store.audit(root);
        assert_eq!(report.checked, 3);
        assert_eq!(report.missing, 1, "a 丢失");
        assert_eq!(report.hash_mismatch, 1, "b 指纹不符");
        assert!(store.by_session("s1")[0].missing || store.by_session("s1")[1].missing);
        // resolve 丢失项 ⇒ Err(Missing)。
        assert_eq!(
            store.resolve(&ra.to_string(), root),
            Err(ArtifactError::Missing(ra.to_string()))
        );
        // 清理语义：索引移除 c，原位文件不动。
        assert!(store.remove(&rc.to_string()));
        assert!(!store.remove(&rc.to_string()), "重复移除 = false");
        assert!(root.join("out/c.txt").exists(), "原位文件保留");
        assert_eq!(store.len(), 2);

        // 持久化往返（save/load）。
        let idx_path = root.join("artifacts.json");
        store.save(&idx_path).expect("保存");
        let reloaded = ArtifactStore::load(&idx_path).expect("加载");
        assert_eq!(reloaded.len(), 2);
        assert_eq!(reloaded.by_session("s1").len(), 2);
        // 首用语义：索引不存在 = 空库。
        assert!(
            ArtifactStore::load(&root.join("none.json"))
                .expect("首用空库")
                .is_empty()
        );
    }

    /// 指纹确定性：同内容同指纹、异内容异指纹（失效检测的根基）。
    #[test]
    fn content_hash_is_deterministic() {
        assert_eq!(fnv1a_hex(b"AAAA"), fnv1a_hex(b"AAAA"));
        assert_ne!(fnv1a_hex(b"AAAA"), fnv1a_hex(b"AAAB"));
        assert_eq!(fnv1a_hex(b"").len(), 16);
    }
}
