# Run the isolated, optimized desktop benchmark without changing global temp settings.
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
$oldTmp = $env:TMP
$oldTemp = $env:TEMP
try {
    $env:TEMP = $env:TMP = (New-Item -ItemType Directory -Force 'target/tmp').FullName
    $test = cargo test --locked -p agentdesk-probe --features desktop --bin agentdesk --release --no-run --message-format=json |
        ForEach-Object {
            $artifact = ConvertFrom-Json $_
            if ($artifact.executable) { $artifact.executable }
        }
    if ($LASTEXITCODE -ne 0 -or @($test).Count -ne 1) { throw 'Failed to build the benchmark' }
    $process = Start-Process -FilePath $test -ArgumentList 'app::trial::trial_10k','--exact','--ignored','--nocapture' -NoNewWindow -PassThru
    $peak = 0L
    while (!$process.HasExited) {
        $process.Refresh()
        $peak = [Math]::Max($peak, $process.PeakWorkingSet64)
        Start-Sleep -Milliseconds 50
    }
    $process.WaitForExit()
    if ($process.ExitCode -ne 0) { throw 'Benchmark failed' }
    Write-Output "peak_working_set_bytes=$peak"
} finally {
    $env:TMP = $oldTmp
    $env:TEMP = $oldTemp
    Pop-Location
}
