<#
.SYNOPSIS
Windows PowerShell launcher for deploy/backup-app.sh via Git Bash (avoids WSL bash Docker mismatch).
.EXAMPLE
.\deploy\backup-app.ps1 --remote deploy@your-server.example --ssh-key your-key.pem --env-file deploy/.env.prod --with-sql
.\deploy\backup-app.ps1 --dev --with-sql
#>
$ErrorActionPreference = 'Stop'

$gitBash = @(
    "$env:ProgramFiles\Git\bin\bash.exe",
    "${env:ProgramFiles(x86)}\Git\bin\bash.exe",
    "$env:LocalAppData\Programs\Git\bin\bash.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1

if (-not $gitBash) {
    $cmd = Get-Command bash -ErrorAction SilentlyContinue
    if ($cmd) {
        $gitBash = $cmd.Source
    } else {
        throw "Git Bash was not found. Install Git for Windows or run deploy/backup-app.sh from a bash shell."
    }
}

$scriptPath = Join-Path $PSScriptRoot 'backup-app.sh'
& $gitBash $scriptPath @args
exit $LASTEXITCODE
