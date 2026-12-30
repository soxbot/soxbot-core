#!/usr/bin/env bash
# ============================================================================
# build-windows-release.sh —— 在 Windows 主机上构建 release 并打出发布资产
#                              （#223 M4：MSVC 构建 + zip + SHA256SUMS.txt）
#
# **只能在 Windows 上跑**（MSVC 工具链 + Windows SDK）。在别处跑会直接退出。
#
# 用法（在 Windows 的 Git Bash / WSL 的 Windows 侧？不——必须在原生 Windows）：
#   bash scripts/build-windows-release.sh            # 构建 + 打包到 dist/
#   bash scripts/build-windows-release.sh --skip-build   # 复用已有 target/release/soxbot.exe
#   bash scripts/build-windows-release.sh --out DIR  # 指定输出目录（默认 dist/）
#
# 产物（名字与 web/install/install.ps1 的资产名一致，改名字要同步安装器）：
#   dist/soxbot-x86_64-pc-windows-msvc.zip
#   dist/SHA256SUMS.txt          ← `<sha256>  <asset>`，供安装器校验
#
# 前置：
#   · `rustup target list --installed` 含 `x86_64-pc-windows-msvc`（本机就是该 target）；
#   · protoc：`$PROTOC` 或 PATH 里有 protoc（build.rs 需要）；
#   · 依赖已 vendor / 可离线：本脚本设 `CARGO_NET_OFFLINE=true`（无网主机也能编）。
#
# 退出码：0 = 构建 + 打包 + 校验成功；1 = 失败（fail-closed）；2 = 前置不满足。
# bash 兼容性：仅 bash 3.2 可用特性；全量 `${VAR}` 书写（locale 门禁）。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${ROOT_DIR}" || exit 2

usage() { sed -n '2,26p' "$0"; }

OUT_DIR="${ROOT_DIR}/dist"
DO_BUILD=1

while [ "$#" -gt 0 ]; do
  case "$1" in
  --skip-build) DO_BUILD=0; shift ;;
  --out)
    if [ "$#" -lt 2 ]; then printf 'ERROR: --out 缺少参数\n' >&2; exit 2; fi
    OUT_DIR="$2"; shift 2 ;;
  -h | --help) usage; exit 0 ;;
  *) printf 'ERROR: 未知参数 %s（--help 查看用法）\n' "$1" >&2; exit 2 ;;
  esac
done

# ── 前置：必须是 Windows（MSVC 交叉编译产物不能在别的 OS 上产生）──────────────
uname_s="$(uname -s 2>/dev/null || printf unknown)"
case "${uname_s}" in
MINGW* | MSYS* | CYGWIN*) : ;;
*)
  printf '[build-win] 必须在原生 Windows 上运行（当前 uname=%s）\n' "${uname_s}" >&2
  printf '[build-win] 原因：MSVC 工具链 + Windows SDK 只在 Windows 上可用\n' >&2
  exit 2
  ;;
esac

ASSET="soxbot-x86_64-pc-windows-msvc.zip"
# 资产名与安装器同源：web/install/install.ps1 的 `$asset = "${Bin}-${arch}-pc-windows-msvc.zip"`
# ⇒ 改本常量前先改安装器（两处必须一致）。
INSTALLER="${ROOT_DIR}/web/install/install.ps1"
if [ -f "${INSTALLER}" ] && ! grep -q 'pc-windows-msvc\.zip' "${INSTALLER}"; then
  printf '[build-win] 安装器里的资产名与 %s 不一致（%s 无 pc-windows-msvc.zip）\n' \
    "${ASSET}" "${INSTALLER}" >&2
  exit 2
fi

