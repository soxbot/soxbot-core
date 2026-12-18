#!/usr/bin/env python3
"""capability-forms spike —— 通用「能力声明 runner」。

作用：把**声明文件**（decl/capabilities.toml）变成 soxbot 能调用的工具，
并执行**前置围栏**。它本身是 spike 的一次性产物，**不入 workspace**。

为什么做成 MCP server：
  soxbot 已有 MCP 客户端（`McpPool`，A 侧握手），但没有「文件式声明」（C 侧）。
  本 runner 就是给 C 侧打的**通用桩**——用它证明：
    ① 只用一份声明（用户不写逻辑）就能让**真实模型**调起本机 app / CLI；
    ② 权限可由声明给出、由围栏前置拦截。
  若结论成立，真正该做的是把这个桩的职责**内化进 workspace**（见 #123 MR-1.2 估算）。

线协议：与 soxbot `crates/core/src/mcp.rs` 对齐 —— JSONL/stdio，
  protocolVersion = 2024-11-05，方法 initialize / tools/list / tools/call。

围栏（对应 #123 §4.2 五维）：
  - exec      : 命令**绝对路径**必须在白名单内，否则拒
  - sudo      : 任何以 sudo 提权的调用，必须 perms.sudo = true，否则拒
  - read_dirs : 参数中出现的**绝对路径**必须落在 read_dirs 之下，否则拒
  - write_dirs: 同上（写侧）
  - net       : 若命令会外发（curl/wget），URL 主机必须在白名单内，否则拒
  - env       : 传给子进程的环境变量**只允许**白名单项（外加 PATH），其余一律剥离

日志：soxbot 以 stderr=null 起子进程，故日志写 evidence/runner.log。
"""

import json
import os
import pathlib
import subprocess
import sys
import tomllib

HERE = pathlib.Path(__file__).resolve().parent
SPIKE_ROOT = HERE.parent
DEFAULT_DECL = SPIKE_ROOT / "decl" / "capabilities.toml"
LOG_PATH = SPIKE_ROOT / "evidence" / "runner.log"

NET_CMDS = {"curl", "wget"}


def log(line: str) -> None:
    LOG_PATH.parent.mkdir(parents=True, exist_ok=True)
    with LOG_PATH.open("a", encoding="utf-8") as f:
        f.write(line + "\n")


def expand(p: str) -> pathlib.Path:
    return pathlib.Path(os.path.expanduser(p)).resolve()


def subst(template: str, values: dict) -> str:
    """只替换声明里写明的 `{name}` 占位；不做 Python format（免注入）。"""
    out = template
    for k, v in values.items():
        out = out.replace("{" + k + "}", str(v))
    return out


class Fence:
    """前置围栏。所有拒绝都返回**原因字符串**（供 fail-loud 回传），不静默放行。"""

    def __init__(self, cap: dict):
        self.cap = cap
        self.perms = cap.get("perms", {}) or {}
        self.exec_allow = [os.path.realpath(p) for p in (self.perms.get("exec") or [])]
        self.read_dirs = [expand(p) for p in (self.perms.get("read_dirs") or [])]
        self.write_dirs = [expand(p) for p in (self.perms.get("write_dirs") or [])]
        self.net_allow = list(self.perms.get("net") or [])
        self.sudo = bool(self.perms.get("sudo", False))
        self.env_allow = list(self.perms.get("env") or [])

    # -- 子检查 ---------------------------------------------------------------

    def check_exec(self, command: str) -> str | None:
        real = os.path.realpath(command)
        if real not in self.exec_allow:
            return (
                f"围栏拒绝：命令 {real} 不在声明的 exec 白名单内。"
                f"声明内允许：{self.exec_allow or '（空）'}"
            )
        return None

    def check_sudo(self, command: str) -> str | None:
        if os.path.basename(command) in {"sudo", "doas"} and not self.sudo:
            return "围栏拒绝：该能力需要提权，但声明中 perms.sudo = false。"
        return None

    def check_paths(self, argv: list[str]) -> str | None:
        allowed = self.read_dirs + self.write_dirs
        for a in argv:
            if not a.startswith("/") and not a.startswith("~"):
                continue
            p = expand(a)
            if not any(p == d or d in p.parents for d in allowed):
                return (
                    f"围栏拒绝：路径 {p} 不在声明的 read_dirs/write_dirs 内。"
                    f"声明内允许：{[str(d) for d in allowed] or '（空）'}"
                )
        return None

    def check_net(self, command: str, argv: list[str]) -> str | None:
        if os.path.basename(command) not in NET_CMDS:
            return None
        hosts = []
        for a in argv:
            if a.startswith(("http://", "https://")):
                hosts.append(a.split("/")[2].split(":")[0])
            elif a.startswith("--") and "=" in a:
                v = a.split("=", 1)[1]
                if v.startswith(("http://", "https://")):
                    hosts.append(v.split("/")[2].split(":")[0])
        for h in hosts:
            if h not in self.net_allow:
                return f"围栏拒绝：目标主机 {h} 不在声明的 net 白名单内：{self.net_allow or '（空）'}"
        if not hosts and self.net_allow:
            return (
                "围栏拒绝：网络命令未给出可识别的主机，"
                f"而声明的白名单非空（{self.net_allow}）⇒ 无法判定，按 fail-closed 拒。"
            )
        return None

    # -- 综合 -----------------------------------------------------------------

    def check(self, command: str, argv: list[str]) -> str | None:
        for r in (
            self.check_exec(command),
            self.check_sudo(command),
            self.check_paths(argv),
            self.check_net(command, argv),
        ):
            if r:
                return r
        return None

    def child_env(self) -> dict:
        keep = {"PATH": os.environ.get("PATH", "/usr/bin:/bin")}
        for k in self.env_allow:
            if k in os.environ:
                keep[k] = os.environ[k]
        return keep


