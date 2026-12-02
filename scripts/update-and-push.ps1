# ==============================================================================
# BinBox Studio - 1-Click Update, Build & GitHub Push Script
# Tự động hóa: Build Frontend + Build Rust Release + Cập nhật App + Push GitHub
# ==============================================================================

param(
    [string]$CommitMessage = "",
    [switch]$NoPush,
    [switch]$NoRestart
)

$ErrorActionPreference = "Stop"
$startTime = Get-Date

Write-Host ""
Write-Host "========================================================" -ForegroundColor Cyan
Write-Host "   BINBOX STUDIO - AUTO BUILD & GITHUB SYNC             " -ForegroundColor Cyan
Write-Host "========================================================" -ForegroundColor Cyan
Write-Host ""

$RepoRoot = "D:\Project\01_My_GitHub_Repos\BinBox"
$AppDir = "$RepoRoot\app"
$TauriDir = "$AppDir\src-tauri"
$LocalInstallDir = "C:\Users\Shadow\AppData\Local\BinBox Studio"
$GccBin = "D:\Apps\Sameko-dev\Sameko Dev C++\resources\Sameko-GCC\bin"

# [1/5] Kiểm tra môi trường biên dịch MinGW GCC
Write-Host "[1/5] Kiem tra moi truong trinh bien dich Sameko-GCC..." -ForegroundColor Yellow
if (Test-Path "$GccBin\gcc.exe") {
    $env:PATH = "$GccBin;" + $env:PATH
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "$GccBin\gcc.exe"
    Write-Host "  -> Tim thay Sameko-GCC tai $GccBin" -ForegroundColor Green
} else {
    Write-Host "  [!] Khong tim thay Sameko-GCC, su dung GCC mac dinh trong PATH" -ForegroundColor Yellow
}

# [2/5] Biên dịch Frontend (Vite + TypeScript)
Write-Host ""
Write-Host "[2/5] Bien dich Frontend (TypeScript & Vite)..." -ForegroundColor Yellow
Push-Location $AppDir
try {
    npm run build
    if ($LASTEXITCODE -ne 0) { throw "npm run build that bai!" }
    Write-Host "  -> Frontend build thanh cong!" -ForegroundColor Green
} finally {
    Pop-Location
}

# [3/5] Kiểm tra & Biên dịch Rust
Write-Host ""
Write-Host "[3/5] Kiem tra trinh bien dich Rust..." -ForegroundColor Yellow
$linkCmd = Get-Command "link.exe" -ErrorAction SilentlyContinue
$clCmd = Get-Command "cl.exe" -ErrorAction SilentlyContinue
$HasMsvc = ($null -ne $clCmd) -and ($null -ne $linkCmd) -and ($linkCmd.Source -match 'MSVC|Microsoft Visual Studio')
$GnuToolchain = "stable-x86_64-pc-windows-gnu"
$GnuSelfContainedLinker = "$env:USERPROFILE\.rustup\toolchains\$GnuToolchain\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained\x86_64-w64-mingw32-gcc.exe"

