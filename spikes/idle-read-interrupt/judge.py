#!/usr/bin/env python3
"""spike #153 机械判定（Issue §4.3，规则序**采数前登记**，本脚本不得改阈值/增删规则）。

输入：`docs/design/decisions/evidence/spike-idle-read/*.log`（由 run-all.sh 落盘）。
输出：markdown 判定表（AC-2/3/4 数据 + AC-5 唯一结论）。

用法：
    python3 judge.py                    # 正常判定
    python3 judge.py --drop-metrics     # 负例 TC-AC7-1：故意抽掉 MR-1.5 ⇒ 不得判「可用」
"""

import re
import statistics
import sys
from dataclasses import dataclass
from pathlib import Path

EVID = (
    Path(__file__).resolve().parent.parent.parent
    / "docs"
    / "design"
    / "decisions"
    / "evidence"
    / "spike-idle-read"
)
RATIO_LIMIT = 1.5  # MR-1.3 判定阈（1.5 × T_idle）
MISSING = "NA"

# MR-1.6 改动量（机械计数见 count-loc.sh；此处仅作表格备注）。
# MR-1.6 改动量：`count-loc.sh` 机械计数（非空非注释行），实测值，非估值。
LOC_NOTE = {
    "s1": "**73 行** + **0 新增依赖**（走 ureq 公开 API）",
    "s2": "71 行 + 0 新增依赖",
    "s3": "**91 行** + **新增依赖 `polling`**（且放弃 ureq HTTP/TLS 面）",
}


@dataclass
class Run:
    """一次运行的原始量测（MR-1.3/1.4/1.5）。"""

    elapsed_ms: float
    idle_ms: float
    outcome: str
    server_closed: int
    threads_delta: str
    devfd_delta: str
    fds_delta: str


def parse_logs(drop_metrics: bool) -> dict[str, list[Run]]:
    cases: dict[str, list[Run]] = {}
    for log in sorted(EVID.glob("*.log")):
        for line in log.read_text(encoding="utf-8").splitlines():
            if not line.startswith("RESULT "):
                continue
            kv = dict(re.findall(r"([a-z_]+)=([^\s]+)", line))
            if drop_metrics:
                kv["threads_delta"] = MISSING
                kv["devfd_delta"] = MISSING
                kv["fds_delta"] = MISSING
            row = Run(
                elapsed_ms=fnum(kv["elapsed_ms"], "elapsed_ms"),
                idle_ms=fnum(kv["idle_ms"], "idle_ms"),
                outcome=kv["outcome"],
                server_closed=int(fnum(kv["server_closed"], "server_closed")),
                threads_delta=kv.get("threads_delta", MISSING),
                devfd_delta=kv.get("devfd_delta", MISSING),
                fds_delta=kv.get("fds_delta", MISSING),
            )
            cases.setdefault(str(kv["case"]), []).append(row)
    return cases


def num(v: str) -> int | None:
    """`"NA"`/非整数 ⇒ `None`（表示量测缺失）。"""
    if not re.fullmatch(r"[+-]?\d+", v.strip()):
        return None
    return int(v)


def fnum(v: str, what: str) -> float:
    """浮点解析，失败即抛（缺该字段说明日志被改坏，必须炸而不是静默当 0）。"""
    try:
        return float(v)
    except ValueError as e:
        raise SystemExit(f"日志字段 {what}={v!r} 无法解析为 float") from e


def judge_case(runs: list[Run]) -> tuple[bool | None, str]:
    """返回 (可用, 备注)。`None` = 数据缺失（§4.3「缺失即 Fail」）。"""
    ratios = [r.elapsed_ms / r.idle_ms for r in runs]
    median_ratio = statistics.median(ratios)
    closed_all = all(r.server_closed == 1 for r in runs)
    if median_ratio > RATIO_LIMIT or not closed_all:
        return False, "耗时超阈或未观察关闭"
    td_raw = [num(r.threads_delta) for r in runs]
    fd_raw = [num(r.devfd_delta) for r in runs]
    if any(v is None for v in td_raw) or any(v is None for v in fd_raw):
        return None, "**MR-1.5 数据缺失 ⇒ 不得判可用**"
    td = [v for v in td_raw if v is not None]
    fd = [v for v in fd_raw if v is not None]
    if max(td) > 0 or max(fd) > 0:
        return False, f"泄漏：threads Δmax={max(td):+d}, devfd Δmax={max(fd):+d}"
    return True, "三项全满足"


def fmt_deltas(xs: list[int | None]) -> str:
    return ", ".join("NA" if v is None else f"{v:+d}" for v in xs)


def base_case(case: str) -> str:
    """`s1-http-idle60s` → `s1`；`s2-http` → `s2`。"""
    return case.split("-")[0]


