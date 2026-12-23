[CmdletBinding()]
param([switch]$SmokeTest)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') {
    throw 'Build the Windows installer on an x64 Windows host.'
}
if ($SmokeTest -and ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted')) {
    throw 'The installation smoke test is restricted to a disposable hosted CI runner.'
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$studio = Join-Path $root 'target\release'
$package = Join-Path $root 'target\windows-installer'
$script = Join-Path $PSScriptRoot 'studio.iss'
$compiler = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'
if (-not (Test-Path -LiteralPath $compiler -PathType Leaf)) {
    $compiler = (Get-Command ISCC.exe -CommandType Application -ErrorAction Stop).Source
}

$payload = @{
    'studio.exe' = Join-Path $studio 'studio.exe'
    'FONT-LICENSE.txt' = Join-Path $studio 'FONT-LICENSE.txt'
    'LICENSE-MIT' = Join-Path $root 'LICENSE-MIT'
    'LICENSE-APACHE' = Join-Path $root 'LICENSE-APACHE'
    'forge\atelier_objet.py' = Join-Path $root 'crates\extrem_engine\forge\atelier_objet.py'
    'forge\LICENSE-GPL-3.0.txt' = Join-Path $root 'crates\extrem_engine\forge\LICENSE-GPL-3.0.txt'
}
foreach ($file in $payload.Values) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
        throw "Missing installer input: $file"
    }
}

Push-Location $root
try {
    $metadata = & cargo metadata --format-version 1 --no-deps --locked
    if ($LASTEXITCODE -ne 0) { throw 'Unable to read the workspace version.' }
    $version = ($metadata | ConvertFrom-Json).packages |
        Where-Object name -eq 'extrem_engine' | Select-Object -ExpandProperty version
    if ($version -isnot [string] -or $version -notmatch '^\d+\.\d+\.\d+$') {
        throw 'Expected a single numeric extrem_engine version.'
    }

    $output = Join-Path $package 'ExtremStudio-Setup-x64.exe'
    $checksum = "$output.sha256"
    New-Item -ItemType Directory -Force -Path $package | Out-Null
    foreach ($stale in @($output, $checksum)) {
        if (Test-Path -LiteralPath $stale) { Remove-Item -LiteralPath $stale -Force }
    }
    $tool = Get-Item -LiteralPath $compiler
    Write-Host "Compiler version: $($tool.VersionInfo.ProductVersion)"
    Write-Host "Compiler SHA-256: $((Get-FileHash -LiteralPath $compiler).Hash)"
    & $compiler "/O$package" "/DStudioVersion=$version" "/DStudioDir=$studio" "/DProjectDir=$root" $script
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $output -PathType Leaf)) {
        throw 'The installer compiler did not produce the expected executable.'
    }

    if ($SmokeTest) {
        $testRoot = Join-Path $env:RUNNER_TEMP ("extrem-studio-install-" + [Guid]::NewGuid())
        New-Item -ItemType Directory -Path $testRoot | Out-Null
        $install = Join-Path $testRoot 'Extrem Studio'
        $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Extrem Studio.lnk'
        if ((Test-Path -LiteralPath $shortcut) -or
            (Test-Path -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{49C26ED3-37E1-4196-8707-6263FC290473}_is1')) {
            throw 'The smoke test requires a clean user profile.'
        }

        function Invoke-SetupStep {
            param([string]$File, [string[]]$Arguments)
            $process = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru -Wait
            if ($process.ExitCode -ne 0) { throw "$File exited with $($process.ExitCode)." }
        }
        $silent = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART')
        $installArgs = $silent + @('/SP-', ('/DIR="{0}"' -f $install))
        Invoke-SetupStep -File $output -Arguments $installArgs
        foreach ($name in $payload.Keys) {
            $installed = Join-Path $install $name
            if (-not (Test-Path -LiteralPath $installed -PathType Leaf) -or
                (Get-FileHash -LiteralPath $installed).Hash -ne (Get-FileHash -LiteralPath $payload[$name]).Hash) {
                throw "Unexpected installed payload: $name"
            }
        }
        if (-not (Test-Path -LiteralPath $shortcut -PathType Leaf)) {
            throw 'The Start menu shortcut was not created.'
        }

        $fixtureScene = Join-Path $testRoot 'scene fixture'
        Invoke-SetupStep -File (Join-Path $install 'studio.exe') -Arguments @(
            '--verify-citizen-scene', ('"{0}"' -f $fixtureScene)
        )
        $revisions = @(Get-ChildItem -LiteralPath $fixtureScene -Filter 'studio-*.ron' -File)
        if ($revisions.Count -ne 1 -or $revisions[0].Length -le 0) {
            throw 'The installed editor did not write exactly one non-empty fixture scene revision.'
        }
        $sceneHash = (Get-FileHash -LiteralPath $revisions[0].FullName -Algorithm SHA256).Hash
        Write-Host "Installed Studio saved, reloaded and replayed the citizen scene. Scene SHA-256: $sceneHash"

        $project = Join-Path $install 'user-project.txt'
        Set-Content -LiteralPath $project -Value 'must survive reinstall and uninstall'
        Invoke-SetupStep -File $output -Arguments $installArgs
        if ((Get-Content -LiteralPath $project -Raw).Trim() -ne 'must survive reinstall and uninstall') {
            throw 'Reinstallation altered an unrelated file.'
        }
        $uninstaller = @(Get-ChildItem -LiteralPath $install -Filter 'unins???.exe' -File)
        if ($uninstaller.Count -ne 1) { throw 'Expected exactly one registered uninstaller.' }
        Invoke-SetupStep -File $uninstaller[0].FullName -Arguments $silent

        foreach ($name in $payload.Keys) {
            if (Test-Path -LiteralPath (Join-Path $install $name)) {
                throw "Uninstall left an installed file behind: $name"
            }
        }
        if ((Test-Path -LiteralPath $shortcut) -or
            (Get-Content -LiteralPath $project -Raw).Trim() -ne 'must survive reinstall and uninstall') {
            throw 'Uninstall left the shortcut or altered an unrelated file.'
        }
        Write-Host 'Install, payload integrity, reinstall and uninstall passed.'
    }

    $hash = (Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-Content -LiteralPath $checksum -Value "$hash  ExtremStudio-Setup-x64.exe" -Encoding ascii
}
finally {
    Pop-Location
}