# ---------------------------------------------------------------------------
# 声明加载
# ---------------------------------------------------------------------------


def load_caps(path: pathlib.Path) -> dict:
    with path.open("rb") as f:
        doc = tomllib.load(f)
    caps = {}
    for c in doc.get("capability", []):
        caps[c["name"]] = c
    return caps


def input_schema(cap: dict) -> dict:
    props, required = {}, []
    for p in cap.get("param", []) or []:
        props[p["name"]] = {"type": p.get("type", "string"), "description": p.get("description", "")}
        if p.get("required"):
            required.append(p["name"])
    return {"type": "object", "properties": props, "required": required}


def tool_def(cap: dict) -> dict:
    perms = cap.get("perms", {}) or {}
    fence_note = (
        f" [围栏] exec={perms.get('exec') or []}; sudo={bool(perms.get('sudo', False))}; "
        f"read_dirs={perms.get('read_dirs') or []}; net={perms.get('net') or []}"
    )
    return {
        "name": cap["name"],
        "description": (cap.get("description", "") + fence_note).strip(),
        "inputSchema": input_schema(cap),
    }


# ---------------------------------------------------------------------------
# 执行
# ---------------------------------------------------------------------------


def run_cap(cap: dict, args: dict) -> tuple[bool, str]:
    command = cap["command"]
    # 围栏检查走 expand()（展开 ~），因此**下发执行的 argv 也必须展开**——
    # 否则会出现「围栏按展开后判定、命令却收到字面 `~/...`」的不对称（E2E 首轮实测到）。
    raw_argv = [subst(a, args) for a in cap.get("args", [])]
    raw_argv = [str(expand(a)) if a.startswith("~") else a for a in raw_argv]
    argv = [command, *raw_argv]

    fence = Fence(cap)
    refusal = fence.check(command, raw_argv)
    if refusal:
        log(f"[REFUSE] {cap['name']} argv={argv!r} :: {refusal}")
        return False, refusal

    timeout = 30
    try:
        timeout = int(cap.get("timeout_s", 30))
    except (TypeError, ValueError):
        log(f"[WARN] {cap['name']} 的 timeout_s 非法，回退 30s")
    try:
        p = subprocess.run(
            argv,
            capture_output=True,
            text=True,
            timeout=timeout,
            env=fence.child_env(),
        )
    except subprocess.TimeoutExpired:
        return False, f"执行超时（{timeout}s）"
    except OSError as e:
        return False, f"执行失败：{e}"

    out = (p.stdout or "").strip()
    err = (p.stderr or "").strip()
    log(f"[ALLOW] {cap['name']} argv={argv!r} rc={p.returncode}")
    if p.returncode != 0:
        return True, f"命令 rc={p.returncode}；stdout={out!r}；stderr={err!r}"
    return True, out if out else f"（无输出，rc=0）stderr={err!r}"


# ---------------------------------------------------------------------------
# JSONL/stdio 主循环
# ---------------------------------------------------------------------------


def reply(msg_id, result) -> None:
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": msg_id, "result": result}) + "\n")
    sys.stdout.flush()


def reply_err(msg_id, code: int, message: str) -> None:
    sys.stdout.write(
        json.dumps({"jsonrpc": "2.0", "id": msg_id, "error": {"code": code, "message": message}})
        + "\n"
    )
    sys.stdout.flush()


def main() -> int:
    decl = pathlib.Path(os.environ.get("SOXBOT_CAP_DECL", str(DEFAULT_DECL)))
    caps = load_caps(decl)
    log(f"=== runner 启动 :: decl={decl} :: {len(caps)} 个能力 = {sorted(caps)}")

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError as e:
            log(f"[BADJSON] {e} :: {line[:200]}")
            continue

        method = msg.get("method")
        msg_id = msg.get("id")

        if method is None:  # 响应行，忽略
            continue

        if method == "initialize":
            reply(
                msg_id,
                {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "capability-forms", "version": "0.1.0-spike"},
                },
            )
        elif method in ("notifications/initialized", "notifications/cancelled"):
            pass
        elif method == "tools/list":
            reply(msg_id, {"tools": [tool_def(c) for c in caps.values()]})
        elif method == "tools/call":
            params = msg.get("params") or {}
            name = params.get("name")
            args = params.get("arguments") or {}
            cap = caps.get(name)
            if cap is None:
                reply(
                    msg_id,
                    {
                        "content": [{"type": "text", "text": f"未声明的能力：{name}"}],
                        "isError": True,
                    },
                )
                continue
            ok, text = run_cap(cap, args)
            reply(msg_id, {"content": [{"type": "text", "text": text}], "isError": not ok})
        else:
            reply_err(msg_id, -32601, f"未实现的方法：{method}")

    return 0


if __name__ == "__main__":
    sys.exit(main())
