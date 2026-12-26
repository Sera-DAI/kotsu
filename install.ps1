# Kotsu installer for Windows (64-bit). No administrator, no Python.
#   irm https://raw.githubusercontent.com/Sera-DAI/kotsu/main/install.ps1 | iex
# To update, close Kotsu and run it again. To remove (your data stays):
#   & ([scriptblock]::Create((irm https://raw.githubusercontent.com/Sera-DAI/kotsu/main/install.ps1))) -Remove
param([switch]$Remove)

# In its own scope, so nothing stays in the person's session.
& {
    param([bool]$Remove)
    $ErrorActionPreference = 'Stop'
    # Windows PowerShell 5: the progress bar makes downloads very slow, and old TLS may be on.
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $from = $env:KOTSU_FROM
    if (-not $from) { $from = 'https://github.com/Sera-DAI/kotsu/releases/latest/download' }
    $folder = Join-Path $env:LOCALAPPDATA 'Programs\Kotsu'
    $program = Join-Path $folder 'kotsu.exe'
    $icon = Join-Path $folder 'kotsu.ico'
    $menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Kotsu.lnk'

    $running = Get-Process -Name kotsu -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $program }
    if ($running) {
        Write-Host 'Kotsu is open. Close it and run this again.' -ForegroundColor Yellow
        return
    }
    if ($Remove) {
        foreach ($file in $menu, $program, $icon) {
            if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
        }
        Write-Host "Kotsu was removed. Your data stays in $(Join-Path $env:APPDATA 'kotsu')."
        return
    }

    $temporary = Join-Path ([IO.Path]::GetTempPath()) ('kotsu-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $temporary | Out-Null
    try {
        Write-Host 'Downloading Kotsu...'
        foreach ($file in 'kotsu-windows-x64.exe', 'kotsu.ico', 'SHA256SUMS') {
            Invoke-WebRequest -UseBasicParsing -Uri "$from/$file" -OutFile (Join-Path $temporary $file)
        }
        $sums = Get-Content -LiteralPath (Join-Path $temporary 'SHA256SUMS')
        foreach ($file in 'kotsu-windows-x64.exe', 'kotsu.ico') {
            $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $temporary $file)).Hash.ToLower()
            if ($sums -notcontains "$hash  $file") {
                throw "The download of $file is damaged. Nothing was installed: try again."
            }
        }
        New-Item -ItemType Directory -Force -Path $folder | Out-Null
        Move-Item -Force -LiteralPath (Join-Path $temporary 'kotsu.ico') -Destination $icon
        Move-Item -Force -LiteralPath (Join-Path $temporary 'kotsu-windows-x64.exe') -Destination $program

        $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($menu)
        $shortcut.TargetPath = $program
        $shortcut.WorkingDirectory = $folder
        $shortcut.IconLocation = $icon
        $shortcut.Description = 'Personal finance, offline'
        $shortcut.Save()
    }
    finally {
        Remove-Item -Recurse -Force -LiteralPath $temporary
    }
    Write-Host 'Installed. Open Kotsu from the Start menu.' -ForegroundColor Green
    if (Get-Command kotsu -ErrorAction SilentlyContinue) {
        Write-Host 'The old terminal version is still there. To remove it (your data stays): pipx uninstall kotsu-cli'
    }
} $Remove.IsPresent
