# Builds the release installer WITHOUT leaking local paths.
#
# Rust embeds source file paths into the binary (for panic messages), e.g.
# C:\Users\<your-name>\.cargo\registry\... - which would expose your Windows user name.
# --remap-path-prefix rewrites them to "~" and "." before they get embedded.
#
# Usage:  powershell -ExecutionPolicy Bypass -File tools/build-release.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$flags = @(
  "--remap-path-prefix=$cargoHome=~/.cargo",
  "--remap-path-prefix=$((Get-Location).Path)=.",
  "--remap-path-prefix=$env:USERPROFILE=~"
)
# CARGO_ENCODED_RUSTFLAGS (separator 0x1F) instead of RUSTFLAGS: paths may contain spaces.
$env:CARGO_ENCODED_RUSTFLAGS = ($flags -join [char]0x1f)

# Use an installed Tauri CLI if there is one, otherwise the prebuilt one from npm
# (seconds instead of compiling tauri-cli from source, which takes 20+ minutes in CI).
if (Get-Command cargo-tauri -ErrorAction SilentlyContinue) {
  cargo tauri build
} else {
  npx --yes "@tauri-apps/cli@^2" build
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Safety net: fail if the user name still shows up in the binary.
$exe = "target/release/pictray.exe"
$name = [regex]::Escape((Split-Path $env:USERPROFILE -Leaf))
$text = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($exe))
$count = ([regex]::Matches($text, $name, "IgnoreCase")).Count
if ($count -gt 0) { throw "Found the user name '$name' $count times in $exe - not safe to publish." }
Write-Host "OK: no local paths in $exe"
