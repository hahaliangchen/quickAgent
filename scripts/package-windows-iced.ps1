<#
.SYNOPSIS
  One-click Windows x64 build & installer packager for QuickAgent (`desktop-iced`).

.DESCRIPTION
  - Designed to run directly inside Windows 11 (including VirtualBox VMs where the
    source lives on a shared folder such as Z:\quickagent-win-src).
  - Automatically mirrors source to fast local NTFS (`C:\build-quickagent\src`) when
    invoked from a network / VBoxSvr drive so Cargo compiles at full local speed.
  - Builds `quickagent-iced.exe` (single all-in-one binary with embedded Agent kernel
    and all 6 built-in Office Studios).
  - Stages runtime manifests (`src\server\builtin_plugins\*.{json,md,sql}`) beside
    the executable (no `.rs` source files leaked).
  - Produces:
      1. `QuickAgent-Windows-x64-portable.zip` (green portable package)
      2. `QuickAgent-Setup-<ver>-x64.exe` (standard Windows installer via Inno Setup 6)

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File Z:\quickagent-win-src\scripts\package-windows-iced.ps1
  powershell -ExecutionPolicy Bypass -File .\scripts\package-windows-iced.ps1 -InstallDeps
#>
param(
  [string]$OutDir = "",
  [string]$WorkRoot = "",
  [string]$Version = "0.2.1",
  [string]$SmartSearchEngineBin = "D:\project\bert-simple\dist_engine\dist\smart-search-engine.exe",
  [string]$SmartSearchSeedDir = "D:\project\bert-simple\outputs\big_chinese_tree",
  [switch]$InstallDeps,
  [switch]$SkipInstaller,
  [switch]$Fast,
  [switch]$InternalDailyReport,
  [switch]$IncludeSmartSearch
)

$ErrorActionPreference = "Stop"

function Write-Step($msg) {
  Write-Host "`n==> $msg" -ForegroundColor Cyan
}

function Ensure-Path-Tools {
  $extraPaths = @(
    "$env:USERPROFILE\.cargo\bin",
    "C:\Program Files (x86)\Inno Setup 6",
    "C:\Program Files\Inno Setup 6",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6"
  )
  foreach ($p in $extraPaths) {
    if ((Test-Path $p) -and ($env:Path -notlike "*$p*")) {
      $env:Path = "$p;$env:Path"
    }
  }
}

Ensure-Path-Tools

if ($InstallDeps) {
  Write-Step "Installing Windows build prerequisites via winget"
  if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    throw "winget is not available. Please install Rustup, Visual Studio 2022 Build Tools (C++), and Inno Setup 6 manually."
  }
  winget install -e --id Rustlang.Rustup --accept-package-agreements --accept-source-agreements
  winget install -e --id Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended" --accept-package-agreements --accept-source-agreements
  winget install -e --id JRSoftware.InnoSetup --accept-package-agreements --accept-source-agreements
  Ensure-Path-Tools
  Write-Host "Prerequisites installed. Re-open PowerShell if cargo/cl is not yet on PATH." -ForegroundColor Green
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
  Write-Host @"
[ERROR] Rust (cargo) not found!
Run once with -InstallDeps or install manually:
  1. Rustup (MSVC): https://rustup.rs/
  2. Visual Studio 2022 Build Tools (Desktop development with C++)
  3. Inno Setup 6 (for Setup .exe): https://jrsoftware.org/isdl.php
"@ -ForegroundColor Red
  exit 1
}

$ScriptRepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$IsSlowShare = $ScriptRepoRoot.StartsWith("\\") -or ($ScriptRepoRoot -match '^[A-Za-z]:' -and (Get-PSDrive $ScriptRepoRoot.Substring(0,1)).DisplayRoot)

if ([string]::IsNullOrWhiteSpace($OutDir)) {
  if ($IsSlowShare) {
    $OutDir = Join-Path (Split-Path -Parent $ScriptRepoRoot) "quickagent-win-out"
  } else {
    $OutDir = Join-Path $ScriptRepoRoot "dist"
  }
}

