$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\debug\agentdesk-probe.exe'
$run = Join-Path $root ('.local\probe-' + [guid]::NewGuid().ToString('N'))
$source = Join-Path $run 'source'
$data = Join-Path $run 'data'
New-Item -ItemType Directory -Path $source,$data | Out-Null
& $exe --data-dir $source --source $source --smoke-test
if ($LASTEXITCODE -eq 0 -or (Test-Path (Join-Path $source 'webview'))) {
    throw 'Overlap guard failed'
}
& $exe --data-dir $data --source $source --smoke-test
if ($LASTEXITCODE -ne 0) { throw "Page load failed ($LASTEXITCODE)" }
$profile = Join-Path $data 'webview'
$files = Get-ChildItem -LiteralPath $profile -Recurse -File -Force
$state = $files | Where-Object Name -EQ 'Local State'
if (!$state) { throw "No WebView2 Local State under $profile" }
$state.FullName
$files | Measure-Object -Property Length -Sum | Select-Object Count,Sum
