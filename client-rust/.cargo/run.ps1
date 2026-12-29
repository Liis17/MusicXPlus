param([string]$Executable)

$ErrorActionPreference = 'Stop'
# Rust crate names cannot contain '+'. Keep test and example names intact.
if ((Split-Path -Leaf $Executable) -eq 'musicxplus.exe') {
    $app = Join-Path (Split-Path -Parent $Executable) 'MusicX+.exe'
    Copy-Item -LiteralPath $Executable -Destination $app -Force
    $Executable = $app
}
& $Executable @args | Out-Host
exit $LASTEXITCODE
