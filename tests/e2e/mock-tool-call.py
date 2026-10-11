#!/usr/bin/env python3
"""ADR-030 验证 mock：工具调用场景（openai-completions）。

第 1 请求：回 SSE，assistant 发起 bash tool_call（echo ADR30_INJECT_PAYLOAD）。
第 2 请求：回 SSE，普通文本完成（finish_reason=stop）。
每个请求 body 落盘到脚本传入的隔离目录（mktemp -d）供断言（grep 边界）。

对端独立观察：每个 accept 一行 CONN（供请求计数断言）。
用法：mock-tool-call.py <port> <body_dir>
"""
import json
import os
import socket
import sys
import threading

PORT = int(sys.argv[1])
BODY_DIR = sys.argv[2]
os.makedirs(BODY_DIR, exist_ok=True)
REQ_N = 0
LOCK = threading.Lock()


def sse(data_obj: dict) -> bytes:
    return f"data: {json.dumps(data_obj)}\n\n".encode()


# 第 1 轮：assistant 发起 bash 工具调用。
TOOL_CALL_ARGS = json.dumps({"command": "echo ADR30_INJECT_PAYLOAD"})
TOOL_CALL_SSE = (
    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n"
    + sse(
        {
            "choices": [
                {
                    "index": 0,
                    "delta": {
                        "role": "assistant",
                        "tool_calls": [
                            {
                                "index": 0,
                                "id": "call_adr30",
                                "type": "function",
                                "function": {
                                    "name": "bash",
                                    "arguments": TOOL_CALL_ARGS,
                                },
                            }
                        ],
                    },
                }
            ]
        }
    )
    + sse(
        {"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}
    )
    + b"data: [DONE]\n\n"
)

# 第 2 轮：文本完成（工具结果已上 wire，本验证不关心模型回什么）。
DONE_SSE = (
    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n"
    + sse({"choices": [{"index": 0, "delta": {"content": "done"}}]})
    + sse({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]})
    + b"data: [DONE]\n\n"
)


def handle(conn: socket.socket) -> None:
    global REQ_N
    print("CONN", flush=True)
    try:
        conn.settimeout(10)
        buf = b""
        while b"\r\n\r\n" not in buf:
            chunk = conn.recv(4096)
            if not chunk:
                break
            buf += chunk
        # 读完整 body（Content-Length）。
        header, _, rest = buf.partition(b"\r\n\r\n")
        cl = 0
        for line in header.split(b"\r\n"):
            if line.lower().startswith(b"content-length:"):
                cl = int(line.split(b":", 1)[1].strip())
        body = rest
        while len(body) < cl:
            chunk = conn.recv(4096)
            if not chunk:
                break
            body += chunk
        with LOCK:
            REQ_N += 1
            n = REQ_N
        # body 落脚本传入的隔离目录（mktemp -d）供断言；不写共享 /tmp。
        with open(os.path.join(BODY_DIR, f"req-{n}.body"), "wb") as f:
            f.write(body)
        conn.sendall(TOOL_CALL_SSE if n == 1 else DONE_SSE)
    except OSError:
        # socket 对端早关/超时等常见情况：mock 不 crash（e2e 要的是已落盘 body）。
        pass
    finally:
        conn.close()


print("READY", flush=True)
srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", PORT))
srv.listen(8)
while True:
    c, _ = srv.accept()
    threading.Thread(target=handle, args=(c,), daemon=True).start()
