param(
  [ValidateSet("base", "full", "all")]
  [string]$Variant = "all",
  [switch]$SkipBuild,
  [switch]$KeepDist
)

$ErrorActionPreference = "Stop"
if ($PSVersionTable.PSVersion.Major -ge 7) {
  $PSNativeCommandUseErrorActionPreference = $false
}

function Invoke-Step {
  param(
    [string]$Label,
    [scriptblock]$Command
  )
  Write-Host "  -> $Label"
  $prevPref = $ErrorActionPreference
  $ErrorActionPreference = "Continue"
  $output = & $Command 2>&1
  $code = $LASTEXITCODE
  $ErrorActionPreference = $prevPref
  $output | ForEach-Object { Write-Host $_ }
  if ($code -ne 0) {
    $tail = ($output | Select-Object -Last 20 | ForEach-Object { "$_" }) -join " | "
    $tail = $tail -replace "`r|`n", " "
    if ($env:GITHUB_ACTIONS -eq "true") {
      Write-Host "::error::$Label failed (exit $code): $tail"
    } else {
      Write-Error "$Label failed (exit $code)"
    }
    exit $code
  }
}

if ($SkipBuild -and $Variant -eq "all") {
  throw "-SkipBuild requires a single -Variant (base or full)"
}

$RootDir = Split-Path -Parent $PSScriptRoot
$DistDir = Join-Path $RootDir "dist"

$CargoToml = Get-Content (Join-Path $RootDir "Cargo.toml") -Raw
if ($CargoToml -match 'version\s*=\s*"([^"]+)"') {
  $Version = $Matches[1]
} else {
  $Version = "1.5.0"
}

if (-not $KeepDist -and (Test-Path $DistDir)) {
  Remove-Item $DistDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null

$Variants = if ($Variant -eq "all") { @("base", "full") } else { @($Variant) }

foreach ($v in $Variants) {
  $Suffix = if ($v -eq "full") { "-full" } else { "" }
  Write-Host "==> Packaging Inkcap v$Version ($v) for Windows x64"

  if (-not $SkipBuild) {
    if ($v -eq "full") {
      Invoke-Step "cargo build release inkcap ($v)" { cargo build --release -p inkcap-app --features inkcap-app/full }
      Invoke-Step "cargo build release inkcap-rec ($v)" { cargo build --release -p inkcap-rec --features inkcap-rec/full }
    } else {
      Invoke-Step "cargo build release inkcap ($v)" { cargo build --release -p inkcap-app }
      Invoke-Step "cargo build release inkcap-rec ($v)" { cargo build --release -p inkcap-rec }
    }
  }

  $StageDir = Join-Path $DistDir "win-stage-$v"
  if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
  New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

  Copy-Item (Join-Path $RootDir "target\release\inkcap.exe") $StageDir -Force
  Copy-Item (Join-Path $RootDir "target\release\inkcap-rec.exe") $StageDir -Force
  Copy-Item (Join-Path $RootDir "LICENSE") $StageDir -Force

  $ZipPath = Join-Path $DistDir "Inkcap-$Version$Suffix-windows-x64.zip"
  if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
  Write-Host "  -> Creating $ZipPath"
  Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -CompressionLevel Optimal

  $NsiPath = Join-Path $RootDir "packaging\windows\installer.nsi"
  $SetupPath = Join-Path $DistDir "Inkcap-$Version$Suffix-windows-x64-setup.exe"
  $Makensis = Get-Command makensis -ErrorAction SilentlyContinue
  if (-not $Makensis -and (Test-Path "C:\Program Files (x86)\NSIS\makensis.exe")) {
    $Makensis = Get-Item "C:\Program Files (x86)\NSIS\makensis.exe"
  }
  if ($Makensis) {
    $Exe = if ($Makensis.Source) { $Makensis.Source } else { $Makensis.FullName }
    Invoke-Step "makensis ($v)" {
      & $Exe "/INPUTCHARSET" "UTF8" "/DAPP_VERSION=$Version" "/DVARIANT_SUFFIX=$Suffix" "/DSTAGE_DIR=$StageDir" "/DOUT_FILE=$SetupPath" $NsiPath
    }
  } else {
    Write-Warning "makensis not found; skipping NSIS setup installer for $v"
  }

  Remove-Item $StageDir -Recurse -Force
}

$SumsFile = Join-Path $DistDir "SHA256SUMS-windows.txt"
$Files = Get-ChildItem -Path $DistDir -File | Where-Object { $_.Extension -in ".zip", ".exe" } | Sort-Object Name
$Lines = foreach ($f in $Files) {
  $Hash = (Get-FileHash -Path $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
  "$Hash  $($f.Name)"
}
Set-Content -Path $SumsFile -Value $Lines -Encoding ASCII
Get-ChildItem -Path $DistDir -File | Select-Object Name, @{Name="SizeMB";Expression={[math]::Round($_.Length/1MB, 2)}} | Format-Table -AutoSize
