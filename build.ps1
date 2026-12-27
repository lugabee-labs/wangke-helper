#requires -Version 7
param(
    [int]$Jobs = 2,
    [switch]$SkipTests
)
$ErrorActionPreference = 'Stop'
$Root = $PSScriptRoot
Set-Location $Root
$CargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (Test-Path $CargoBin) { $env:Path = "$CargoBin;$env:Path" }
$env:CARGO_TERM_COLOR = 'never'

Write-Host "== 1/5 测试（不启用 crt-static）==" -ForegroundColor Cyan
if (-not $SkipTests) {
    cargo test --workspace -j $Jobs
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed: $LASTEXITCODE" }
} else { Write-Host "跳过测试" -ForegroundColor Yellow }

Write-Host "== 2/5 release 构建（静态 CRT）==" -ForegroundColor Cyan
$oldFlags = $env:RUSTFLAGS
$env:RUSTFLAGS = '-C target-feature=+crt-static'
try {
    cargo build --release -p wk-app -j $Jobs
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed: $LASTEXITCODE" }
} finally {
    if ($null -eq $oldFlags) { Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue } else { $env:RUSTFLAGS = $oldFlags }
}
$exe = Join-Path $Root 'target\release\wangke.exe'
if (-not (Test-Path $exe)) { throw "missing $exe" }

$version = (Select-String -Path (Join-Path $Root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
if (-not $version) { $version = '0.1.0' }
$dist = Join-Path $Root 'dist'
$pkgName = "wangke-helper-v$version-win64"
$stage = Join-Path $dist $pkgName
$legacy = Join-Path $dist 'win64'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
if (Test-Path $legacy) { Remove-Item -Recurse -Force $legacy }
New-Item -ItemType Directory -Force -Path (Join-Path $stage 'docs') | Out-Null
Copy-Item $exe (Join-Path $stage 'wangke.exe')
foreach ($f in 'README.md','config.example.json','LICENSE','THIRD-PARTY-NOTICES.md') {
    if (Test-Path (Join-Path $Root $f)) { Copy-Item (Join-Path $Root $f) (Join-Path $stage $f) }
}
foreach ($f in 'USER-GUIDE.md','PLATFORM-NOTES.md','QA.md') {
    if (Test-Path (Join-Path $Root "docs\$f")) { Copy-Item (Join-Path $Root "docs\$f") (Join-Path $stage "docs\$f") }
}

Write-Host "== 3/5 生成 zip 与 SHA256 ==" -ForegroundColor Cyan
$zipName = "$pkgName.zip"
$zipPath = Join-Path $dist $zipName
if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
Compress-Archive -Path $stage -DestinationPath $zipPath -CompressionLevel Optimal
$hash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLower()
$exeHash = (Get-FileHash -Algorithm SHA256 (Join-Path $stage 'wangke.exe')).Hash.ToLower()
"$hash  $zipName`n$exeHash  $pkgName/wangke.exe" | Set-Content -Encoding ascii (Join-Path $dist 'SHA256SUMS.txt')

Write-Host "== 4/5 干净目录冒烟 ==" -ForegroundColor Cyan
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("wangke-stage-" + [Guid]::NewGuid().ToString('N').Substring(0,8))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Copy-Item (Join-Path $stage '*') $tmp -Recurse
    Push-Location $tmp
    & (Join-Path $tmp 'wangke.exe') --smoke
    if ($LASTEXITCODE -ne 0) { throw "smoke failed: $LASTEXITCODE" }
    Pop-Location
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
Write-Host "== 5/5 完成 ==" -ForegroundColor Green
Write-Host "  ZIP: $zipPath"
Write-Host "  SHA256: $hash"
Write-Host "  EXE : $(Join-Path $stage 'wangke.exe')"
