//! AC-9 门禁机制自身的设计保证（T11，#84）：覆盖率门禁 + 映射核验。
//!
//! TC-AC9-1「跑覆盖率：达标 + 报告落盘」与 TC-AC9-2「核对映射矩阵：每个 AC
//! 有用例、编号一致」的**机制**由 `scripts/gate.sh coverage` 与
//! `scripts/check-ac-tc-mapping.sh` 承载；本文件钉住两者的契约形状与负例路径。

use std::process::Command;

const MAPPING_SH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/check-ac-tc-mapping.sh"
);

/// TC-AC9-1：覆盖率门禁强制阈值（区域 ≥94%，#181）且把 JSON 报告落盘（target/coverage/）。
#[test]
fn tc_ac9_1_coverage_gate_enforces_and_persists() {
    let gate = include_str!("../../../scripts/gate.sh");
    assert!(
        gate.contains("COV_REGION_THRESHOLD=94"),
        "区域覆盖阈值必须 94（fail-closed 主判据；#181：行级计数对排版敏感，主判据改区域）"
    );
    assert!(
        !gate.contains("COV_LINE_THRESHOLD"),
        "旧行阈值常量必须移除（#181：行覆盖降级为打印证据，不得残留判据面）"
    );
    assert!(
        gate.contains("coverage.json"),
        "覆盖率 JSON 报告必须落盘（target/coverage/coverage.json）"
    );
    assert!(
        gate.contains("fail-closed"),
        "覆盖率取不到数值必须 fail-closed"
    );
}

/// TC-AC9-2：映射矩阵机械核验——正常跑通（rc=0）+ 负例注入被拦截。
///
/// 开源树守卫：映射矩阵本体在 `docs/tasks/issue-3.md`（内部任务台账，不随仓库分发）。
/// 台账缺席时改验 **fail-closed 契约**：脚本必须非零退出并指名缺失文件——不把「台账
/// 不存在」读作通过，也不让开源检出因缺台账而转红。
#[test]
fn tc_ac9_2_mapping_matrix_machine_checked() {
    let ledger = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/tasks/issue-3.md");
    if !ledger.is_file() {
        let out = Command::new("bash")
            .arg(MAPPING_SH)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("运行映射核验失败");
        assert!(
            !out.status.success(),
            "台账缺席时必须 fail-closed（非零退出）：{}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("找不到映射矩阵行"),
            "fail-closed 必须指名缺失的映射矩阵：{}",
            String::from_utf8_lossy(&out.stdout)
        );
        return;
    }
    // 正常路径：13 个 AC 全部有用例/合规 deferral
    let out = Command::new("bash")
        .arg(MAPPING_SH)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("运行映射核验失败");
    assert!(
        out.status.success(),
        "映射核验必须通过：{}",
        String::from_utf8_lossy(&out.stdout)
    );
    // 负例路径：注入假 AC 行必须被拦截（rc=1）
    let neg = Command::new("bash")
        .arg(MAPPING_SH)
        .arg("--self-negative")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("运行负例自检失败");
    assert!(
        neg.status.success(),
        "负例自检必须证明假行被拦截：{}",
        String::from_utf8_lossy(&neg.stdout)
    );
}
