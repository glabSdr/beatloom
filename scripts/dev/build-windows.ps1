# Fallback: build the Windows x64 test build ON the Windows machine (when the Linux cross build
# in scripts/dev/build-local.sh is not available). NOT a release: no tag, no upload.
#   powershell -ExecutionPolicy Bypass -File scripts\dev\build-windows.ps1 -N 1
# Needs: rustup (https://rustup.rs) with the MSVC toolchain + "Desktop development with C++"
# (Visual Studio Build Tools). Output: dist\beatloom-<version>-local.<N>-win-x64.zip.
# Not exercised by the agent that wrote it (no Windows box); the Linux cross build is the
# verified path, see docs/decisions.md.
param([Parameter(Mandatory = $true)][int]$N)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$tag = "$version-local.$N"
$target = "x86_64-pc-windows-msvc"

rustup target add $target
# Static CRT, same as the cross build: no VC++ redistributable needed on the test machine.
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --release --locked -p beatloom --features ai --target $target
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$name = "beatloom-$tag-win-x64"
$stage = Join-Path "target\local-dist" $name
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage, dist | Out-Null
Copy-Item "target\$target\release\beatloom.exe" $stage
(Get-Content scripts\dev\README-TEST.txt -Raw).Replace("{{VERSION}}", $tag).Replace("{{PLATFORM}}", "Windows x64") |
    Set-Content -Encoding utf8 (Join-Path $stage "README-TEST.txt")
$zip = "dist\$name.zip"
Remove-Item $zip -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
$hash = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
"$hash  $name.zip" | Add-Content -Encoding ascii dist\SHA256SUMS
Write-Host "$zip`n$hash"
