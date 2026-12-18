#!/usr/bin/env python3
"""/plan 别名真机 PTY 冒烟（#150 T5 同式：winsize 24×80 + TIOCSWINSZ 符号名）。"""
import os, pty, sys, time, select, re, fcntl, termios, struct

BIN = "target/debug/soxbot"
HOME = "/tmp/soxbot-alias-smoke"

def read_all(fd, t):
    out=b""; end=time.time()+t
    while time.time()<end:
        r,_,_=select.select([fd],[],[],0.2)
        if r:
            try: c=os.read(fd,65536)
            except OSError: break
            if not c: break
            out+=c; end=time.time()+t
    return out

def ansi_clean(b):
    b = re.sub(rb"\x1b\][^\x07\x1b]*(\x07|\x1b\\)", b"", b)
    b = re.sub(rb"\x1b\[[0-9;?]*[A-Za-z]", b"", b)
    return b

env = dict(os.environ); env["SOXBOT_HOME"]=HOME; env["LC_ALL"]="zh_CN.UTF-8"; env["TERM"]="xterm-256color"
pid, fd = pty.fork()
if pid == 0:
    os.execve(BIN, [BIN,"--tui-mode","regular"], env)
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))

results=[]
def check(n, ok, ev=""):
    results.append((n,ok)); print(("PASS " if ok else "FAIL ")+n+((" | "+ev) if ev else ""))

read_all(fd, 4.0)

# ① /pl ⇒ 补全出现 /plan
os.write(fd, b"/pl"); buf = ansi_clean(read_all(fd, 2.5))
check("1: /pl completion shows /plan", b"/plan" in buf)
os.write(fd, b"\x1b"); time.sleep(0.3); os.write(fd, b"\x15"); time.sleep(0.3); read_all(fd, 1.0)

# ② /plan 提交 ⇒ ⓘ 技能：socratic-plan
os.write(fd, "/plan 用一句话确认你已进入规划模式".encode())
time.sleep(0.5); read_all(fd, 0.5); os.write(fd, b"\r")
mb = b""
end = time.time()+15
while time.time()<end:
    mb += read_all(fd, 1.5)
    if b"socratic-plan" in ansi_clean(mb): break
check("2: /plan echoes skill socratic-plan", b"socratic-plan" in ansi_clean(mb))
time.sleep(2.0); mb += read_all(fd, 2.0)

# ③ Ctrl-C 两步清空 ⇒ 清行后 /debug 提交 ⇒ ⓘ 技能：systematic-debug
os.write(fd, b"\x15"); time.sleep(0.3)          # 清行（Ctrl-C 空行=退出，不可用）
os.write(fd, "/debug".encode()); time.sleep(0.5); read_all(fd, 0.4); os.write(fd, b"\r")
db = b""; end = time.time()+15
while time.time()<end:
    db += read_all(fd, 1.5)
    if b"systematic-debug" in ansi_clean(db): break
check("3: /debug echoes skill systematic-debug", b"systematic-debug" in ansi_clean(db))
time.sleep(2.0); db += read_all(fd, 2.0)

# ④ Ctrl-C 清空 ⇒ /review ⇒ fail-loud 歧义提示（裁定 1=C）且未发起运行
os.write(fd, b"\x15"); time.sleep(0.3); read_all(fd, 0.8)
os.write(fd, "/review".encode()); time.sleep(0.5); read_all(fd, 0.4); os.write(fd, b"\r")
rb = read_all(fd, 3.0)
clean = ansi_clean(rb)
amb = ("歧义" in clean.decode("utf-8","replace")) or ("code-review" in clean.decode("utf-8","replace") and "pr-review" in clean.decode("utf-8","replace"))
check("4: /review fails loud on ambiguity", amb)
time.sleep(1.0); rb += read_all(fd, 1.0)

# 退出
os.write(fd, b"\x03"); time.sleep(0.5); os.write(fd, b"\x03"); time.sleep(1.0)
try: read_all(fd, 1.5)
except OSError: pass

failed=[r for r in results if not r[1]]
print(f"\n== summary: {len(results)-len(failed)}/{len(results)} passed ==")
sys.exit(1 if failed else 0)
