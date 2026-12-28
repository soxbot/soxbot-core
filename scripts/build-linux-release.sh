#!/bin/bash
# scripts/build-linux-release.sh — macOS 上交叉编译 Linux release 并部署
#
# 用法：
#   bash scripts/build-linux-release.sh                     # 只构建，产物在 target/<triple>/release/soxbot
#   bash scripts/build-linux-release.sh --deploy home-dev-host-1
#   bash scripts/build-linux-release.sh --deploy home-dev-host-1 --clean
#   bash scripts/build-linux-release.sh --skip-build --deploy home-dev-host-1   # 复用已有产物（需通过产物校验）
#
# 环境变量：
#   SOXBOT_TARGET   目标三元组（默认 x86_64-unknown-linux-gnu；另支持 aarch64-unknown-linux-gnu）
#   SOXBOT_DEPLOY   与 --deploy 等价
#   SOXBOT_ALLOW_DIRTY=1   允许脏工作区构建（版本注入 <hash>-dirty；默认拒绝，防 WIP 混入产物）
#
# 原理（为什么不能只设 CARGO_TARGET_*_LINKER）：
#   cc crate（rquickjs-sys 的 C 代码、rusqlite bundled SQLite）会把 Rust 三元组
#   `--target=x86_64-unknown-linux-gnu` 传给编译器；zig 不认识 `unknown` 段，
#   会报 `UnknownOperatingSystem`。故本脚本生成一个 shim，把 `--target=<rust-triple>`
#   改写为 zig 能听懂的 `-target x86_64-linux-gnu`，并把 CC/AR/LINKER 都指向它。
#   版本注入走 crates/cli/src/lib.rs 的 SOXBOT_BUILD_HASH（`git rev-parse --short HEAD`）。
#
# 部署：scp 到远端 ~/.local/bin/.soxbot-new-<hash> 暂存 → 备份现役 → mv 原子替换
#   （Linux 上 mv 换 inode，正在运行的旧进程不受影响）→ sha256 比对 + --version/--help 冒烟。
#   本脚本只部署、不重启、不杀进程。
#
# exit 0 = 构建（与部署）成功；非 0 = 前置缺失 / 构建失败 / 产物校验失败 / 部署失败（fail-closed）。
# 本脚本仅本地执行；仓库禁 CI pipeline（铁律 R1）。
set -u -o pipefail

RED='' GREEN='' YELLOW='' NC=''
if [ -t 1 ]; then
  RED='\033[31m'; GREEN='\033[32m'; YELLOW='\033[33m'; NC='\033[0m'
fi
say()  { printf '%b\n' "$*"; }
fail() { printf '%b\n' "${RED}[build-linux] ✘ $*${NC}" >&2; exit 1; }
ok()   { printf '%b\n' "${GREEN}[build-linux] ✔ $*${NC}"; }
warn() { printf '%b\n' "${YELLOW}[build-linux] ⚠ $*${NC}"; }

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${ROOT_DIR}" || fail "无法进入仓库根目录：${ROOT_DIR}"

TRIPLE="${SOXBOT_TARGET:-x86_64-unknown-linux-gnu}"
DEPLOY_HOST="${SOXBOT_DEPLOY:-}"
DO_BUILD=1
DO_CLEAN=0

while [ $# -gt 0 ]; do
  case "$1" in
    --deploy) [ $# -ge 2 ] || fail "--deploy 需要一个主机别名"; DEPLOY_HOST="$2"; shift 2 ;;
    --deploy=*) DEPLOY_HOST="${1#--deploy=}"; shift ;;
    --clean) DO_CLEAN=1; shift ;;
    --skip-build) DO_BUILD=0; shift ;;
    --target) [ $# -ge 2 ] || fail "--target 需要一个三元组"; TRIPLE="$2"; shift 2 ;;
    -h|--help)
      sed -n '2,30p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) fail "未知参数：$1（见 --help）" ;;
  esac
