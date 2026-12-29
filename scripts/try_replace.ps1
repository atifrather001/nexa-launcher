# Installs Nexa Launcher 0.1.1, then presses through NexaShelf's setup like a person would, for check.yml.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
$list = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*'
$script:bad = 0
function Ok($what, $right) { if ($right) { "ok   $what" } else { "FAIL $what"; $script:bad++ } }
function Entries { @(Get-ItemProperty $list -ErrorAction Ignore | Where-Object Publisher -eq 'NexaSecure Cloud and AI Inc.' | ForEach-Object DisplayName | Where-Object { $_ -in 'Nexa Launcher', 'NexaShelf' }) -join ',' }
function Links { @(Get-ChildItem ([Environment]::GetFolderPath('Programs')), ([Environment]::GetFolderPath('Desktop')) -Recurse -Include 'Nexa Launcher.lnk', 'NexaShelf.lnk' | ForEach-Object Name | Sort-Object -Unique) -join ',' }
function Shot($name) {
  $size = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $picture = New-Object System.Drawing.Bitmap $size.Width, $size.Height
  [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
  $picture.Save("$PWD\$name.jpg", [System.Drawing.Imaging.ImageFormat]::Jpeg)
}
# Presses each of the wanted buttons as it shows up, until the setup ends.
function Press($setup, $wanted) {
  $p = Start-Process $setup -PassThru; $finishes = 0
  for ($i = 0; -not $p.HasExited -and $i -lt 120; $i++) {
    Start-Sleep 1
    $mine = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::ProcessIdProperty), $p.Id
    $button = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::ControlTypeProperty), ([System.Windows.Automation.ControlType]::Button)
    foreach ($w in [System.Windows.Automation.AutomationElement]::RootElement.FindAll('Children', $mine)) {
      foreach ($b in $w.FindAll('Descendants', $button)) {
        $name = $b.Current.Name -replace '&', ''
        if (-not $b.Current.IsEnabled -or $name -notmatch $wanted) { continue }
        if ($name -match '^(OK|Cancel)$') { Shot 'question' }
        # Its "Run" box can't work here, where everything runs as administrator. Then go on without it.
        if ($name -eq 'Finish' -and ++$finishes -eq 5) {
          $box = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::ControlTypeProperty), ([System.Windows.Automation.ControlType]::CheckBox)
          foreach ($c in $w.FindAll('Descendants', $box)) { if ($c.Current.Name -match '^Run') { $c.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle(); "     turned off '$($c.Current.Name)'" } }
        }
        "     pressed '$name'"
        try { $b.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke() } catch { "     $_" }
        break
      }
    }
    if ($wanted -match 'Cancel' -and $name -eq 'Cancel') { Start-Sleep 4; break }
  }
  Shot 'end'
  if (-not $p.HasExited) { if ($wanted -notmatch 'Cancel') { Ok 'the setup ended' $false }; $p | Stop-Process -Force }
}

$old = (Get-ChildItem both/debug/bundle/nsis/*0.1.1*-setup.exe).FullName
$new = (Get-ChildItem both/debug/bundle/nsis/NexaShelf*-setup.exe).FullName
Press $old '^(Next|Install|Finish)'
Ok 'Nexa Launcher is installed' ((Entries) -eq 'Nexa Launcher')
$folder = "$env:LOCALAPPDATA\Nexa Launcher"
Start-Sleep 5
if (-not (Get-Process nexa-launcher -ErrorAction Ignore)) { 'Its setup did not open it'; Start-Process "$folder\nexa-launcher.exe" }
node scripts/try_replace.mjs old
if ($LASTEXITCODE) { $bad++ }

'Saying no when the setup asks to close the old one:'
Press $new '^(Next|Install|Cancel)'
Ok 'the old one is still installed and open' ((Entries) -eq 'Nexa Launcher' -and (Get-Process nexa-launcher -ErrorAction Ignore))

'Saying yes:'
Press $new '^(Next|Install|OK|Finish)'
Start-Sleep 5
Ok "only NexaShelf is listed: $(Entries)" ((Entries) -eq 'NexaShelf')
Ok "only NexaShelf has shortcuts: $(Links)" ((Links) -eq 'NexaShelf.lnk')
Ok 'the old folder is gone' (-not (Test-Path $folder))
Ok 'the old one is closed' (-not (Get-Process nexa-launcher -ErrorAction Ignore))
Ok 'nothing of the old one is left in the registry' (-not (Test-Path 'HKCU:\Software\NexaSecure Cloud and AI Inc.\Nexa Launcher'))
$open = Get-Process nexashelf -ErrorAction Ignore
if (-not $open) { 'Its setup did not open it'; Start-Process "$env:LOCALAPPDATA\NexaShelf\nexashelf.exe" }
node scripts/try_replace.mjs new
if ($LASTEXITCODE) { $bad++ }

'Installing NexaShelf again, quietly:'
Get-Process nexashelf -ErrorAction Ignore | Stop-Process -Force
Start-Process $new -ArgumentList '/S' -Wait
Ok 'still only NexaShelf' ((Entries) -eq 'NexaShelf')

'Quietly over an open Nexa Launcher:'
Start-Process $old -ArgumentList '/S' -Wait
Start-Process "$folder\nexa-launcher.exe"
Start-Sleep 5
Start-Process $new -ArgumentList '/S' -Wait
Ok 'only NexaShelf is left' ((Entries) -eq 'NexaShelf' -and -not (Test-Path $folder))
exit $bad
