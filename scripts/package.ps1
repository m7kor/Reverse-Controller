param(
    [string]$Destination = 'dist',
    [switch]$UiAccess,
    [string]$CertificateThumbprint,
    [string]$TimestampUrl,
    [string]$SignToolPath = 'signtool.exe'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    if ($UiAccess -and (-not $CertificateThumbprint -or -not $TimestampUrl)) {
        throw 'UIAccess packaging requires a trusted code-signing certificate thumbprint and timestamp URL. No certificate is created or trusted automatically.'
    }
    & python scripts/generate-notices.py --check
    if ($LASTEXITCODE -ne 0) { throw 'Notices verification failed' }
    $buildArgs = @('build', '--locked', '--release', '--target', 'x86_64-pc-windows-msvc')
    if ($UiAccess) { $buildArgs += @('--features', 'ui-access') }
    & cargo @buildArgs
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
    $manifest = Get-Content Cargo.toml -Raw
    $version = [regex]::Match($manifest, '(?m)^version = "([^"]+)"').Groups[1].Value
    $folder = Join-Path $Destination "ReverseController-v$version-windows-x64"
    if (Test-Path -LiteralPath $folder) { throw 'Package folder already exists; choose a fresh Destination' }
    New-Item -ItemType Directory -Force $folder | Out-Null
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    Copy-Item -LiteralPath (Join-Path $target 'x86_64-pc-windows-msvc/release/controller-companion.exe') -Destination (Join-Path $folder 'ReverseController.exe')
    if ($UiAccess) {
        $executable = Join-Path $folder 'ReverseController.exe'
        & $SignToolPath sign /sha1 $CertificateThumbprint /fd SHA256 /tr $TimestampUrl /td SHA256 $executable
        if ($LASTEXITCODE -ne 0) { throw 'Code signing failed' }
        $signature = Get-AuthenticodeSignature -LiteralPath $executable
        if ($signature.Status -ne 'Valid' -or -not $signature.TimeStamperCertificate) {
            throw 'The UIAccess signature must be trusted and timestamped before packaging'
        }
        & $SignToolPath verify /pa /all $executable
        if ($LASTEXITCODE -ne 0) { throw 'Signature verification failed' }
    }
    foreach ($name in @('LICENSE', 'NOTICE', 'README.md', 'README.ar.md', 'CHANGELOG.md')) {
        Copy-Item -LiteralPath $name -Destination $folder
    }
    Copy-Item -LiteralPath 'assets/THIRD-PARTY-NOTICES.txt' -Destination $folder
    $commit = & git rev-parse HEAD
    if ($LASTEXITCODE -ne 0) { throw 'Cannot identify source commit' }
    $dirty = [bool](& git status --porcelain --untracked-files=normal)
    @{commit=$commit; dirty=$dirty; target='x86_64-pc-windows-msvc'; version=$version; ui_access=[bool]$UiAccess; rust=(& rustc --version)} |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $folder 'BUILD-INFO.json') -Encoding utf8
    $zip = "$folder.zip"
    Compress-Archive -LiteralPath $folder -DestinationPath $zip -Force
    Get-ChildItem -LiteralPath $folder -File | Where-Object Name -ne 'SHA256SUMS.txt' | Sort-Object Name | ForEach-Object {
        '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $_.Name
    } | Set-Content -LiteralPath (Join-Path $folder 'SHA256SUMS.txt') -Encoding ascii
    # Rebuild once to include hashes of the package contents. The ZIP's own hash is separate.
    Compress-Archive -LiteralPath $folder -DestinationPath $zip -Force
    '{0}  {1}' -f (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant(), (Split-Path $zip -Leaf) |
        Set-Content -LiteralPath (Join-Path $Destination 'SHA256SUMS.txt') -Encoding ascii
} finally { Pop-Location }
