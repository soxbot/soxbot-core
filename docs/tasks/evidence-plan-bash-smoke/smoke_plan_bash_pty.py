#!/usr/bin/env python3
"""ADR-044 M2-C：plan 模式 bash 白名单真机冒烟（无 API key 环境）。

无 key 下模型回合不可驱动 ⇒ bash 工具的真实执行/拒绝由
core 单测 adr044_plan_bash_allowlist_wiring（执行面）+ adr044_plan_bash_allowlist
（判定函数）覆盖；本冒烟聚焦 TUI 可验证面：
① /plan 切换回显 ② /status 模式行 ③ 层6 模式段文案随白名单更新（/view-prompt）
④ /plan off 恢复 ⑤ /pl 补全含 /plan。
教训沿 evidence-mode-smoke：winsize 必设、先输入后读、Ctrl-U 清行、双 Ctrl-C 退出。"""
import os, pty, sys, time, select, fcntl, termios, struct, re

BIN=os.path.abspath(os.path.join(os.path.dirname(__file__),"../../.."))+"/target/debug/soxbot"
HOME="/tmp/soxbot-alias-smoke"
def read_all(fd,t):
    # 总时长硬上限（不因持续到达续期——/view-prompt 23k 输出会拖死读窗）。
    out=b""; end=time.time()+t
    while time.time()<end:
        r,_,_=select.select([fd],[],[],0.2)
        if r:
            try: c=os.read(fd,65536)
            except OSError: break
            if not c: break
            out+=c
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

# ② /status ⇒ 模式行 plan
os.write(fd,"/status".encode()); time.sleep(0.4); read_all(fd,0.3); os.write(fd,b"\r")
s=clean(read_all(fd,2.5))
check("2: /status shows plan", ("模式" in s and "plan" in s), s)
os.write(fd,b"\x15"); time.sleep(0.3); read_all(fd,0.4)

# ③ /view-prompt ⇒ 层6 模式段含白名单措辞（bash allowlist-only；M2-B 文案）
#    注：视图前缀 23k+，段在尾部——读窗 8s 保证读到底。
os.write(fd,"/view-prompt".encode()); time.sleep(0.4); read_all(fd,0.3); os.write(fd,b"\r")
v=clean(read_all(fd,8.0))
ok3 = "Session mode: PLAN" in v and ("allowlist" in v or "read-only commands" in v)
check("3: /view-prompt mode segment mentions bash allowlist", ok3, v[-400:] if ok3 else v[:300])
os.write(fd,b"\x15"); time.sleep(0.3); read_all(fd,0.4)

# ④ /plan off ⇒ 恢复 normal
os.write(fd,"/plan off".encode()); time.sleep(0.4); read_all(fd,0.3); os.write(fd,b"\r")
o=clean(read_all(fd,2.5))
check("4: /plan off echo normal", ("normal" in o.lower()), o)
os.write(fd,b"\x15"); time.sleep(0.3); read_all(fd,0.4)

# ⑤ /status ⇒ 模式行 normal（off 生效）
os.write(fd,"/status".encode()); time.sleep(0.4); read_all(fd,0.3); os.write(fd,b"\r")
s2=clean(read_all(fd,2.5))
check("5: /status shows normal after off", ("模式" in s2 and "normal" in s2), s2)
os.write(fd,b"\x15"); time.sleep(0.3); read_all(fd,0.4)

# ⑥ /pl 补全 ⇒ /plan 可达
os.write(fd,"/pl".encode()); time.sleep(0.6)
comp=clean(read_all(fd,1.5))
check("6: /pl completion shows /plan", ("/plan" in comp), comp[-160:])
os.write(fd,b"\x1b"); time.sleep(0.2); os.write(fd,b"\x15"); time.sleep(0.4); read_all(fd,0.5)

# 退出（双 Ctrl-C）
os.write(fd,b"\x03"); time.sleep(0.4); os.write(fd,b"\x03"); time.sleep(1.0)
try: read_all(fd,1.0)
except OSError: pass
failed=[r for r in results if not r[1]]
print(f"\n== summary: {len(results)-len(failed)}/{len(results)} passed ==")
sys.exit(1 if failed else 0)
