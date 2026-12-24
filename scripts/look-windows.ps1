# Starts Tive with a pretended agent, uses it as a hand would, and takes pictures.
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force looks, C:\t\proj, C:\t\sessions, C:\t\home | Out-Null
$looks = (Resolve-Path looks).Path; $bin = (Resolve-Path target\release).Path
Push-Location C:\t\proj; git init -q -b main .; 'def hi(): return 1' | Out-File -Encoding utf8 a.py; Pop-Location
$env:USERPROFILE = 'C:\t\home'; $env:HOME = 'C:\t\home'
$env:PI_SESSIONS_DIR = 'C:\t\sessions'; $env:PORT = '8787'; $env:PI_TOKEN = 't'; $env:PI_CWD = 'C:\t\proj'; $env:PI_BIN = "$bin\fakepi.exe"
Start-Process "$bin\tive-bridge.exe" -NoNewWindow -RedirectStandardOutput "$looks\bridge.log" -RedirectStandardError "$looks\bridge-errors.log"
Start-Sleep 3
'{"appearance":"dark"}' | Out-File -Encoding ascii C:\t\prefs.json
$env:TIVE_URL = 'ws://127.0.0.1:8787/ws'; $env:TIVE_TOKEN = 't'; $env:TIVE_PREFS = 'C:\t\prefs.json'
$app = Start-Process "$bin\tivecode.exe" -PassThru -RedirectStandardError "$looks\app-errors.log"
Start-Sleep 12
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$shell = New-Object -ComObject WScript.Shell
function Look($name) {
  $all = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $picture = New-Object System.Drawing.Bitmap $all.Width, $all.Height
  $pen = [System.Drawing.Graphics]::FromImage($picture); $pen.CopyFromScreen($all.Location, [System.Drawing.Point]::Empty, $all.Size)
  $picture.Save("$looks\$name.png")
}
function Keys($keys) { $shell.SendKeys($keys); Start-Sleep -Milliseconds 700 }
"running: $(-not $app.HasExited)  found: $($shell.AppActivate($app.Id))"
Look 1; Keys 'hello from windows TOOL'; Look 2; Keys '{ENTER}'; Start-Sleep 5; Look 3
Keys 'first'; Keys '+{ENTER}'; Keys 'second'; Look 4; Keys '^a'; Keys '{BACKSPACE}'
Keys '^`'; Start-Sleep 5; Keys 'echo hi{ENTER}'; Start-Sleep 2; Look 5
Keys '^+e'; Start-Sleep 2; Look 6; Keys '^,'; Start-Sleep 2; Look 7
"still running: $(-not $app.HasExited)"
Stop-Process -Id $app.Id; Get-Process tive-bridge -ErrorAction SilentlyContinue | Stop-Process
Get-Content "$looks\bridge.log", "$looks\app-errors.log" | Select-Object -Last 20
