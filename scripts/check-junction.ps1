$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\debug\agentdesk-ledger.exe'
$run = Join-Path $root ('.local\junction-' + [guid]::NewGuid().ToString('N'))
$source = Join-Path $run 'source'
$external = Join-Path $run 'external'
$data = Join-Path $run 'cache'
$alias = Join-Path $run 'alias'
New-Item -ItemType Directory -Path $source,$external,$data | Out-Null
Copy-Item -LiteralPath (Join-Path $root 'fixtures\minimal\a.jsonl') -Destination $source
Copy-Item -LiteralPath (Join-Path $root 'fixtures\week\b.jsonl') -Destination $external
$links = [System.Collections.Generic.List[string]]::new()
try {
    foreach ($link in @(
        @{ Path=$alias; Target=$source }
        @{ Path=(Join-Path $source 'loop'); Target=$source }
        @{ Path=(Join-Path $source 'outside'); Target=$external }
    )) {
        $item = New-Item -ItemType Junction -Path $link.Path -Target $link.Target
        $links.Add($item.FullName)
    }
    $first = & $exe --synthetic --data-dir $data $alias $source | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $first.confirmed.total -ne 1900 -or
        $first.cache.bindings.Count -ne 2 -or $first.roots.Count -ne 1 -or
        $first.sources.Count -ne 1 -or $first.cache.counts.full -ne 1) {
        throw 'Junction scope mismatch'
    }
    $next = & $exe --synthetic --data-dir $data $source $alias | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $next.cache.counts.unchanged -ne 1 -or $next.confirmed.total -ne 1900) {
        throw 'Alias order changed the result'
    }
    & $exe --data-dir $alias $source 2>$null
    if ($LASTEXITCODE -eq 0 -or (Test-Path (Join-Path $source 'data'))) {
        throw 'Junction overlap not rejected'
    }
    New-Item -ItemType HardLink -Path (Join-Path $source 'linked.jsonl') -Target (Join-Path $source 'a.jsonl') | Out-Null
    Copy-Item -LiteralPath (Join-Path $source 'a.jsonl') -Destination (Join-Path $source 'copy.jsonl')
    $hard = & $exe --synthetic --data-dir $data $source $alias | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $hard.cache.file_aliases.Count -ne 1 -or
        $hard.duplicates -ne 2 -or $hard.confirmed.total -ne 1900) {
        throw 'Hard link and independent duplicate were not distinguished'
    }
    'Passed: 2 selected roots, 1 real root, loop and external link skipped, 1 hard link, 1 copy, 1900 tokens'
} finally {
    foreach ($path in $links) {
        $item = Get-Item -LiteralPath $path -Force
        if ($item.LinkType -eq 'Junction' -and $item.FullName.StartsWith($run + '\')) {
            [IO.Directory]::Delete($item.FullName, $false)
        }
    }
}