if ([string]::IsNullOrWhiteSpace($WorkRoot)) {
  if ($IsSlowShare) {
    $WorkRoot = "C:\build-quickagent"
  } else {
    $RepoDrive = [System.IO.Path]::GetPathRoot($ScriptRepoRoot)
    $WorkRoot = Join-Path $RepoDrive "build-quickagent"
  }
}

$BuildRepo = $ScriptRepoRoot
if ($IsSlowShare) {
  $BuildRepo = Join-Path $WorkRoot "src"
  Write-Step "Mirroring source from shared drive ($ScriptRepoRoot) -> local NTFS ($BuildRepo)"
  New-Item -ItemType Directory -Force -Path $BuildRepo | Out-Null
  & robocopy $ScriptRepoRoot $BuildRepo /MIR /XD target node_modules .git dist .vite scratch /NFL /NDL /NJH /NJS /NP | Out-Null
  if ($LASTEXITCODE -gt 7) {
    throw "robocopy failed with exit code $LASTEXITCODE"
  }
}

$TargetDir = Join-Path $WorkRoot "target"
$StageDir  = Join-Path $WorkRoot "stage"
New-Item -ItemType Directory -Force -Path $TargetDir, $OutDir | Out-Null
$env:CARGO_TARGET_DIR = $TargetDir

Write-Step "Building quickagent-iced.exe and bundled Office plugin services (release, x86_64-pc-windows-msvc)"
Push-Location $BuildRepo
try {
  $icedCargoArgs = @("build", "--release", "--manifest-path", "desktop-iced\Cargo.toml", "--bin", "quickagent-iced")
  if ($Fast) {
    Write-Host "  -> Fast low-RAM mode: LTO off + jobs=4" -ForegroundColor Yellow
    $icedCargoArgs += @("-j", "4", "--config", "profile.release.lto=false")
  }
  if ($InternalDailyReport) {
    Write-Host "  -> Enabling Cargo feature: internal-daily-report" -ForegroundColor Yellow
    $icedCargoArgs += @("--features", "internal-daily-report")
  }
  & cargo @icedCargoArgs
  if ($LASTEXITCODE -ne 0) {
    throw "cargo build (quickagent-iced) failed with exit code $LASTEXITCODE"
  }
  $officeCargoArgs = @(
    "build", "--release", "--manifest-path", "office\Cargo.toml",
    "--bin", "db-server", "--bin", "excel-server", "--bin", "word-server",
    "--bin", "pdf-server", "--bin", "ppt-server", "--bin", "ppt-font-server"
  )
  if ($Fast) {
    $officeCargoArgs += @("-j", "4", "--config", "profile.release.lto=false")
  }
  & cargo @officeCargoArgs
  if ($LASTEXITCODE -ne 0) {
    throw "cargo build (office plugin services) failed with exit code $LASTEXITCODE"
  }
} finally {
  Pop-Location
}

$ExePath = Join-Path $TargetDir "release\quickagent-iced.exe"
if (-not (Test-Path $ExePath)) {
  throw "Expected binary not found: $ExePath"
}

