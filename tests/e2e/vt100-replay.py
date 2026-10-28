#!/usr/bin/env python3
"""最小 VT100/xterm 屏幕回放器（方案A item 4；fullscreen TUI E2E 的断言引擎）。

借鉴 codex-rs 的 vt100 虚拟终端断言思路：把 TUI 写进 PTY 的**原始字节流**回放成
**屏幕文本**，让 alt-screen 内容可 grep/可断言（解决备用屏字节流不可检索的缺口）。

设计边界（按需最小，不追全量终端仿真）：
  - 覆盖本仓 `shell-tui/src/screen.rs` + 渲染链实际发出的序列子集：
    CSI `H/f`（CUP）、`A/B/C/D`（光标）、`J`（ED）、`K`（EL）、`m`（SGR，忽略——
    零回退红线：SGR 不得改变文本列）、`?1049h/l`（alt-screen 双缓冲）、
    `?7h/l`（DECAWM，仅记状态：off 时超界字符覆盖最后一列不推进光标）。
  - OSC（`ESC ]`）读到 BEL/ST 整段吞掉（不占列）；`ESC (`/`)`/`#`/单字符转义吃掉。
  - 东亚宽字符占 2 列（简表；Ambiguous（①、─、❯、⠋ 等）按 1 列——Western 终端惯例）。
  - 两个缓冲：`--buffer alt`（默认；`?1049h` 后的自绘屏幕最终帧）与
    `--buffer main`（退出备用屏后 `leave_dump` 写入的主屏最终帧）。

用法：vt100-replay.py <raw_bytes_file> <cols> <rows> [--buffer alt|main]
输出：最终屏幕逐行（rstrip 尾空白；空行保留）。

可移植：仅标准库；python3 >= 3.8；不依赖第三方（门禁零外部依赖纪律）。
"""
import sys

# ── 东亚宽字符简表（East Asian Wide/Fullwidth；Ambiguous 一律 1 列） ──
WIDE_RANGES = (
    (0x1100, 0x115F), (0x2E80, 0x303E), (0x3041, 0x33FF),
    (0x3400, 0x4DBF), (0x4E00, 0x9FFF), (0xA000, 0xA4CF),
    (0xAC00, 0xD7A3), (0xF900, 0xFAFF), (0xFE10, 0xFE19),
    (0xFE30, 0xFE6F), (0xFF00, 0xFF60), (0xFFE0, 0xFFE6),
    (0x1F300, 0x1F64F), (0x1F900, 0x1F9FF), (0x20000, 0x3FFFD),
)
COMBINING = ((0x0300, 0x036F), (0x200B, 0x200F), (0xFE00, 0xFE0F))


def char_width(cp: int) -> int:
    for lo, hi in COMBINING:
        if lo <= cp <= hi:
            return 0
    for lo, hi in WIDE_RANGES:
        if lo <= cp <= hi:
            return 2
    return 1


class Screen:
    """一个缓冲（rows × cols 的字符格 + 光标 + autowrap 状态）。"""

    def __init__(self, cols: int, rows: int):
        self.cols = cols
        self.rows = rows
        self.grid = [[" "] * cols for _ in range(rows)]
        self.row = 0
        self.col = 0

    def scroll_up(self) -> None:
        self.grid.pop(0)
        self.grid.append([" "] * self.cols)

    def put(self, ch: str) -> None:
        w = char_width(ord(ch))
        if w == 0:  # 组合字符：叠加到前一列，不推进
            if self.col > 0:
                self.grid[self.row][self.col - 1] += ch
            return
        if self.col >= self.cols:  # DECAWM off 语义：覆盖最后一列、光标不推进
            self.grid[self.row][self.cols - 1] = ch
            return
        self.grid[self.row][self.col] = ch
        if w == 2 and self.col + 1 < self.cols:
            self.grid[self.row][self.col + 1] = ""  # 宽字符右半占位
            self.col += 2
        else:
            self.col += 1

    def erase_line(self, mode: int) -> None:
        if mode == 0:
            for c in range(self.col, self.cols):
                self.grid[self.row][c] = " "
        elif mode == 1:
            for c in range(0, min(self.col + 1, self.cols)):
                self.grid[self.row][c] = " "
        else:
            self.grid[self.row] = [" "] * self.cols

    def erase_display(self, mode: int) -> None:
        if mode == 2 or mode == 3:
            self.grid = [[" "] * self.cols for _ in range(self.rows)]
        elif mode == 0:
            self.erase_line(0)
            for r in range(self.row + 1, self.rows):
                self.grid[r] = [" "] * self.cols
        elif mode == 1:
            self.erase_line(1)
            for r in range(0, self.row):
                self.grid[r] = [" "] * self.cols

    def render(self) -> str:
        return "\n".join("".join(cell for cell in line).rstrip() for line in self.grid)