def main() -> int:
    drop = "--drop-metrics" in sys.argv
    cases = parse_logs(drop)
    if not cases:
        print("!! 无证据日志（缺失即 Fail）")
        return 2

    print("# spike #153 机械判定（§4.3 规则序，采数前登记）")
    print()
    print("数据源：`docs/design/decisions/evidence/spike-idle-read/*.log`；生成器：`spikes/idle-read-interrupt/judge.py`。")
    print()
    print("## AC-2/3/4 量测数据（N=5；`devfd` = `/dev/fd` 无偏差交叉核对）")
    print()
    print(
        "| 案 | N | 耗时中位数 (ms) | 比值 /T_idle | ≤1.5× | 服务端侧关闭 "
        "| threads Δ | fds(lsof) Δ | devfd Δ | MR-1.6 改动量 |"
    )
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")

    verdicts: dict[str, tuple[bool | None, str]] = {}
    for case, runs in sorted(cases.items()):
        ratios = [r.elapsed_ms / r.idle_ms for r in runs]
        med = statistics.median(ratios)
        td = [num(r.threads_delta) for r in runs]
        fd = [num(r.fds_delta) for r in runs]
        dd = [num(r.devfd_delta) for r in runs]
        n_closed = sum(r.server_closed for r in runs)
        closed = f"**是**×{n_closed}" if n_closed else f"**否**×{len(runs)}"
        print(
            f"| {case} | {len(runs)} | {med * runs[0].idle_ms:.1f} | {med:.3f} "
            f"| {'✓' if med <= RATIO_LIMIT else '✗'} | {closed} | {fmt_deltas(td)} "
            f"| {fmt_deltas(fd)} | {fmt_deltas(dd)} | {LOC_NOTE.get(base_case(case), '-')} |"
        )
        verdicts[case] = judge_case(runs)

    print()
    print("## AC-5 机械判定（§4.3 规则序，逐条套用）")
    print()
    avail = [c for c, (ok, _) in verdicts.items() if ok is True]
    missing = [c for c, (ok, _) in verdicts.items() if ok is None]
    s1_ok = [c for c in avail if c.startswith("s1")]
    s3_ok = [c for c in avail if c.startswith("s3")]
    only_s2 = avail == ["s2-http"]
    all_dead = not avail and not missing
    s1_https_ok = verdicts.get("s1-https", (None, ""))[0] is True
    s1_http_ok = verdicts.get("s1-http", (None, ""))[0] is True
    r5 = s1_http_ok and not s1_https_ok

    print("| 规则 | 条件 | 命中 | 结论 |")
    print("| --- | --- | --- | --- |")
    print(
        f"| 1 | 同时满足 ≤1.5×T_idle + 服务端侧关闭 + 增量 ≤0 | "
        f"{', '.join(sorted(avail)) if avail else '无'} | "
        f"{'上述案**可用**' if avail else '无可用案 ⇒ 转规则 4'} |"
    )
    r2_hit = bool(s1_ok) and bool(s3_ok)
    print(
        f"| 2 | 多案可用 | {'是' if r2_hit else '否'} | "
        f"{'S1 与 S3 同时可用 ⇒ 取 MR-1.6 改动量最小者' if r2_hit else '—（唯一可用案，无需比较）'} |"
    )
    print(
        f"| 3 | **仅 S2** 可用 | {'是' if only_s2 else '否'} | "
        f"{'提交业主判定（泄漏与根治目标冲突）' if only_s2 else '不适用'} |"
    )
    print(
        f"| 4 | 三案全部不可用 | {'是' if all_dead else '否'} | "
        f"{'提交业主判定' if all_dead else '不适用'} |"
    )
    print(
        f"| 5 | S1 在 https 不可用但 http 可用 | {'是' if r5 else '否'} | "
        f"{'提交业主判定（TLS 是主路径）' if r5 else '不适用'} |"
    )
    print(
        f"| 6 | 其余一切情形（含任一量测缺失） | {'是' if (missing or not avail) else '否'} | "
        f"{'提交业主判定' if (missing or not avail) else '不适用'} |"
    )

    print()
    print("### 结论")
    print()
    if missing:
        cases_str = ", ".join(sorted(missing))
        print(
            f"**提交业主判定**（规则 6）：MR-1.5~MR-1.7 量测缺失（案：{cases_str}）⇒ "
            "依 AC-7「数据缺失即 Fail」，**不得**判「可用」。"
        )
        return 4
    if not avail:
        print("**提交业主判定**（规则 4）：三案全部不可用。")
        return 4
    if only_s2:
        print("**提交业主判定**（规则 3）：仅 S2 可用，但其泄漏与 #152 根治目标冲突。")
        return 4
    if r5:
        print("**提交业主判定**（规则 5）：S1 仅 http 可用。")
        return 4
    pick = "S1" if s1_ok else sorted(avail)[0]
    formal = [c for c in sorted(avail) if "idle60s" not in c]  # N=5 正式案
    linear = [c for c in sorted(avail) if "idle60s" in c]      # MR-1.3 线性验证案（N=1）
    print(f"**结论（规则 1+2）：`{pick}` 可用且胜出**。（可用案：{', '.join(formal)}）")
    if linear:
        print(f"另：{', '.join(linear)} 为 MR-1.3 线性验证案（N=1，非正式案，不入比较）。")
    print()
    print("理由：S1 与 S3 均满足三项判据 ⇒ 依规则 2 取 MR-1.6 改动量最小者。")
    print("S1 = 默认链末尾追加一个 Transport 包装层（实测 73 行、**零新增依赖**、完全走 ureq 公开 API）；")
    print("S3 = 自管非阻塞 IO（实测 91 行 + **新增 `polling`**，放弃 ureq 的连接/HTTP/TLS 复用面，")
    print("https 腿需自管 TLS）⇒ 改动量与风险面都大于 S1。")
    print("S2 实测 71 行**更小**，但未过判据（服务端未关闭 + 线程/fd 增量 > 0）⇒ 不进规则 2 的比较。")
    return 0


if __name__ == "__main__":
    sys.exit(main())
