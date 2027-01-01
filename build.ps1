[CmdletBinding()]
param(
    [string]$Winc,
    [string]$Analyzer
)
$ErrorActionPreference = 'Stop'
if (-not $Winc) { $Winc = Join-Path (Split-Path -Parent $PSScriptRoot) 'winc.exe' }
$previousTarget = $env:CARGO_TARGET_DIR
$buildDir = Join-Path $PSScriptRoot 'target'
$plugin = Join-Path $PSScriptRoot 'plugins\codescope'
$dist = Join-Path $PSScriptRoot 'dist'
$target = Join-Path $buildDir 'release\codescope.exe'
if (-not (Test-Path -LiteralPath $Winc -PathType Leaf)) {
    throw 'Provide the path to winc.exe using -Winc.'
}
$Winc = (Resolve-Path -LiteralPath $Winc).ProviderPath
if ($Analyzer) { $Analyzer = (Resolve-Path -LiteralPath $Analyzer).ProviderPath }
function Assert-CodeScopeSuccess([string]$Step) {
    if ($LASTEXITCODE -ne 0) { throw "$Step failed ($LASTEXITCODE)" }
}
function New-CodeScopeArchive([string]$Folder, [string]$Zip, [string]$Unpacked) {
    & $Winc plugin check $Folder | Out-Host
    Assert-CodeScopeSuccess 'winc plugin check'
    & $Winc plugin pack $Folder -o $Zip | Out-Host
    Assert-CodeScopeSuccess 'winc plugin pack'
    # Winc 0.4.0 only packs manifest references. Page icons are referenced
    # at runtime by winc/render, so add those assets before verification.
    python .\tests\package_icons.py $Folder $Zip
    Assert-CodeScopeSuccess 'package page icons'
    Expand-Archive -LiteralPath $Zip -DestinationPath $Unpacked
    foreach ($name in 'codescope.exe','plugin.json','OVERVIEW.md','OVERVIEW.zh.md','CHANGELOG.md','locales/en-US.json','locales/zh-CN.json','LICENSES-THIRD-PARTY.txt') {
        if ((Get-FileHash -LiteralPath "$Folder\$name").Hash -ne (Get-FileHash -LiteralPath "$Unpacked\$name").Hash) {
            throw "Package mismatch for $name"
        }
    }
    foreach ($icon in Get-ChildItem -LiteralPath "$Folder\icons" -Filter '*.svg' -File) {
        $dest = Join-Path "$Unpacked\icons" $icon.Name
        if ((Get-FileHash -LiteralPath $icon.FullName).Hash -ne (Get-FileHash -LiteralPath $dest).Hash) {
            throw "Packaged icon mismatch for $($icon.Name)"
        }
    }
    & $Winc plugin check $Unpacked | Out-Host
    Assert-CodeScopeSuccess 'unpacked plugin check'
}
function Publish-CodeScopeArchive([string]$Zip, [string]$Package) {
    Copy-Item -LiteralPath $Zip -Destination $Package -Force
    $hash = (Get-FileHash -LiteralPath $Package -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $(Split-Path -Leaf $Package)" | Set-Content -LiteralPath "$Package.sha256" -Encoding ascii
    Write-Output "Verified $Package"
}
Push-Location -LiteralPath $PSScriptRoot
try {
    $env:CARGO_TARGET_DIR = $buildDir
    $spec = Get-Content -LiteralPath "$plugin\plugin.json" -Raw -Encoding utf8 | ConvertFrom-Json
    # The public ZIP name is independent of the installed Winc plugin ID.
    $archiveBase = "xhh.codescope-$($spec.version)"
    $package = Join-Path $dist "$archiveBase-lite-windows-x64.zip"
    $editorPackage = Join-Path $dist "$archiveBase-editor-colors-windows-x64.zip"
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    Assert-CodeScopeSuccess 'cargo metadata'
    if ($metadata.packages[0].version -ne $spec.version) { throw 'Manifest and crate versions must match.' }
    cargo fmt --check
    Assert-CodeScopeSuccess 'cargo fmt'
    cargo clippy --release --locked --all-targets -- -D warnings
    Assert-CodeScopeSuccess 'cargo clippy'
    cargo test --release --locked
    Assert-CodeScopeSuccess 'cargo test'
    cargo build --release --locked
    Assert-CodeScopeSuccess 'cargo build'
    Copy-Item -LiteralPath $target -Destination "$plugin\codescope.exe" -Force
    New-Item -Path $dist -ItemType Directory -Force | Out-Null
    $check = Join-Path $env:CARGO_TARGET_DIR ("verify-" + [guid]::NewGuid().ToString("N"))
    New-Item -Path $check -ItemType Directory | Out-Null
    $zip = Join-Path $check 'plugin.zip'
    $unpacked = Join-Path $check 'unpacked'
    # The checked-in manifest is the recommended editor-colors installation.
    New-CodeScopeArchive $plugin "$check\editor.zip" "$check\editor"
    $staging = Join-Path $check 'lite-plugin'
    Copy-Item -LiteralPath $plugin -Destination $staging -Recurse
    $permission = $spec.permissions | Where-Object { $_.kind -eq 'process' }
    $spec.main.command.windows = $permission.command
    $spec.main.PSObject.Properties.Remove('documents')
    $permission.PSObject.Properties.Remove('args')
    [IO.File]::WriteAllText("$staging\plugin.json", ($spec | ConvertTo-Json -Depth 16), [Text.UTF8Encoding]::new($false))
    New-CodeScopeArchive $staging $zip $unpacked
    Write-Output "Testing in $check"
    python .\tests\macro_smoke.py --exe "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'macro, localization and preprocessor smoke'
    python .\tests\macro_smoke.py --exe "$check\editor\codescope.exe" --editor
    Assert-CodeScopeSuccess 'editor colors smoke'
    python .\tests\smoke.py --exe "$unpacked\codescope.exe" --save "$check\examples"
    Assert-CodeScopeSuccess 'offline smoke'
    python .\tests\index_smoke.py --exe "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'workspace, local jump and LSP smoke'
    python .\tests\manual_smoke.py --exe "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'manual index, restart and idle'
    python .\tests\compat_smoke.py --exe "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'Winc 0.4.0 jump compatibility'
    python .\tests\declaration_smoke.py --exe "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'C/C++ declaration and definition navigation'
    python .\tests\struct_navigation_smoke.py --exe "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'C/C++ struct navigation'
    python .\tests\reader_smoke.py --exe "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'project search, live outline and context preview'
    python .\tests\preview_smoke.py --exe "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'function and macro eye preview smoke'
    python .\tests\incremental_smoke.py "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'incremental indexing'
    python .\tests\locked_graph_smoke.py "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'locked graph navigation and delayed conditional filters'
    python .\tests\large_graph_smoke.py "$check\editor\codescope.exe"
    Assert-CodeScopeSuccess 'large call graph and macro sites'
    python .\tests\research_smoke.py "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'references and paths'
    python .\tests\reading_smoke.py "$unpacked\codescope.exe"
    Assert-CodeScopeSuccess 'data flow, reading sessions and AI context'
    if ($Analyzer) {
        # The standalone Windows component depends on the toolchain's rustc_driver DLL.
        $previousPath = $env:Path
        try {
            $sysroot = rustc --print sysroot
            Assert-CodeScopeSuccess 'rustc sysroot'
            $env:Path = (Join-Path $sysroot 'bin') + ';' + $previousPath
            python .\tests\smoke.py --exe "$unpacked\codescope.exe" --ra $Analyzer
            Assert-CodeScopeSuccess 'rust-analyzer smoke'
        } finally {
            $env:Path = $previousPath
        }
    }
    $sourcePackage = Join-Path $dist "CodeScope-$($spec.version)-source.zip"
    python .\tests\package_source.py "$check\source.zip"
    Assert-CodeScopeSuccess 'source zip'
    Publish-CodeScopeArchive "$check\source.zip" $sourcePackage
    Publish-CodeScopeArchive $zip $package
    Publish-CodeScopeArchive "$check\editor.zip" $editorPackage
} finally {
    $env:CARGO_TARGET_DIR = $previousTarget
    Pop-Location
}
