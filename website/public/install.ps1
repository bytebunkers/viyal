# Viyal Installer for Windows (PowerShell)
# Usage: irm https://solitary-flower-2058.ap-raja1234.workers.dev/install.ps1 | iex

$ErrorActionPreference = "Stop"

$Repo = "bytebunkers/viyal"
$InstallDir = Join-Path $env:LOCALAPPDATA "viyal"

Write-Host "Fetching latest Viyal release from GitHub..." -ForegroundColor Cyan
$Release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ "User-Agent" = "viyal-installer" }
$Tag = $Release.tag_name
$Asset = $Release.assets | Where-Object { $_.name -like "*windows*.zip" } | Select-Object -First 1

if (-not $Asset) {
    throw "No Windows release archive found for $Tag."
}

$TempZip = Join-Path $env:TEMP $Asset.name
Write-Host "Downloading $($Asset.name) ($Tag)..." -ForegroundColor Cyan
Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $TempZip

if (Test-Path $InstallDir) {
    Remove-Item -Path $InstallDir -Recurse -Force
}
New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

Write-Host "Extracting to $InstallDir..." -ForegroundColor Cyan
Expand-Archive -Path $TempZip -DestinationPath $InstallDir -Force
Remove-Item -Path $TempZip -Force -ErrorAction SilentlyContinue

# Add to User PATH if missing
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not $UserPath) { $UserPath = "" }
$PathParts = $UserPath -split ";" | Where-Object { $_ -ne "" }
if ($PathParts -notcontains $InstallDir) {
    $NewPath = ($PathParts + $InstallDir) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
    $env:Path = "$env:Path;$InstallDir"
    Write-Host "Added $InstallDir to your User PATH." -ForegroundColor Green
}

Write-Host ""
Write-Host "Viyal $Tag installed successfully!" -ForegroundColor Green
Write-Host "Restart your terminal and run: viyal --version" -ForegroundColor Gray
