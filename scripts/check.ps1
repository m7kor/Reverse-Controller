# Native build tools write progress on stderr; check exit codes explicitly.
$ErrorActionPreference = 'Continue'
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw 'cargo is not on PATH'
}
$root = Split-Path $PSScriptRoot -Parent
$scratch = Join-Path $root ('work/check-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $scratch | Out-Null
$saved = @{}
foreach ($name in @('APPDATA', 'TEMP', 'TMP')) {
    $saved[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
    [Environment]::SetEnvironmentVariable($name, $scratch, 'Process')
}
Push-Location $root
try {
    & cargo fmt --all -- --check
    if ($LASTEXITCODE -ne 0) { throw 'Formatting failed' }
    $buildScriptTests = Join-Path $scratch 'build-script-tests.exe'
    & rustc --edition=2021 --test build.rs -o $buildScriptTests
    if ($LASTEXITCODE -ne 0) { throw 'Build script test compilation failed' }
    & $buildScriptTests
    if ($LASTEXITCODE -ne 0) { throw 'Build script tests failed' }
    & cargo test --locked -- --test-threads=1
    if ($LASTEXITCODE -ne 0) { throw 'Application tests failed' }
    & cargo test --locked --no-default-features -- --test-threads=1
    if ($LASTEXITCODE -ne 0) { throw 'Headless tests failed' }
    & cargo clippy --locked --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw 'Static analysis failed' }
    & cargo clippy --locked --all-targets --no-default-features -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw 'Headless static analysis failed' }
    & python scripts/generate-notices.py --check
    if ($LASTEXITCODE -ne 0) { throw 'License notices are stale' }
    & cargo build --locked --release --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Windows release build failed' }
} finally {
    Pop-Location
    foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name], 'Process') }
}