done

# rust 三元组 → zig 三元组（仅这两条已验证；新增须先在目标机验证）
case "${TRIPLE}" in
  x86_64-unknown-linux-gnu)  ZIG_TRIPLE="x86_64-linux-gnu" ;;
  aarch64-unknown-linux-gnu) ZIG_TRIPLE="aarch64-linux-gnu" ;;
  *) fail "不支持的目标三元组：${TRIPLE}（仅 x86_64 / aarch64 的 Linux-gnu）" ;;
esac
TRIPLE_UPPER="$(printf '%s' "${TRIPLE}" | tr 'a-z' 'A-Z' | tr '-' '_')"

# --- 1. 工具链检测 ---------------------------------------------------------
command -v cargo >/dev/null 2>&1 || fail "未检测到 cargo。请先安装 Rust 工具链：https://rustup.rs"
command -v zig   >/dev/null 2>&1 || fail "未检测到 zig（交叉编译 C 代码 / 链接必需）。请安装 zig 0.17.x（brew install zig）"
command -v git   >/dev/null 2>&1 || fail "未检测到 git（版本 hash 注入必需）"
if ! rustup target list --installed 2>/dev/null | grep -qx "${TRIPLE}"; then
  fail "未安装目标 ${TRIPLE}。请运行：rustup target add ${TRIPLE}"
fi

# --- 2. 版本 hash 与脏工作区守卫 --------------------------------------------
HASH="$(git rev-parse --short HEAD 2>/dev/null)" || fail "git rev-parse 失败"
[ -n "${HASH}" ] || fail "git rev-parse 返回空 hash"
DIRTY=0
if [ -n "$(git status --porcelain 2>/dev/null)" ]; then DIRTY=1; fi
if [ "${DIRTY}" -eq 1 ] && [ "${SOXBOT_ALLOW_DIRTY:-0}" != "1" ]; then
  fail "工作区有未提交改动——构建会把它们编进二进制，拒绝继续。先提交或 stash；确需脏构建请设 SOXBOT_ALLOW_DIRTY=1"
fi
if [ "${DIRTY}" -eq 1 ]; then
  HASH="${HASH}-dirty"
  warn "脏工作区构建：版本注入 ${HASH}（产物不可与干净提交等同）"
fi

OUT="${ROOT_DIR}/target/${TRIPLE}/release/soxbot"

# --- 3. 生成 zig shim 并构建 -------------------------------------------------
SHIM_DIR="${TMPDIR:-/tmp}soxbot-zig-cc"
SHIM="${SHIM_DIR}/zig-cc-${TRIPLE_UPPER}.sh"
cleanup() { rm -f "${SHIM}"; rmdir "${SHIM_DIR}" 2>/dev/null || true; }
trap cleanup EXIT
mkdir -p "${SHIM_DIR}" || fail "无法创建 shim 目录：${SHIM_DIR}"
cat > "${SHIM}" <<EOF
#!/bin/bash
# 生成于 scripts/build-linux-release.sh：cc crate 会传 --target=<rust-triple>，zig 不认识，
# 改写为 zig 三元组后 exec zig cc。不要手动编辑（每次构建重新生成）。
args=()
for a in "\$@"; do
  case "\$a" in
    --target=*) args+=("-target" "${ZIG_TRIPLE}") ;;
    *) args+=("\$a") ;;
  esac
done
exec zig cc -target "${ZIG_TRIPLE}" "\${args[@]}"
EOF
chmod +x "${SHIM}" || fail "shim 无法置可执行：${SHIM}"

