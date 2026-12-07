# Builds the Pocket-Check command-line tool AND the plugin in one go (Windows PowerShell).
#   .\build.ps1
# Results go in .\dist\ :
#   dist\Pocket-Check.exe           the command-line tool
#   dist\plugin\plugin.wasm + .json the pupdate / Pocket Sync plugin
# Needs Rust (https://rustup.rs). The WebAssembly target is added automatically.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

Write-Host "== Tests"
cargo test -p pocket-check-core -p pocket-check-cli
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "== Command-line tool"
cargo build -p pocket-check-cli --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "== Plugin"
rustup target add wasm32-wasip1 | Out-Null
cargo build -p plugin --target wasm32-wasip1 --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force -Path dist\plugin | Out-Null
Copy-Item target\release\Pocket-Check.exe dist\ -Force
Copy-Item target\wasm32-wasip1\release\plugin.wasm, target\wasm32-wasip1\release\plugin.json dist\plugin\ -Force
Write-Host ""
Write-Host "Done:"
Get-ChildItem dist -Recurse -File | ForEach-Object { "  " + $_.FullName.Substring($PWD.Path.Length + 1) }
