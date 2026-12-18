#!/usr/bin/env python3
"""ADR-043 M1 真机冒烟 v3（无 API key 环境）：
聚焦 TUI 可验证面：切换回显 / off 回显 / /status 模式行 / 非法值 fail-loud / /plan 补全。
journal 持久化与 resume 恢复由 #183 单测（append_mode/last_mode/v3 兼容）+ #186 单测覆盖。"""
import os, pty, sys, time, select, fcntl, termios, struct, re

BIN="/Users/liangbo/Development/onedotnet/sox.bot/target/debug/soxbot"; HOME="/tmp/soxbot-alias-smoke"
def read_all(fd,t):
    out=b""; end=time.time()+t
    while time.time()<end:
        r,_,_=select.select([fd],[],[],0.2)
        if r:
            try: c=os.read(fd,65536)
            except OSError: break
            if not c: break
            out+=c; end=time.time()+t
    return out
def clean(b):
    b=re.sub(rb"\x1b\][^\x07\x1b]*(\x07|\x1b\\)",b"",b)
    return re.sub(rb"\x1b\[[0-9;?]*[A-Za-z]",b"",b).decode("utf-8","replace")
results=[]
def check(n,ok,ev=""):
    results.append((n,ok)); print(("PASS " if ok else "FAIL ")+n+((" | "+ev[:200].replace("\n"," ")) if ev else ""))
env=dict(os.environ); env["SOXBOT_HOME"]=HOME; env["LC_ALL"]="zh_CN.UTF-8"; env["TERM"]="xterm-256color"
pid,fd=pty.fork()
if pid==0: os.execve(BIN,[BIN,"--tui-mode","regular"],env)
fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack("HHHH",24,80,0,0))
read_all(fd,4.0)

# ① /plan ⇒ 回显 normal → plan
os.write(fd,"/plan".encode()); time.sleep(0.4); read_all(fd,0.3); os.write(fd,b"\r")
c=clean(read_all(fd,3.0))
check("1: /plan echo 'normal → plan'", ("normal → plan" in c or "normal -> plan" in c), c)
os.write(fd,b"\x15"); time.sleep(0.3); read_all(fd,0.4)

# ② /status ⇒ 含「会话模式」行（值 plan）
os.write(fd,"/status".encode()); time.sleep(0.4); read_all(fd,0.3); os.write(fd,b"\r")
s=clean(read_all(fd,2.5))
ok2 = "模式" in s and "plan" in s
check("2: /status shows 会话模式 plan", ok2, s)
os.write(fd,b"\x15"); time.sleep(0.3); read_all(fd,0.4)

# ③ /plan abc（非法值）⇒ fail-loud 提示，不切换
os.write(fd,"/plan abc".encode()); time.sleep(0.4); read_all(fd,0.3); os.write(fd,b"\r")
e=clean(read_all(fd,2.0))
check("3: /plan abc fail-loud", ("未知" in e or "unknown" in e.lower() or "无效" in e or "不支持" in e), e)
os.write(fd,b"\x15"); time.sleep(0.3); read_all(fd,0.4)

# ④ /status 仍为 plan（非法值未改状态）
os.write(fd,"/status".encode()); time.sleep(0.4); read_all(fd,0.3); os.write(fd,b"\r")
s2=clean(read_all(fd,2.5))
check("4: mode unchanged after bad value", ("模式" in s2 and "plan" in s2), s2)
os.write(fd,b"\x15"); time.sleep(0.3); read_all(fd,0.4)

# ⑤ /plan off ⇒ 回显恢复 normal
os.write(fd,"/plan off".encode()); time.sleep(0.4); read_all(fd,0.3); os.write(fd,b"\r")
o=clean(read_all(fd,2.5))
check("5: /plan off echo", ("normal" in o.lower()), o)

# ⑥ /pl 补全 ⇒ /plan 出现（模式命令面）
os.write(fd,b"\x15"); time.sleep(0.3)
os.write(fd,"/pl".encode()); time.sleep(0.6)
comp=clean(read_all(fd,1.5))
check("6: /pl completion shows /plan", ("/plan" in comp), comp[-160:])
os.write(fd,b"\x1b"); time.sleep(0.2); os.write(fd,b"\x15"); time.sleep(0.4); read_all(fd,0.5)

# 退出
os.write(fd,b"\x03"); time.sleep(0.4); os.write(fd,b"\x03"); time.sleep(1.0)
try: read_all(fd,1.0)
except OSError: pass
failed=[r for r in results if not r[1]]
print(f"\n== summary: {len(results)-len(failed)}/{len(results)} passed ==")
sys.exit(1 if failed else 0)