if [ "${DO_BUILD}" -eq 1 ]; then
  if [ "${DO_CLEAN}" -eq 1 ]; then
    say "[build-linux] --clean：删除旧产物 target/${TRIPLE}/release（防误传过期二进制）"
    rm -f "${OUT}"
  fi
  BUILD_START="$(date +%s)"
  say "[build-linux] 构建 ${TRIPLE} release（SOXBOT_BUILD_HASH=${HASH}，CC/LINKER=shim）…"
  # 环境变量名含 ${TRIPLE_UPPER}，bash 不支持 CARGO_TARGET_${VAR}_CC=... 这种
  # 动态前缀赋值（会把整串当文件名）；必须用 export "NAME=value" 形式。
  # cc-rs 只读 CC_<triple> / TARGET_CC / CC（日志实证：CARGO_TARGET_*_CC 不被转发
  # 进 build script），故三形式都设；LINKER 走 Cargo 自己的 CARGO_TARGET_*_LINKER。
  export "CARGO_TARGET_${TRIPLE_UPPER}_CC=${SHIM}"
  export "CC_${TRIPLE_UPPER}=${SHIM}"
  export "CC=${SHIM}"
  export "CARGO_TARGET_${TRIPLE_UPPER}_AR=zig ar"
  export "AR_${TRIPLE_UPPER}=zig ar"
  export "AR=zig ar"
  export "CARGO_TARGET_${TRIPLE_UPPER}_LINKER=${SHIM}"
  export SOXBOT_BUILD_HASH="${HASH}"
  cargo build --release --target "${TRIPLE}" -p soxbot-cli \
    || fail "cargo build 失败（未部署任何文件）"
  # 构建成功但产物未更新 = 旧二进制冒充新产物，拒绝继续
  if [ ! -f "${OUT}" ] || [ "$(stat -f %m "${OUT}" 2>/dev/null || stat -c %Y "${OUT}")" -le "${BUILD_START}" ]; then
    fail "构建退出码为 0 但产物 ${OUT} 未更新——拒绝使用可能过期的旧产物"
  fi
  ok "构建完成：${OUT}"
fi

# --- 4. 产物校验（部署前必须过；--skip-build 复用产物时同样校验）-------------
[ -f "${OUT}" ] || fail "产物不存在：${OUT}（先去掉 --skip-build 构建）"
FILE_OUT="$(file -b "${OUT}")"
case "${FILE_OUT}" in
  ELF*64-bit*) ok "ELF 校验通过：${FILE_OUT}" ;;
  *) fail "产物不是 64 位 ELF：${FILE_OUT}" ;;
esac
STRINGS_OUT="$(strings "${OUT}" 2>/dev/null)"
# panic 落盘路径是 PathBuf::join 动态拼出的，strings 里不会出现完整字串；
# 校验两个片段（"panics" 目录 + "panics.log" 文件名）同时存在即可。
# 用 case 模式匹配而非 `printf | grep -q`：脚本开了 pipefail，grep -q 提前匹配
# 会让 printf 收到 SIGPIPE、整条管道判失败（实测误报）。case 不走管道，无此问题。
case "${STRINGS_OUT}" in
  *panics.log*) ;;
  *) fail "产物未包含 panic 落盘标记 panics.log（疑似旧构建产物）" ;;
esac
case "${STRINGS_OUT}" in
  *panics*) ;;
  *) fail "产物未包含 panic 落盘标记 panics（疑似旧构建产物）" ;;
esac
case "${STRINGS_OUT}" in
  *"${HASH}"*) ;;
  *) fail "产物未包含注入的构建 hash ${HASH}（疑似旧构建产物）" ;;
esac
case "${STRINGS_OUT}" in
  *soxbot*) ;;
  *) fail "产物 strings 异常（未见 soxbot 标记）" ;;
esac
if command -v shasum >/dev/null 2>&1; then
  LOCAL_SHA="$(shasum -a 256 "${OUT}" | awk '{print $1}')"
else
  LOCAL_SHA="$(sha256sum "${OUT}" | awk '{print $1}')"
fi
ok "产物校验通过：hash=${HASH} sha256=${LOCAL_SHA}"

