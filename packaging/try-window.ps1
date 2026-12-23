# The Windows half of try-window.sh.
$ErrorActionPreference = 'Stop'
$app = Start-Process target\release\DiskCanopy.exe -ArgumentList '"C:\Program Files"' -PassThru
Start-Sleep 8
if ($app.HasExited) { throw "The window closed by itself with code $($app.ExitCode)." }
$app.Refresh()
if ($app.MainWindowTitle -ne 'DiskCanopy') { throw "No window was found: '$($app.MainWindowTitle)'" }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$picture = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
[System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
$picture.Save("$PWD\pictures\window.png")
"Memory: $([math]::Round($app.WorkingSet64 / 1MB)) MB"
$used = $app.TotalProcessorTime.TotalMilliseconds
Start-Sleep 3
$app.Refresh()
"Computing time while idle for 3 seconds: $([math]::Round($app.TotalProcessorTime.TotalMilliseconds - $used)) ms"
$null = $app.CloseMainWindow()
if (-not $app.WaitForExit(10000)) { $app.Kill(); throw 'The window did not close.' }
if ($app.ExitCode -ne 0) { throw "It ended with code $($app.ExitCode)." }