def replay(data: bytes, cols: int, rows: int) -> tuple[Screen, Screen]:
    """回放字节流 → (alt缓冲最终帧, 主缓冲最终帧)。"""
    main_buf = Screen(cols, rows)
    alt_buf = Screen(cols, rows)
    cur = main_buf  # 尚未进备用屏的字节写主屏（dump 段即如此）
    autowrap = True
    i, n = 0, len(data)
    while i < n:
        b = data[i]
        if b == 0x1B:  # ESC
            if i + 1 >= n:
                break
            nxt = data[i + 1]
            if nxt == ord("["):  # CSI
                j = i + 2
                params = bytearray()
                while j < n and (0x30 <= data[j] <= 0x3F):  # 0-9 ; ? < = >
                    params.append(data[j])
                    j += 1
                inter = bytearray()
                while j < n and (0x20 <= data[j] <= 0x2F):  # 中间字节
                    inter.append(data[j])
                    j += 1
                if j >= n:
                    break
                final = data[j]
                i = j + 1
                pstr = params.decode("ascii", "replace")
                private = pstr.startswith("?")
                nums = pstr.lstrip("?")
                args = [int(x) if x.isdigit() else 0 for x in nums.split(";")] if nums else []
                arg = lambda k: args[k] if k < len(args) and args[k] else 0
                if private:
                    if final == ord("h") and nums == "1049":  # 进备用屏
                        alt_buf.row, alt_buf.col = 0, 0
                        cur = alt_buf
                    elif final == ord("l") and nums == "1049":  # 退备用屏
                        cur = main_buf
                    elif final == ord("l") and nums == "7":
                        autowrap = False
                    elif final == ord("h") and nums == "7":
                        autowrap = True
                    # 其余私有模式（2026 同步输出 / 1002 鼠标 / 2004 括贴 …）不占屏
                elif final in (ord("H"), ord("f")):  # CUP（1-based）
                    cur.row = min(max(arg(0) - 1, 0), rows - 1)
                    cur.col = min(max(arg(1) - 1, 0), cols - 1)
                elif final == ord("A"):
                    cur.row = max(cur.row - max(arg(0), 1), 0)
                elif final == ord("B"):
                    cur.row = min(cur.row + max(arg(0), 1), rows - 1)
                elif final == ord("C"):
                    cur.col = min(cur.col + max(arg(0), 1), cols - 1)
                elif final == ord("D"):
                    cur.col = max(cur.col - max(arg(0), 1), 0)
                elif final == ord("G"):  # CHA（列绝对）
                    cur.col = min(max(arg(0) - 1, 0), cols - 1)
                elif final == ord("J"):
                    cur.erase_display(arg(0))
                elif final == ord("K"):
                    cur.erase_line(arg(0))
                # `m`（SGR）与其余 final：不占列、不改文本（零回退边界）
            elif nxt == ord("]"):  # OSC：读到 BEL 或 ST
                j = i + 2
                while j < n:
                    if data[j] == 0x07:
                        j += 1
                        break
                    if data[j] == 0x1B and j + 1 < n and data[j + 1] == ord("\\"):
                        j += 2
                        break
                    j += 1
                i = j
            elif nxt in (ord("("), ord(")"), ord("#"), ord("%"), ord("/")):
                i = i + 3  # 两字节参数的转义族，整段吞掉
            else:  # 单字符转义（\x1b=、\x1b>、\x1b7、\x1b8 …）
                i = i + 2
        elif b == 0x0D:  # CR
            cur.col = 0
            i += 1
        elif b == 0x0A:  # LF（本仓 dump 用 \r\n；自绘帧内不裸发 LF）
            cur.row += 1
            if cur.row >= rows:
                cur.scroll_up()
                cur.row = rows - 1
            i += 1
        elif b == 0x08:  # BS
            cur.col = max(cur.col - 1, 0)
            i += 1
        elif b == 0x07 or b == 0x00:  # BEL / NUL
            i += 1
        elif b < 0x20:  # 其余控制字符（\t 当 1 列推进的近似——本仓不产生）
            i += 1
        else:
            # UTF-8 解码一个码点
            length = 1
            if b >= 0xF0:
                length = 4
            elif b >= 0xE0:
                length = 3
            elif b >= 0xC0:
                length = 2
            chunk = data[i:i + length]
            i += length
            try:
                ch = chunk.decode("utf-8")
            except UnicodeDecodeError:
                continue
            for c in ch:
                cur.put(c)
    return alt_buf, main_buf


def main() -> int:
    args = sys.argv[1:]
    if len(args) < 3:
        print(__doc__)
        return 2
    path, cols, rows = args[0], int(args[1]), int(args[2])
    buf = "alt"
    if "--buffer" in args:
        k = args.index("--buffer")
        buf = args[k + 1] if k + 1 < len(args) else "alt"
    data = open(path, "rb").read()
    alt, main = replay(data, cols, rows)
    print((alt if buf == "alt" else main).render())
    return 0


if __name__ == "__main__":
    sys.exit(main())