if [ "${DO_BUILD}" -eq 1 ]; then
  # 版本号完整版 `x.y.z-{short-hash}`（AGENTS.md §5）：发布产物必须注入构建 hash，
  # 否则版本行回落 `x.y.z`，且 `version_check_is_enabled()` 恒假（只有正式构建才查更新）。
  # 与 scripts/build-linux-release.sh 同口径。
  #
  # 取 hash 的两条来源（先显式、后 git）：
  #   ① `SOXBOT_BUILD_HASH` 环境变量已给（无 .git 的源码副本主机走这条，业主/发布流程指定）；
  #   ② 否则从本仓库 git 取 `--short HEAD`，并要求工作区干净（防 WIP 混进产物；
  #      `SOXBOT_ALLOW_DIRTY=1` 可放行）。
  # 两条都没有 ⇒ rc=2 fail-closed（**不伪造** hash）。
  HASH="${SOXBOT_BUILD_HASH:-}"
  if [ -z "${HASH}" ]; then
    HASH="$(git -C "${ROOT_DIR}" rev-parse --short HEAD 2>/dev/null || true)"
    if [ -z "${HASH}" ]; then
      printf '[build-win] 无法确定构建 hash：无 git 仓库且未给 SOXBOT_BUILD_HASH\n' >&2
      printf '[build-win] 显式指定：SOXBOT_BUILD_HASH=<short-hash> bash %s\n' "$0" >&2
      exit 2
    fi
    if [ -n "$(git -C "${ROOT_DIR}" status --porcelain 2>/dev/null || true)" ] &&
      [ "${SOXBOT_ALLOW_DIRTY:-0}" != "1" ]; then
      printf '[build-win] 工作区不干净，拒绝构建（SOXBOT_ALLOW_DIRTY=1 可放行）\n' >&2
      exit 2
    fi
  fi
  printf '[build-win] cargo build --release --workspace（离线，SOXBOT_BUILD_HASH=%s）…\n' "${HASH}"
  CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}" SOXBOT_BUILD_HASH="${HASH}" \
    cargo build --release --workspace || {
    printf '[build-win] 构建失败\n' >&2
    exit 1
  }
fi

EXE="${ROOT_DIR}/target/release/soxbot.exe"
if [ ! -f "${EXE}" ]; then
  printf '[build-win] 缺 %s（先构建，或不要用 --skip-build）\n' "${EXE}" >&2
  exit 1
fi

mkdir -p "${OUT_DIR}" || exit 2
ZIP="${OUT_DIR}/${ASSET}"
SUMS="${OUT_DIR}/SHA256SUMS.txt"
rm -f "${ZIP}" "${SUMS}"

printf '[build-win] 打包 %s …\n' "${ASSET}"
# 用 zip（Windows Git Bash 自带）或 powershell Compress-Archive 均可；
# 取 zip 优先（确定性更好），没有就回落到 PowerShell。
if command -v zip >/dev/null 2>&1; then
  (cd "${ROOT_DIR}/target/release" && zip -q -9 "${ZIP}" soxbot.exe) || {
    printf '[build-win] zip 失败\n' >&2
    exit 1
  }
else
  # MSYS/Git Bash 下 `$EXE`/`$ZIP` 是 `/c/...` 形态，PowerShell 不认 ⇒ 先转 Windows 路径。
  exe_win="${EXE}"
  zip_win="${ZIP}"
  if command -v cygpath >/dev/null 2>&1; then
    exe_win="$(cygpath -w "${EXE}")"
    zip_win="$(cygpath -w "${ZIP}")"
  fi
  powershell -NoProfile -Command \
    "Compress-Archive -Path '${exe_win}' -DestinationPath '${zip_win}' -CompressionLevel Optimal" || {
    printf '[build-win] Compress-Archive 失败\n' >&2
    exit 1
  }
fi

# 校验和（小写十六进制 + 两空格 + 资产名，与 install.ps1 的解析一致）
if command -v sha256sum >/dev/null 2>&1; then
  sha="$(sha256sum "${ZIP}" | awk '{print $1}')"
elif command -v shasum >/dev/null 2>&1; then
  sha="$(shasum -a 256 "${ZIP}" | awk '{print $1}')"
else
  sha="$(powershell -NoProfile -Command \
    "(Get-FileHash -Algorithm SHA256 -Path '${ZIP}').Hash.ToLower()" | tr -d '\r\n ')"
fi
[ -n "${sha}" ] || { printf '[build-win] 取 SHA-256 失败\n' >&2; exit 1; }
printf '%s  %s\n' "${sha}" "${ASSET}" >"${SUMS}"

# 产物校验：zip 能被解开，且里面有 soxbot.exe
if command -v unzip >/dev/null 2>&1; then
  unzip -l "${ZIP}" | grep -q 'soxbot\.exe' || {
    printf '[build-win] zip 里没有 soxbot.exe\n' >&2
    exit 1
  }
fi

printf '[build-win] 产物：\n'
ls -l "${ZIP}" "${SUMS}" 2>/dev/null | while IFS= read -r line; do printf '  %s\n' "${line}"; done
printf '[build-win] SHA256SUMS.txt：\n  %s\n' "${sha}  ${ASSET}"
printf '[build-win] 下一步（发布）：把 %s 与 SHA256SUMS.txt 挂到对应 tag 的 GitHub Release\n' "${ASSET}"
exit 0
