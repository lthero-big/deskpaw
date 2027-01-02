# Run on an unlocked Windows desktop with DeskPaw closed.
# .\scripts\activity-cpu.ps1 .\before\deskpaw.exe .\after\deskpaw.exe
param([Parameter(Mandatory)][string]$Before, [Parameter(Mandatory)][string]$After)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
if (Get-Process deskpaw -ErrorAction SilentlyContinue) { throw 'Close DeskPaw first.' }
$old = $env:LOCALAPPDATA
$cursor = [Windows.Forms.Cursor]::Position
$bounds = [Windows.Forms.Screen]::FromPoint($cursor).Bounds
$x = $bounds.Left + $bounds.Width / 2
$y = $bounds.Top + $bounds.Height / 2
$form = New-Object Windows.Forms.Form
$form.FormBorderStyle = 'None'
$form.StartPosition = 'Manual'
$form.Bounds = $bounds
$form.TopMost = $true
$form.BackColor = 'DarkSlateGray'
try {
    foreach ($exe in @($Before, $After)) {
        $env:LOCALAPPDATA = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
        $dir = New-Item -ItemType Directory -Force (Join-Path $env:LOCALAPPDATA DeskPaw)
        Set-Content (Join-Path $dir.FullName settings.json) '{"autoUpdate":false,"sounds":false}' -Encoding Ascii
        [Windows.Forms.Cursor]::Position = [Drawing.Point]::new($x,$y)
        $app = Start-Process $exe -ArgumentList '--background' -PassThru
        try {
            Start-Sleep -Seconds 3
            foreach ($mode in 'idle','follow','fullscreen') {
                if ($mode -eq 'fullscreen') {
                    $form.Show()
                    $form.Activate()
                    [Windows.Forms.Application]::DoEvents()
                    if (!$form.ContainsFocus -or !$form.Bounds.Equals($bounds)) { throw 'Fullscreen unavailable' }
                    Start-Sleep -Milliseconds 600
                }
                $app.Refresh()
                $start = $app.TotalProcessorTime
                $timer = [Diagnostics.Stopwatch]::StartNew()
                while ($timer.Elapsed.TotalSeconds -lt 8) {
                    if ($mode -eq 'follow') {
                        $px = $x + 250 * [Math]::Sin($timer.Elapsed.TotalSeconds * 3)
                        [Windows.Forms.Cursor]::Position = [Drawing.Point]::new($px,$y)
                    }
                    [Windows.Forms.Application]::DoEvents()
                    Start-Sleep -Milliseconds 16
                }
                $app.Refresh()
                if ($app.HasExited) { throw 'DeskPaw exited early' }
                $cpu = ($app.TotalProcessorTime - $start).TotalSeconds / $timer.Elapsed.TotalSeconds
                [PSCustomObject]@{ Binary=$exe; Mode=$mode; OneCorePercent=[Math]::Round(100*$cpu,3) }
            }
        } finally {
            $form.Hide()
            if (!$app.HasExited) {
                Start-Process $exe -ArgumentList '--quit' -Wait
                if (!$app.WaitForExit(5000)) { throw 'DeskPaw did not exit' }
            }
            Remove-Item -LiteralPath $env:LOCALAPPDATA -Recurse -Force
        }
    }
} finally {
    $form.Dispose()
    [Windows.Forms.Cursor]::Position = $cursor
    $env:LOCALAPPDATA = $old
}
