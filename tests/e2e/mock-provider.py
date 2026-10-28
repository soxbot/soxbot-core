#!/usr/bin/env python3
"""#152 TC-AC12-1 mock provider —— 异常网关注入器（e2e.sh --mock-hang 用）。

用法：mock-provider.py <scenario> <port>
  banner : 每次请求回 200 + HTML banner（有 Content-Length）⇒ InvalidPayload ×4（1+3 重试）
  empty  : 每次请求回 200 + 空体（无 Content-Length）⇒ EmptyResponse ×4
  hang   : accept 后不回任何字节（等客户端首字节超时 ⇒ Timeout(FirstByte)）
  canned : 正常应答——SSE 流（思考增量 reasoning_content + 正文 content +
           finish_reason=stop + [DONE]），供 fullscreen E2E（方案A item 4，
           case-tui-fullscreen-vt100.sh）驱动完整 TUI 回合

对端侧独立观察（ADR-029 §8 教训）：连接数打到 stdout（每个 accept 一行），
供 e2e 断言「请求计数」（重试语义：失败面 4 连接 = 1 原始 + 3 重试）。
"""
import contextlib
import json
import socket
import sys
import threading
import time

BANNER = b"<!DOCTYPE html><html><body>e2e-gateway-banner-page</body></html>"

RESP = {
    "banner": (
        b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: "
        + str(len(BANNER)).encode()
        + b"\r\nConnection: close\r\n\r\n" + BANNER
    ),
    "empty": b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n",
}

E2E_SENTINEL_BODY = "E2E-VT100-OK"


def sse(data_obj: dict) -> bytes:
    return f"data: {json.dumps(data_obj, ensure_ascii=False)}\n\n".encode()


def _canned_stream() -> bytes:
    """正常回合：思考增量 → 正文增量 → finish_reason=stop → [DONE]。"""
    return (
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n"
        + sse({"choices": [{"index": 0,
                            "delta": {"role": "assistant",
                                      "reasoning_content": "step-by-step"}}]})
        + sse({"choices": [{"index": 0, "delta": {"content": E2E_SENTINEL_BODY}}]})
        + sse({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]})
        + b"data: [DONE]\n\n"
    )


def handle(conn: socket.socket, scenario: str) -> None:
    print("CONN", flush=True)  # 对端观察：一个 accept = 一次请求
    try:
        conn.settimeout(5)
        buf = b""
        while b"\r\n\r\n" not in buf:
            chunk = conn.recv(4096)
            if not chunk:
                break
            buf += chunk
        if scenario == "hang":
            # 不回任何字节；挂住 120s（客户端首字节超时先到；进程随后被杀）。
            conn.settimeout(120)
            with contextlib.suppress(OSError):
                conn.recv(4096)
            time.sleep(120)
        elif scenario == "canned":
            conn.sendall(_canned_stream())
        else:
            conn.sendall(RESP[scenario])
    except OSError:
        pass
    finally:
        with contextlib.suppress(OSError):
            conn.close()


def serve(scenario: str, port: int) -> None:
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", port))
    srv.listen(8)
    print("READY", flush=True)

    while True:
        try:
            conn, _ = srv.accept()
        except OSError:
            break
        threading.Thread(target=handle, args=(conn, scenario), daemon=True).start()


if __name__ == "__main__":
    serve(sys.argv[1], int(sys.argv[2]))
