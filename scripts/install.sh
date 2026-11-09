#!/bin/sh
# scripts/install.sh — soxbot 一键安装（Issue #178 T1，AC-1/AC-2）
#
# 用法：
#   bash scripts/install.sh
#
# 环境变量：
#   SOXBOT_INSTALL_ROOT  cargo 安装根（默认 $HOME/.cargo/bin 语义，透传 cargo install --root）
#   SOXBOT_SKIP_BUILD    跳过构建冒烟（仅做工具链检测；调试用，不进 AC）
#
# exit 0 = 安装成功（含幂等重装）；非 0 = 环境缺失 / 构建失败（fail-closed，输出定位信息）。
# 本脚本仅本地执行；仓库禁 CI pipeline（铁律 R1）。
set -u

RED='' GREEN='' YELLOW='' NC=''
if [ -t 1 ]; then
  RED='\033[31m'; GREEN='\033[32m'; YELLOW='\033[33m'; NC='\033[0m'
fi
say()  { printf '%b\n' "$*"; }
fail() { printf '%b\n' "${RED}[install] ✘ $*${NC}" >&2; exit 1; }
ok()   { printf '%b\n' "${GREEN}[install] ✔ $*${NC}"; }
warn() { printf '%b\n' "${YELLOW}[install] ⚠ $*${NC}"; }

# --- 1. 工具链检测（rust 工具链缺失 → 明确指引） -----------------------------
command -v cargo >/dev/null 2>&1 || fail "未检测到 cargo。请先安装 Rust 工具链：https://rustup.rs （curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh）"
command -v rustc >/dev/null 2>&1 || fail "未检测到 rustc。请先安装 Rust 工具链：https://rustup.rs"

RUSTC_MAJOR=$(rustc --version | sed 's/rustc \([0-9]*\)\..*/\1/')
RUSTC_MINOR=$(rustc --version | sed 's/rustc [0-9]*\.\([0-9]*\)\..*/\1/')
# workspace rust-version = 1.96；两位数比较（96 以下即过旧）
if [ "${RUSTC_MAJOR}" != "1" ] || [ "${RUSTC_MINOR}" -lt 96 ]; then
  fail "rustc 版本过旧：$(rustc --version)。本仓库要求 rust-version = 1.96（见 Cargo.toml rust-version）。"
fi
ok "工具链就绪：$(rustc --version)"

# --- 2. 仓库根定位（脚本可从任意 cwd 调用） -----------------------------------
SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "${SCRIPT_DIR}/.." && pwd)
CRATE_DIR="${REPO_ROOT}/crates/cli"
[ -f "${CRATE_DIR}/Cargo.toml" ] || fail "未找到 ${CRATE_DIR}/Cargo.toml —— 请在 soxbot 仓库内执行本脚本。"

# --- 3. 安装（cargo install --path crates/cli） -------------------------------
ROOT_ARGS=''
if [ -n "${SOXBOT_INSTALL_ROOT:-}" ]; then
  ROOT_ARGS="--root ${SOXBOT_INSTALL_ROOT}"
  mkdir -p "${SOXBOT_INSTALL_ROOT}" || fail "无法创建安装根 ${SOXBOT_INSTALL_ROOT}"
fi

BIN_DIR="${SOXBOT_INSTALL_ROOT:-$HOME/.cargo}/bin"
if [ -x "${BIN_DIR}/soxbot" ]; then
  OLD_VER=$("${BIN_DIR}/soxbot" --version 2>/dev/null || echo '未知版本')
  warn "检测到已安装 soxbot（${OLD_VER}）—— 将覆盖重装（幂等）。"
fi

say "[install] 构建并安装（release，首次可能需要数分钟）..."
cargo install --path "${CRATE_DIR}" ${ROOT_ARGS} \
  || fail "cargo install 失败。定位：检查上方 cargo 输出的编译错误；Rust 版本要求 1.96+。"
ok "cargo install 完成 → ${BIN_DIR}/soxbot"

# --- 4. 冒烟自检：soxbot --version 输出完整版本号（正则机械断言，AC-1） --------
[ "${SOXBOT_SKIP_BUILD:-}" = "1" ] && { ok "跳过冒烟（SOXBOT_SKIP_BUILD=1）"; exit 0; }

if [ ! -x "${BIN_DIR}/soxbot" ]; then
  fail "安装后未找到 ${BIN_DIR}/soxbot —— 请检查 PATH 或 SOXBOT_INSTALL_ROOT。"
fi
VER=$("${BIN_DIR}/soxbot" --version 2>&1)
# 版本行正则：`soxbot <token>`，token 必须含数字段（x.y.z 或 x.y.z-{hash}）。
printf '%s\n' "${VER}" | grep -Eq '^soxbot [0-9]+\.[0-9]+\.[0-9]+(-[0-9a-fA-F]+)?$' \
  || fail "冒烟自检失败：'${VER}' 不符合版本号格式 x.y.z[-{hash}]（AGENTS.md §5）。"
ok "冒烟通过：${VER}"

# --- 5. PATH 提示 -------------------------------------------------------------
case ":${PATH}:" in
  *":${BIN_DIR}:"*) ;;
  *) warn "${BIN_DIR} 不在 PATH —— 请将其加入 PATH（shell rc 追加：export PATH=\"${BIN_DIR}:\$PATH\"）。" ;;
esac

ok "安装完成。运行 'soxbot' 启动 TUI；'soxbot doctor' 自检环境。"
exit 0