Push-Location $AppDir
try {
    $TargetReleaseDir = $null
    if ($HasMsvc) {
        Write-Host "  -> Tim thay MSVC toolchain, tien hanh bien dich Tauri Release..." -ForegroundColor Green
        npx tauri build --no-bundle --ci
        if ($LASTEXITCODE -ne 0) { throw "Tauri release build that bai!" }
        $TargetReleaseDir = "$TauriDir\target\release"
    } elseif (Test-Path $GnuSelfContainedLinker) {
        Write-Host "  -> Su dung GNU toolchain ($GnuToolchain), tien hanh bien dich Tauri Release..." -ForegroundColor Cyan
        $env:RUSTUP_TOOLCHAIN = $GnuToolchain
        if (Test-Path "$GccBin\gcc.exe") {
            $env:CC = "$GccBin\gcc.exe"
        }
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $GnuSelfContainedLinker
        npx tauri build --no-bundle --ci
        if ($LASTEXITCODE -ne 0) { throw "Tauri GNU release build that bai!" }
        $TargetReleaseDir = "$TauriDir\target\release"
    } else {
        Write-Host "  [i] Khong tim thay MSVC hay GNU toolchain phu hop. Bo qua Rust build cuc bo." -ForegroundColor Cyan
    }

    if ($TargetReleaseDir) {
        $BuiltExe = "$TargetReleaseDir\app.exe"
        if (Test-Path $BuiltExe) {
            if (-not (Test-Path $LocalInstallDir)) {
                New-Item -ItemType Directory -Path $LocalInstallDir -Force | Out-Null
            }

            $wasRunning = $false
            $runningProcs = Get-Process -ErrorAction SilentlyContinue | Where-Object {
                $_.Path -and ($_.Path -like "$LocalInstallDir\*")
            }
            if ($runningProcs) {
                $wasRunning = $true
                Write-Host "  -> Dang dong BinBox Studio de cap nhat file thuc thi..." -ForegroundColor Yellow
                $runningProcs | Stop-Process -Force -ErrorAction SilentlyContinue
                Start-Sleep -Milliseconds 500
            }

            Copy-Item -Path $BuiltExe -Destination "$LocalInstallDir\BinBox Studio.exe" -Force
            Copy-Item -Path $BuiltExe -Destination "$LocalInstallDir\app.exe" -Force
            $Wv2Dll = "$TargetReleaseDir\WebView2Loader.dll"
            if (Test-Path $Wv2Dll) {
                Copy-Item -Path $Wv2Dll -Destination "$LocalInstallDir\WebView2Loader.dll" -Force
            }
            Write-Host "  -> Da cap nhat file thuc thi tai $LocalInstallDir" -ForegroundColor Green

            $InstallerBinDir = "$RepoRoot\installer\bin"
            if (Test-Path $InstallerBinDir) {
                Copy-Item -Path $BuiltExe -Destination "$InstallerBinDir\BinBox Studio.exe" -Force
                Copy-Item -Path $BuiltExe -Destination "$InstallerBinDir\app.exe" -Force
                if (Test-Path $Wv2Dll) {
                    Copy-Item -Path $Wv2Dll -Destination "$InstallerBinDir\WebView2Loader.dll" -Force
                }
                Write-Host "  -> Da dong bo ban du phong tai $InstallerBinDir" -ForegroundColor Green
            }

            if ($wasRunning -and -not $NoRestart) {
                Start-Process "$LocalInstallDir\BinBox Studio.exe" -WorkingDirectory $LocalInstallDir
                Write-Host "  -> Da khoi dong lai BinBox Studio." -ForegroundColor Green
            }
        }
    }
} finally {
    Pop-Location
}

# [5/5] Git Add, Commit & Push lên GitHub
if (-not $NoPush) {
    Write-Host ""
    Write-Host "[5/5] Dong bo len GitHub repository..." -ForegroundColor Yellow
    Push-Location $RepoRoot
    try {
        git add .
        $status = git status --porcelain
        if ($status) {
            if (-not $CommitMessage) {
                $timeStr = (Get-Date).ToString("yyyy-MM-dd HH:mm:ss")
                $CommitMessage = "feat(app): update build & sync repository ($timeStr)"
            }
            git commit -m $CommitMessage
            Write-Host "  -> Da commit: $CommitMessage" -ForegroundColor Green
            git push origin main
            Write-Host "  -> Da push thanh cong len GitHub origin/main!" -ForegroundColor Green
        } else {
            Write-Host "  -> Khong co thay doi ma nguon moi can commit tren Git." -ForegroundColor DarkGray
        }
    } finally {
        Pop-Location
    }
}

$elapsed = (Get-Date) - $startTime
Write-Host ""
Write-Host "========================================================" -ForegroundColor Green
Write-Host "   HOAN TAT CAP NHAT & DONG BO TRONG $([math]::Round($elapsed.TotalSeconds, 1)) GIAY! " -ForegroundColor Green
Write-Host "========================================================" -ForegroundColor Green
Write-Host ""
