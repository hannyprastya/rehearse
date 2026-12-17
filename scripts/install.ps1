# Install rehearse on Windows (PowerShell 5.1+).
#
# Usage:
#   irm https://github.com/hannyprastya/rehearse/releases/latest/download/install.ps1 | iex
#
# Environment variables:
#   REHEARSE_INSTALL  Install directory (default: %LOCALAPPDATA%\Programs\rehearse)
#   REHEARSE_VERSION  Version to install, e.g. 1.0.0 (default: latest release)

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'

    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'Rehearse requires 64-bit Windows (x64).'
    }

    # PowerShell 5.1 defaults to TLS 1.0/1.1 on older Windows; GitHub requires TLS 1.2+.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $repo = 'hannyprastya/rehearse'
    $releasesBase = "https://github.com/$repo/releases"
    $target = 'x86_64-pc-windows-msvc'
    $ext = 'zip'

    function Invoke-Download {
        param([string]$Uri, [string]$OutFile)
        $maxAttempts = 3
        for ($attempt = 1; $attempt -le $maxAttempts; $attempt++) {
            try {
                Invoke-WebRequest -Uri $Uri -OutFile $OutFile -UseBasicParsing
                return
            } catch {
                $statusCode = $null
                if ($_.Exception -and $_.Exception.PSObject.Properties['Response'] -and $_.Exception.Response) {
                    try {
                        $statusCode = [int]$_.Exception.Response.StatusCode
                    } catch {
                        $statusCode = $null
                    }
                }
                if (($statusCode -and $statusCode -ge 400 -and $statusCode -lt 500) -or $attempt -eq $maxAttempts) {
                    throw "Failed to download ${Uri}: $($_.Exception.Message)"
                }
                Start-Sleep -Seconds $attempt
            }
        }
    }

    if (-not [string]::IsNullOrWhiteSpace($env:REHEARSE_INSTALL)) {
        $installDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:REHEARSE_INSTALL.Trim())
    } else {
        $localAppData = $env:LOCALAPPDATA
        if ([string]::IsNullOrWhiteSpace($localAppData)) {
            $localAppData = [Environment]::GetFolderPath('LocalApplicationData')
        }
        if ([string]::IsNullOrWhiteSpace($localAppData)) {
            throw 'LOCALAPPDATA is not set; set REHEARSE_INSTALL to choose an install directory.'
        }
        $installDir = Join-Path $localAppData 'Programs\rehearse'
    }

    $tmpDir = Join-Path ([IO.Path]::GetTempPath()) ("rehearse-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null

    try {
        $sumsFile = Join-Path $tmpDir 'SHA256SUMS'
        $requested = $env:REHEARSE_VERSION
        $expected = $null
        $archive = $null
        $version = $null

        if (-not [string]::IsNullOrWhiteSpace($requested)) {
            $version = $requested.Trim() -replace '^v', ''
            if ($version -notmatch '^[0-9A-Za-z._+-]+$') {
                throw "Invalid REHEARSE_VERSION: $requested"
            }
            $sumsUrl = "$releasesBase/download/v$version/SHA256SUMS"
            Invoke-Download -Uri $sumsUrl -OutFile $sumsFile
            $archive = "rehearse-$version-$target.$ext"
            foreach ($line in (Get-Content -Path $sumsFile)) {
                $parts = $line.Trim() -split '\s+'
                if ($parts.Count -ge 2) {
                    $name = $parts[1].TrimStart('*')
                    if ($name -eq $archive) {
                        $expected = $parts[0]
                        break
                    }
                }
            }
            if (-not $expected) {
                throw "No checksum for $archive in v$version's SHA256SUMS."
            }
        } else {
            $sumsUrl = "$releasesBase/latest/download/SHA256SUMS"
            Invoke-Download -Uri $sumsUrl -OutFile $sumsFile
            $pattern = '^rehearse-(.+)-' + [regex]::Escape("$target.$ext") + '$'
            foreach ($line in (Get-Content -Path $sumsFile)) {
                $parts = $line.Trim() -split '\s+'
                if ($parts.Count -ge 2) {
                    $name = $parts[1].TrimStart('*')
                    if ($name -match $pattern) {
                        $expected = $parts[0]
                        $archive = $name
                        $version = $Matches[1]
                        break
                    }
                }
            }
            if (-not $expected) {
                throw "No release archive for $target in SHA256SUMS."
            }
        }

        $archiveUrl = "$releasesBase/download/v$version/$archive"
        $archivePath = Join-Path $tmpDir $archive

        Write-Host "Downloading rehearse $version ($target)..."
        Invoke-Download -Uri $archiveUrl -OutFile $archivePath

        $actual = (Get-FileHash -Path $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
        $expectedLower = $expected.ToLowerInvariant()
        if ($actual -ne $expectedLower) {
            throw "Checksum mismatch for $archive (expected $expectedLower, got $actual)."
        }

        $extractDir = Join-Path $tmpDir 'extract'
        Expand-Archive -Path $archivePath -DestinationPath $extractDir -Force

        $srcBin = Join-Path (Join-Path $extractDir "rehearse-$version-$target") 'rehearse.exe'
        if (-not (Test-Path -LiteralPath $srcBin -PathType Leaf)) {
            throw "Expected rehearse.exe not found in $archive."
        }

        New-Item -ItemType Directory -Path $installDir -Force | Out-Null
        $destBin = Join-Path $installDir 'rehearse.exe'
        $oldBin = Join-Path $installDir 'rehearse.exe.old'
        if (Test-Path -LiteralPath $oldBin) {
            Remove-Item -LiteralPath $oldBin -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path -LiteralPath $destBin) {
            try {
                Copy-Item -LiteralPath $srcBin -Destination $destBin -Force
            } catch {
                # A running .exe on Windows cannot be overwritten in place, but can be renamed on the same volume.
                if (Test-Path -LiteralPath $oldBin) {
                    $oldBin = Join-Path $installDir ('rehearse.exe.old.' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
                }
                Move-Item -LiteralPath $destBin -Destination $oldBin -Force
                Copy-Item -LiteralPath $srcBin -Destination $destBin -Force
                Remove-Item -LiteralPath $oldBin -Force -ErrorAction SilentlyContinue
            }
        } else {
            Copy-Item -LiteralPath $srcBin -Destination $destBin -Force
        }

        Write-Host "Installed rehearse $version to $destBin"

        $existingCmd = Get-Command rehearse -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($existingCmd -and -not $existingCmd.Source.Equals($destBin, [StringComparison]::OrdinalIgnoreCase)) {
            Write-Host "Note: 'rehearse' on your PATH currently resolves to $($existingCmd.Source) (shadows $destBin)."
        }

        $normalized = $installDir.TrimEnd('\', '/')

        # Read User PATH without expanding %VAR% entries, so REG_EXPAND_SZ values stay intact.
        $envKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        try {
            $rawUserPath = ''
            $valueKind = [Microsoft.Win32.RegistryValueKind]::String
            if ($envKey) {
                $existingVal = $envKey.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                if ($null -ne $existingVal) {
                    $rawUserPath = [string]$existingVal
                    $valueKind = $envKey.GetValueKind('Path')
                }
            }
            $userEntries = @()
            if ($rawUserPath) {
                $userEntries = @($rawUserPath -split ';' | Where-Object { $_ -ne '' })
            }
            $inUserPath = $false
            foreach ($entry in $userEntries) {
                $expandedEntry = [Environment]::ExpandEnvironmentVariables($entry).Trim().TrimEnd('\', '/')
                if ($expandedEntry.Equals($normalized, [StringComparison]::OrdinalIgnoreCase)) {
                    $inUserPath = $true
                    break
                }
            }
            if (-not $inUserPath) {
                if ($userEntries.Count -gt 0) {
                    $newUserPath = ($userEntries + $installDir) -join ';'
                } else {
                    $newUserPath = $installDir
                }
                if ($envKey -and ($rawUserPath.Contains('%') -or $valueKind -eq [Microsoft.Win32.RegistryValueKind]::ExpandString)) {
                    $envKey.SetValue('Path', $newUserPath, [Microsoft.Win32.RegistryValueKind]::ExpandString)
                } else {
                    [Environment]::SetEnvironmentVariable('Path', $newUserPath, 'User')
                }
                Write-Host "Added $installDir to your user PATH."
            }
        } finally {
            if ($envKey) {
                $envKey.Dispose()
            }
        }

        $sessionEntries = @()
        if ($env:Path) {
            $sessionEntries = @($env:Path -split ';' | Where-Object { $_ -ne '' })
        }
        $inSessionPath = $false
        foreach ($entry in $sessionEntries) {
            if ($entry.Trim().TrimEnd('\', '/').Equals($normalized, [StringComparison]::OrdinalIgnoreCase)) {
                $inSessionPath = $true
                break
            }
        }
        if (-not $inSessionPath) {
            if ($env:Path) {
                $env:Path = "$installDir;$env:Path"
            } else {
                $env:Path = $installDir
            }
        }
    } finally {
        if (Test-Path -LiteralPath $tmpDir) {
            Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