Write-Step "Staging clean runtime bundle ($StageDir)"
if (Test-Path $StageDir) {
  Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
Copy-Item -LiteralPath $ExePath -Destination (Join-Path $StageDir "quickagent-iced.exe") -Force

# Copy only runtime plugin manifests/skills/schemas (never leak .rs sources;
# exclude internal daily_report assets unless -InternalDailyReport is passed)
$BuiltinSrc = Join-Path $BuildRepo "src\server\builtin_plugins"
$BuiltinDst = Join-Path $StageDir "src\server\builtin_plugins"
Get-ChildItem -Path $BuiltinSrc -Recurse -File | Where-Object {
  $_.Extension -in @(".json", ".md", ".sql")
} | ForEach-Object {
  $rel = $_.FullName.Substring($BuiltinSrc.Length).TrimStart('\')
  if ((-not $InternalDailyReport) -and ($rel -like "daily_report\*")) {
    return
  }
  if ((-not $IncludeSmartSearch) -and ($rel -like "smart_search\*")) {
    return
  }
  $dstFile = Join-Path $BuiltinDst $rel
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dstFile) | Out-Null
  Copy-Item -LiteralPath $_.FullName -Destination $dstFile -Force
}

# Stage all 6 bundled Office plugins (manifests, SKILL.md, page assets, and Windows service .exe binaries)
$BundledSrc = Join-Path $BuildRepo "bundled_plugins"
$BundledDst = Join-Path $StageDir "bundled_plugins"
if (Test-Path $BundledSrc) {
  New-Item -ItemType Directory -Force -Path $BundledDst | Out-Null
  & robocopy $BundledSrc $BundledDst /E /XD bin /NFL /NDL /NJH /NJS /NP | Out-Null
  if ($LASTEXITCODE -gt 7) {
    throw "robocopy bundled_plugins failed with exit code $LASTEXITCODE"
  }
  $PluginBins = @(
    @{ Plugin = "db";    Bin = "db-server.exe" },
    @{ Plugin = "excel"; Bin = "excel-server.exe" },
    @{ Plugin = "word";  Bin = "word-server.exe" },
    @{ Plugin = "pdf";   Bin = "pdf-server.exe" },
    @{ Plugin = "ppt";   Bin = "ppt-server.exe" },
    @{ Plugin = "ppt";   Bin = "ppt-font-server.exe" }
  )
  foreach ($entry in $PluginBins) {
    $srcBin = Join-Path $TargetDir ("release\" + $entry.Bin)
    if (-not (Test-Path $srcBin)) {
      throw "Expected plugin service binary not found: $srcBin"
    }
    $dstBinDir = Join-Path (Join-Path $BundledDst $entry.Plugin) "bin"
    New-Item -ItemType Directory -Force -Path $dstBinDir | Out-Null
    Copy-Item -LiteralPath $srcBin -Destination (Join-Path $dstBinDir $entry.Bin) -Force
  }
}

# Stage Antigravity / MCP control bridge so portable users can connect out of the box
$McpBridgeSrc = Join-Path $BuildRepo "scripts\quickagent_mcp.py"
if (Test-Path $McpBridgeSrc) {
  $McpDst = Join-Path $StageDir "mcp"
  New-Item -ItemType Directory -Force -Path $McpDst | Out-Null
  Copy-Item -LiteralPath $McpBridgeSrc -Destination (Join-Path $McpDst "quickagent_mcp.py") -Force
  $McpSkillSrc = Join-Path $BuildRepo ".agents\skills\quickagent-control\SKILL.md"
  if (Test-Path $McpSkillSrc) {
    Copy-Item -LiteralPath $McpSkillSrc -Destination (Join-Path $McpDst "SKILL.md") -Force
  }
  $McpReadmeSrc = Join-Path $BuildRepo "scripts\quickagent_mcp_README.md"
  if (Test-Path $McpReadmeSrc) {
    Copy-Item -LiteralPath $McpReadmeSrc -Destination (Join-Path $McpDst "README.md") -Force
  }
}

# Stage standalone 3x6 Smart Search model executable + pretrained weights only when -IncludeSmartSearch is passed
if ($IncludeSmartSearch) {
  $ResolvedEngineBin = if (Test-Path $SmartSearchEngineBin) {
    $SmartSearchEngineBin
  } else {
    Join-Path $BuildRepo "engines\smart_search\bin\smart-search-engine.exe"
  }
  if (Test-Path $ResolvedEngineBin) {
    Write-Step "Staging standalone Smart Search 3x6 engine binary + pretrained seed weights"
    $EngineBinDst = Join-Path $StageDir "engines\smart_search\bin"
    $EngineBrainDst = Join-Path $StageDir "engines\smart_search\brain"
    New-Item -ItemType Directory -Force -Path $EngineBinDst, $EngineBrainDst | Out-Null
    Copy-Item -LiteralPath $ResolvedEngineBin -Destination (Join-Path $EngineBinDst "smart-search-engine.exe") -Force
    $SeedFiles = @(
      "code_locator_3x6.npz",
      "code_locator_3x6_meta.json",
      "contradiction_3x6.npz",
      "contradiction_3x6_meta.json"
    )
    foreach ($sf in $SeedFiles) {
      $srcSeed = Join-Path $SmartSearchSeedDir $sf
      if (-not (Test-Path $srcSeed)) {
        $srcSeed = Join-Path $BuildRepo ("engines\smart_search\brain\" + $sf)
      }
      if (Test-Path $srcSeed) {
        Copy-Item -LiteralPath $srcSeed -Destination (Join-Path $EngineBrainDst $sf) -Force
      }
    }
  } else {
    throw "Standalone smart-search-engine.exe not found at $ResolvedEngineBin."
  }
}

# Stage optional FBNeo libretro arcade core if placed in `cores\` (or %USERPROFILE%\.quickagent\cores\)
$FbneoCandidates = @(
  (Join-Path $BuildRepo "cores\windows-x64\fbneo_libretro.dll"),
  (Join-Path $BuildRepo "cores\fbneo_libretro.dll"),
  (Join-Path $env:USERPROFILE ".quickagent\cores\fbneo_libretro.dll")
)
$FbneoSrc = $FbneoCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($FbneoSrc) {
  Write-Step "Staging FBNeo arcade core ($FbneoSrc)"
  $CoresDst = Join-Path $StageDir "cores"
  New-Item -ItemType Directory -Force -Path $CoresDst | Out-Null
  Copy-Item -LiteralPath $FbneoSrc -Destination (Join-Path $CoresDst "fbneo_libretro.dll") -Force
  foreach ($Notice in @("FBNeo-LICENSE.txt", "MAME-LICENSE.txt", "README.md")) {
    Copy-Item -LiteralPath (Join-Path $BuildRepo "cores\$Notice") -Destination $CoresDst -Force
  }
}

Write-Step "Creating portable ZIP package"
$ZipPath = Join-Path $OutDir "QuickAgent-$Version-Windows-x64-portable.zip"
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal
Write-Host "Portable ZIP ready: $ZipPath" -ForegroundColor Green

if (-not $SkipInstaller) {
  $Iscc = Get-Command iscc.exe -ErrorAction SilentlyContinue
  if (-not $Iscc) {
    throw "Inno Setup 6 (iscc.exe) not found. Install it with winget install -e --id JRSoftware.InnoSetup."
  } else {
    Write-Step "Building Windows Setup installer (.exe) via Inno Setup 6"
    $IssFile  = Join-Path $BuildRepo "scripts\quickagent-iced.iss"
    $IconFile = Join-Path $BuildRepo "desktop-iced\assets\icons\icon.ico"
    & $Iscc.Source `
      "/DAppVersion=$Version" `
      "/DStageDir=$StageDir" `
      "/DOutputDir=$OutDir" `
      "/DIconFile=$IconFile" `
      $IssFile
    if ($LASTEXITCODE -ne 0) {
      throw "Inno Setup compiler failed with exit code $LASTEXITCODE"
    }
    $SetupExe = Join-Path $OutDir "QuickAgent-Setup-$Version-x64.exe"
    Write-Host "Windows Installer ready: $SetupExe" -ForegroundColor Green
  }
}

Write-Step "Done! Artifacts in: $OutDir"
Get-ChildItem -LiteralPath $OutDir | Format-Table Name, @{Label="MB"; Expression={[math]::Round($_.Length / 1MB, 1)}}, LastWriteTime
