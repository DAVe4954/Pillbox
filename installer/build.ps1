# Builds dist\Pillbox-Setup-<version>.exe and its signature (.sig). Run from anywhere; needs Inno Setup 6
# (winget install JRSoftware.InnoSetup) and the release key in %USERPROFILE%\.pillbox-release.
# Both files go on the GitHub release: Pillbox refuses to install an update without the .sig.
# Not 'Stop': cargo and Inno Setup write progress to stderr, which Stop would treat as a failure.
# Failures are caught through the exit codes below.
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Push-Location $root
try {
    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    # The page the installer asks people to accept: the licence, then the terms of use.
    $eula = (Get-Content -Raw -Encoding UTF8 "$root\LICENSE") + "`r`n`r`n" + (Get-Content -Raw -Encoding UTF8 "$root\TERMS.md")
    $eula = $eula -replace "(?<!`r)`n", "`r`n"
    [IO.File]::WriteAllText("$PSScriptRoot\EULA.txt", $eula, (New-Object Text.UTF8Encoding $true))
    $iscc = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) { throw 'Inno Setup 6 not found: winget install JRSoftware.InnoSetup' }
    & $iscc "$PSScriptRoot\pillbox.iss"
    if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }
    $version = [regex]::Match((Get-Content -Raw "$PSScriptRoot\pillbox.iss"), 'AppVersion "([\d.]+)"').Groups[1].Value
    $setup = "$root\dist\Pillbox-Setup-$version.exe"
    $key = "$env:USERPROFILE\.pillbox-release\update-signing-key.pk8"
    if (-not (Test-Path $key)) { throw "No release key at $key. Without it the installer cannot be signed; restore it from the backup." }
    & "$root\target\release\release-sign.exe" sign $key $setup $version
    if ($LASTEXITCODE -ne 0) { throw 'Signing failed' }
    Get-Item $setup, "$setup.sig" | Select-Object Name, Length
} finally {
    Pop-Location
}
