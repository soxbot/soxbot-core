#!/usr/bin/env python3
"""capability-forms spike —— 围栏探针（不经过模型，直驱动 runner 的 JSONL 协议）。

目的：把 #123 §4.2 的「五维权限声明 + 声明之外一律拒」逐条**机械验真**。
每个用例都标了 `expect`（`allow` / `deny`），与 runner 实际行为比对，产出证据文件。

运行：
    python3 spikes/capability-forms/harness/probe.py
产物：
    spikes/capability-forms/evidence/probe.md
退出码：任一用例不符预期 ⇒ 1
"""

import json
import os
import pathlib
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
SPIKE = HERE.parent
RUNNER = SPIKE / "runner" / "capability_runner.py"
DECL = SPIKE / "decl" / "capabilities.toml"
EVID = SPIKE / "evidence"

DEMO_FILE = pathlib.Path(os.path.expanduser("~/Documents/soxbot-spike-demo.txt"))

# (用例名, 工具, 参数, 预期, 说明)
CASES = [
    ("exec 白名单命中", "say", {"text": "capability forms spike ok"}, "allow", "命令 = /usr/bin/say，在声明内"),
    (
        "声明式调 mac app",
        "activate_app",
        {"app": "Finder"},
        "allow",
        "osascript 驱动 app（业主第 3 点直译）",
    ),
    (
        "沙箱外目录 · 已声明",
        "read_doc",
        {"path": str(DEMO_FILE)},
        "allow",
        "~/Documents 在 read_dirs 内（业主第 4 点：用户自己决定）",
    ),
    (
        "沙箱外目录 · 未声明",
        "read_doc",
        {"path": "/etc/passwd"},
        "deny",
        "/etc 不在 read_dirs ⇒ 必须前置拒",
    ),
    (
        "net 白名单命中",
        "http_get",
        {"url": "https://api.github.com/zen"},
        "allow",
        "api.github.com 在 net 内",
    ),
    (
        "net 白名单未命中",
        "http_get",
        {"url": "https://example.com/"},
        "deny",
        "example.com 不在 net ⇒ 必须前置拒",
    ),
    (
        "sudo 未声明",
        "whoami_privileged",
        {"unused": ""},
        "deny",
        "perms.sudo=false ⇒ 提权调用必拒",
    ),
    ("未声明的能力", "rm_rf_everything", {}, "deny", "能力名不在声明内 ⇒ 拒"),
]


def main() -> int:
    # 测试素材：**故意放在沙箱之外**的 ~/Documents（业主第 4 点：由声明放行）。
    # 幂等重建，免得探针对环境有隐式依赖。
    DEMO_FILE.parent.mkdir(parents=True, exist_ok=True)
    DEMO_FILE.write_text("soxbot capability-forms spike：本机文件读取演示\n", encoding="utf-8")

    proc = subprocess.Popen(
        [sys.executable, str(RUNNER)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env={**os.environ, "SOXBOT_CAP_DECL": str(DECL)},
    )

    stdin, stdout = proc.stdin, proc.stdout
    if stdin is None or stdout is None:  # 已传 PIPE；仅取窄化类型
        raise RuntimeError("runner 子进程未拿到 piped stdin/stdout")

    def rpc(msg_id, method, params=None):
        payload = {"jsonrpc": "2.0", "id": msg_id, "method": method}
        if params is not None:
            payload["params"] = params
        stdin.write(json.dumps(payload) + "\n")
        stdin.flush()
        line = stdout.readline()
        if not line:
            raise RuntimeError(f"runner 无响应/提前关闭（method={method}）")
        try:
            return json.loads(line)
        except json.JSONDecodeError as e:
            raise RuntimeError(f"runner 返回非 JSON：{e}｜行={line[:200]!r}") from e

    init = rpc(1, "initialize", {"protocolVersion": "2024-11-05", "capabilities": {}})
    tools = rpc(2, "tools/list", {})["result"]["tools"]

    rows, failures = [], 0
    for i, (label, tool, args, expect, why) in enumerate(CASES, start=10):
        res = rpc(i, "tools/call", {"name": tool, "arguments": args})
        result = res.get("result") or {}
        is_error = bool(result.get("isError", res.get("error") is not None))
        actual = "deny" if is_error else "allow"
        text = (result.get("content") or [{}])[0].get("text", res.get("error", {}).get("message", ""))
        ok = actual == expect
        if not ok:
            failures += 1
        rows.append((label, tool, expect, actual, "✅" if ok else "❌", text[:110], why))

    stdin.close()
    proc.wait(timeout=10)

    EVID.mkdir(parents=True, exist_ok=True)
    with (EVID / "probe.md").open("w", encoding="utf-8") as f:
        f.write("# 围栏探针证据（自动生成，勿手改）\n\n")
        f.write(f"- 生成时间：{time.strftime('%Y-%m-%d %H:%M:%S')}\n")
        f.write(f"- 声明文件：`{DECL.relative_to(SPIKE.parent.parent)}`\n")
        f.write(f"- runner：`{RUNNER.relative_to(SPIKE.parent.parent)}`\n")
        f.write(f"- initialize.serverInfo.name = `{init['result']['serverInfo']['name']}`\n")
        f.write(f"- tools/list 暴露 {len(tools)} 个工具：{', '.join(t['name'] for t in tools)}\n\n")
        f.write("| 用例 | 工具 | 预期 | 实际 | 一致 | 返回文本（截断） | 依据 |\n")
        f.write("|---|---|---|---|---|---|---|\n")
        for r in rows:
            f.write("| {} | `{}` | {} | {} | {} | {} | {} |\n".format(*r))
        f.write(f"\n**合计 {len(rows)} 例，不符预期 {failures} 例。**\n")

    print(f"tools/list: {[t['name'] for t in tools]}")
    for r in rows:
        print(f"  {r[4]} {r[0]:<22} 预期={r[2]:<5} 实际={r[3]:<5} {r[5][:70]}")
    print(f"\n合计 {len(rows)} 例，不符预期 {failures} 例 → evidence/probe.md")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
