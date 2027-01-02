# ============================================================================
# soxbot installer — native Windows (x64 / ARM64)
#
# Downloads the latest GitHub release binary for Windows, verifies the SHA-256
# checksum, and installs `soxbot.exe` into %LOCALAPPDATA%\soxbot, then adds
# that directory to your user PATH.
#
# 启用状态（#223 M4+M5，2026-12-30）：**已启用**——发布资产
# `soxbot-x86_64-pc-windows-gnu.zip` + `SHA256SUMS.txt` 由
# `scripts/build-windows-release.sh`（cargo zigbuild 交叉编译）产出并挂到 Release。
# ARM64 资产尚未产出（本脚本的 arch 分支保留，缺资产时下载会 fail-loud）。
#
# Env overrides:
#   $env:SOXBOT_VERSION     install a specific tag (e.g. v0.11.0); default: latest
#   $env:SOXBOT_INSTALL_DIR install directory; default: %LOCALAPPDATA%\soxbot
# ============================================================================
$ErrorActionPreference = 'Stop'

$Repo = 'soxbot/soxbot-core'
$Bin  = 'soxbot'

function Write-Err([string]$Message) {
    Write-Host "soxbot install: error: $Message" -ForegroundColor Red
    exit 1
}

# --- 1. detect arch ---------------------------------------------------------
switch ($env:PROCESSOR_ARCHITECTURE) {
    'AMD64' { $arch = 'x86_64' }
    'ARM64' { $arch = 'aarch64' }
    default { Write-Err "unsupported architecture: $($env:PROCESSOR_ARCHITECTURE)" }
}

$asset = "${Bin}-${arch}-pc-windows-gnu.zip"

# --- 2. resolve version -----------------------------------------------------
$version = $env:SOXBOT_VERSION
if (-not $version) {
    Write-Host 'soxbot install: resolving latest release…'
    $api = "https://api.github.com/repos/$Repo/releases/latest"
    try {
        $release = Invoke-RestMethod -Uri $api -Headers @{ 'User-Agent' = 'soxbot-installer' }
        $version = $release.tag_name
    } catch {
        Write-Err "could not resolve latest release from $api ($_)"
    }
}
if (-not $version) { Write-Err 'empty release tag' }
Write-Host "soxbot install: version: $version"

$base = "https://github.com/$Repo/releases/download/$version"
$tmp  = Join-Path $env:TEMP ("soxbot-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null

try {
    # --- 3. download + verify -------------------------------------------------
    Write-Host "soxbot install: downloading $asset…"
    try {
        Invoke-WebRequest -Uri "$base/$asset" -OutFile (Join-Path $tmp $asset) -UseBasicParsing
    } catch {
        Write-Err "download failed: $base/$asset (no release asset for this platform?)"
    }

    Write-Host 'soxbot install: verifying checksum…'
    try {
        Invoke-WebRequest -Uri "$base/SHA256SUMS.txt" -OutFile (Join-Path $tmp 'SHA256SUMS.txt') -UseBasicParsing
    } catch {
        Write-Err 'could not download SHA256SUMS.txt'
    }
    $line = Get-Content (Join-Path $tmp 'SHA256SUMS.txt') | Where-Object { $_ -match "\s$([regex]::Escape($asset))$" } | Select-Object -First 1
    if (-not $line) { Write-Err "no checksum line for $asset" }
    $expected = ($line -split '\s+')[0]
    $actual = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $tmp $asset)).Hash.ToLower()
    if ($expected -ne $actual) { Write-Err "checksum mismatch (expected $expected, got $actual)" }
    Write-Host 'soxbot install: checksum OK'

    # --- 4. extract + install --------------------------------------------------
    Expand-Archive -Path (Join-Path $tmp $asset) -DestinationPath $tmp -Force
    $exe = Join-Path $tmp "$Bin.exe"
    if (-not (Test-Path $exe)) { Write-Err "archive does not contain '$Bin.exe'" }

    $destdir = $env:SOXBOT_INSTALL_DIR
    if (-not $destdir) { $destdir = Join-Path $env:LOCALAPPDATA 'soxbot' }
    New-Item -ItemType Directory -Path $destdir -Force | Out-Null
    Copy-Item $exe (Join-Path $destdir "$Bin.exe") -Force
    Write-Host "soxbot install: installed: $(Join-Path $destdir "$Bin.exe")"

    # --- 5. user PATH ----------------------------------------------------------
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($userPath -split ';') -notcontains $destdir) {
        [Environment]::SetEnvironmentVariable('Path', "$userPath;$destdir", 'User')
        Write-Host "soxbot install: added $destdir to your user PATH (restart your terminal)"
    }

    Write-Host 'soxbot install: done. Run "soxbot --version" in a new terminal.'
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