# --- 5. 部署（仅 --deploy 时）-------------------------------------------------
if [ -n "${DEPLOY_HOST}" ]; then
  command -v ssh >/dev/null 2>&1 || fail "未检测到 ssh"
  command -v scp >/dev/null 2>&1 || fail "未检测到 scp"
  say "[build-linux] 部署到 ${DEPLOY_HOST}:~/.local/bin/soxbot …"
  ssh -o BatchMode=yes -o ConnectTimeout=10 "${DEPLOY_HOST}" \
    'uname -m; test -d ~/.local/bin && echo bin-dir-ok' \
    | grep -q "bin-dir-ok" || fail "无法连接 ${DEPLOY_HOST} 或远端 ~/.local/bin 不存在（BatchMode 免交互）"
  REMOTE_ARCH="$(ssh -o BatchMode=yes "${DEPLOY_HOST}" 'uname -m')"
  case "${TRIPLE}" in
    x86_64-*)  [ "${REMOTE_ARCH}" = "x86_64" ]  || fail "远端架构 ${REMOTE_ARCH} 与产物 x86_64 不符" ;;
    aarch64-*) [ "${REMOTE_ARCH}" = "aarch64" ] || fail "远端架构 ${REMOTE_ARCH} 与产物 aarch64 不符" ;;
  esac
  STAGED=".local/bin/.soxbot-new-${HASH}"
  scp -q "${OUT}" "${DEPLOY_HOST}:${STAGED}" || fail "scp 上传失败（远端未改动）"
  # 远端：备份现役 → 原子 mv 换 inode（运行中的旧进程不受影响）→ sha 比对 + 冒烟
  ssh -o BatchMode=yes "${DEPLOY_HOST}" "
    set -eu
    STAGED=\"$HOME/.local/bin/.soxbot-new-${HASH}\"
    DEST=\"\$HOME/.local/bin/soxbot\"
    chmod 755 \"\$STAGED\"
    if [ -f \"\$DEST\" ]; then
      OLD_VER=\"\$(\"\$DEST\" --version 2>/dev/null || echo unknown)\"
      OLD_HASH=\"\$(printf '%s' \"\$OLD_VER\" | sed -n 's/.*-\\([0-9a-f]\\{7,\\}\\)$/\\1/p')\"
      [ -n \"\$OLD_HASH\" ] || OLD_HASH='prev'
      cp -p \"\$DEST\" \"\$DEST.bak-\$OLD_HASH\"
      echo \"backup=\$DEST.bak-\$OLD_HASH (was: \$OLD_VER)\"
    fi
    mv -f \"\$STAGED\" \"\$DEST\"
    REMOTE_SHA=\"\$(sha256sum \"\$DEST\" | awk '{print \$1}')\"
    echo \"remote_sha256=\$REMOTE_SHA\"
    \"\$DEST\" --version
    \"\$DEST\" --help >/dev/null
    echo \"help-exit=\$?\"
    RUNNING=\$(pgrep -x soxbot 2>/dev/null | wc -l | tr -d ' ')
    echo \"running-soxbot-processes=\$RUNNING\"
  " > /tmp/soxbot-deploy-${HASH}.out 2>&1 || fail "远端部署命令失败（见 /tmp/soxbot-deploy-${HASH}.out）"
  DEPLOY_OUT="$(cat /tmp/soxbot-deploy-${HASH}.out)"
  case "${DEPLOY_OUT}" in
    *"remote_sha256=${LOCAL_SHA}"*) ;;
    *) cat /tmp/soxbot-deploy-${HASH}.out >&2; fail "远端 sha256 与本地不一致或冒烟失败——请人工核对远端状态" ;;
  esac
  ok "部署完成：${DEPLOY_HOST}:~/.local/bin/soxbot（hash=${HASH}，旧进程不受影响）"
else
  say "[build-linux] 未部署（无 --deploy）。手动部署示例：bash scripts/build-linux-release.sh --deploy home-dev-host-1"
fi
exit 0
