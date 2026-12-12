# Measures the gallery example's RAM (Task Manager "Memory" = private working set) and CPU at several display scales.
# Usage: powershell -File tools\measure.ps1   (builds release first)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
cargo build --release --example gallery
Pop-Location
# Workspace builds land in the shared target dir, not the crate folder.
$target = (cargo metadata --format-version 1 --no-deps --manifest-path (Join-Path $root 'Cargo.toml') | ConvertFrom-Json).target_directory
$exe = Join-Path $target 'release\examples\gallery.exe'
"exe size: {0:N0} KB" -f ((Get-Item $exe).Length / 1KB)

$cases = @(
    @{ Name = '100% idle'; Args = 'x';    Dpi = '' },
    @{ Name = '100% anim'; Args = 'anim'; Dpi = '' },
    @{ Name = '125% idle'; Args = 'x';    Dpi = '120' },
    @{ Name = '150% idle'; Args = 'x';    Dpi = '144' },
    @{ Name = '150% anim'; Args = 'anim'; Dpi = '144' },
    @{ Name = '200% idle'; Args = 'x';    Dpi = '192' }
)
foreach ($c in $cases) {
    $env:LOWUI_DPI = $c.Dpi
    $p = Start-Process $exe -ArgumentList $c.Args -PassThru
    Start-Sleep 4
    $p.Refresh(); $cpu0 = $p.TotalProcessorTime
    Start-Sleep 10
    $p.Refresh(); $cpu1 = $p.TotalProcessorTime
    $ws = (Get-Counter "\Process(gallery)\Working Set - Private").CounterSamples[0].CookedValue
    "{0,-10} RAM={1,5:N1} MB  CPU={2,5:N1}% of one core" -f $c.Name, ($ws / 1MB), (($cpu1 - $cpu0).TotalMilliseconds / 100)
    Stop-Process -Id $p.Id -Force
}
$env:LOWUI_DPI = $null
