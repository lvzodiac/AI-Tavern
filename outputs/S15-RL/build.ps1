param([Parameter(Mandatory=$true)][string]$Deps)
$ErrorActionPreference = "Stop"
$Deps = (Resolve-Path $Deps).Path
$flags = @("--edition=2024", "-C", "opt-level=3", "-L", "dependency=$Deps")
foreach ($crate in "serde","serde_json","taverngym") {
    $libs = @(Get-ChildItem -LiteralPath $Deps -Filter "lib$crate-*.rlib")
    if ($libs.Count -ne 1) { throw "Expected one release rlib for $crate in $Deps" }
    $flags += @("--extern", "$crate=$($libs[0].FullName)")
}
Push-Location -LiteralPath $PSScriptRoot
try {
    & rustc @flags --cfg specialist_league "sequence.rs" -o "league.exe"
    if ($LASTEXITCODE -ne 0) { throw "Build failed for league" }
    Copy-Item -LiteralPath "league.exe" -Destination "specialist-coach.exe" -Force
    foreach ($name in "sequence","score_synergy","score_live") {
        $output = if ($name -eq "sequence") { "economy.exe" } else { "$name.exe" }
        $extra = @()
        if ($name -eq "score_live") { $extra = @("--cfg","live_overlay","-A","dead_code","-A","unused_imports") }
        & rustc @flags @extra "$name.rs" -o $output
        if ($LASTEXITCODE -ne 0) { throw "Build failed for $name" }
    }
} finally {
    Pop-Location
}
