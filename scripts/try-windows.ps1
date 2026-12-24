# Installs Tive as anyone would, goes through its first start with a real agent
# on the computer, and removes it again.
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force looks | Out-Null; $looks = (Resolve-Path looks).Path
Remove-Item Env:TIVE_* , Env:PI_*, Env:PORT -ErrorAction SilentlyContinue
npm install -g @earendil-works/pi-coding-agent 2>&1 | Select-Object -Last 1
$setup = (Get-Item dist\*setup.exe).FullName
Start-Process $setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES' -Wait
$at = "$env:LOCALAPPDATA\Programs\Tive"; Get-ChildItem $at | Select-Object Name, Length | Format-Table -HideTableHeaders
$app = Start-Process "$at\Tive.exe" -PassThru
Start-Sleep 12
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$shell = New-Object -ComObject WScript.Shell; $shell.AppActivate($app.Id) | Out-Null
function Look($name) {
  $all = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $picture = New-Object System.Drawing.Bitmap $all.Width, $all.Height
  $pen = [System.Drawing.Graphics]::FromImage($picture); $pen.CopyFromScreen($all.Location, [System.Drawing.Point]::Empty, $all.Size)
  $picture.Save("$looks\$name.png")
}
Look first-1; $shell.SendKeys('{ENTER}'); Start-Sleep 5; $shell.SendKeys('{ENTER}'); Start-Sleep 9; Look first-2
$shell.SendKeys('{ENTER}'); Start-Sleep 5; Look first-3
$bridge = Get-Process tive-bridge -ErrorAction SilentlyContinue
"bridge runs: $($null -ne $bridge) from $($bridge.Path)"
Get-ChildItem "$env:USERPROFILE\.tivecode" | Select-Object -ExpandProperty Name
Get-ChildItem "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Startup" | Select-Object -ExpandProperty Name
$config = Get-Content "$env:USERPROFILE\.tivecode\config.json" | ConvertFrom-Json
try { (Invoke-WebRequest "http://127.0.0.1:$($config.port)/health" -UseBasicParsing).Content } catch { "health: $_" }
# As at the next login.
$bridge | Stop-Process; Start-Sleep 2
Start-Process "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Startup\com.tivecode.bridge.vbs"; Start-Sleep 4
"bridge is back after a login: $($null -ne (Get-Process tive-bridge -ErrorAction SilentlyContinue))"
& "$env:USERPROFILE\.tivecode\bin\tive.exe" terminal list; "tive says: $LASTEXITCODE"
Stop-Process -Id $app.Id -ErrorAction SilentlyContinue
Start-Process "$at\unins000.exe" -ArgumentList '/VERYSILENT' -Wait; Start-Sleep 2
"left after removing: $(Test-Path "$at\Tive.exe") $($null -ne (Get-Process tive-bridge -ErrorAction SilentlyContinue)) $(Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Startup\com.tivecode.bridge.vbs")"
