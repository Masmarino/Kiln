# À lancer sur votre PC Windows, depuis le dépôt cloné : installe de quoi compiler Kiln, puis ajoute ce PC comme
# runner GitHub Actions de ce dépôt, avec l'étiquette « kiln-windows ».
#   powershell -ExecutionPolicy RemoteSigned -File scripts\installer-runner.ps1
#   powershell -ExecutionPolicy RemoteSigned -File scripts\installer-runner.ps1 -Retirer
# Demande GitHub CLI connecté avec un compte administrateur du dépôt (winget install GitHub.cli, puis gh auth login).
# Le runner tourne sous votre compte, à l'ouverture de session : il voit votre Rust, sans droits d'administrateur.
# Depuis une autre machine, sans GitHub CLI connecté sur le PC, le jeton d'inscription arrive par l'entrée standard :
#   gh api -X POST repos/Masmarino/kiln/actions/runners/registration-token -q .token |
#       ssh <pc> "powershell -ExecutionPolicy RemoteSigned -File kiln\scripts\installer-runner.ps1 -JetonSurEntree"
param([switch]$Retirer, [switch]$JetonSurEntree, [string]$Depot = 'Masmarino/kiln')
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$dossier = Join-Path $env:LOCALAPPDATA 'actions-runner-kiln'
$tache = 'Runner GitHub de Kiln'

function Assert-Ok($etape) {
    if ($LASTEXITCODE -ne 0) { throw "$etape a échoué (code $LASTEXITCODE)" }
}

$jetonRecu = if ($JetonSurEntree) { "$([Console]::In.ReadLine())".Trim() }
if ($JetonSurEntree -and -not $jetonRecu) { throw 'Aucun jeton reçu sur l''entrée standard.' }
if (-not $JetonSurEntree) {
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { throw 'GitHub CLI manque : winget install GitHub.cli' }
    $Depot = gh repo view --json nameWithOwner -q .nameWithOwner
    Assert-Ok 'La lecture du dépôt (gh auth login ?)'
}
function Jeton($sorte) {
    if ($jetonRecu) { return $jetonRecu }
    $jeton = gh api -X POST "repos/$Depot/actions/runners/$sorte-token" -q .token
    Assert-Ok "La demande de jeton $sorte"
    $jeton
}

if ($Retirer) {
    Unregister-ScheduledTask -TaskName $tache -Confirm:$false -ErrorAction SilentlyContinue
    Get-Process Runner.Listener -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith($dossier) } | Stop-Process -Force
    & "$dossier\config.cmd" remove --token (Jeton 'remove')
    Assert-Ok 'La désinscription'
    Remove-Item -Recurse -Force -LiteralPath $dossier
    Write-Output 'Runner retiré.'
    exit 0
}
if (Test-Path $dossier) { throw "$dossier existe déjà (-Retirer d'abord)" }

# On regarde ce qui est là, quelle que soit la façon dont il a été installé.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$outils = [ordered]@{
    'Git.Git'                                = 'Git', [bool](Get-Command git -ErrorAction SilentlyContinue)
    'Rustlang.Rustup'                        = 'Rust (rustup)', [bool](Get-Command rustup -ErrorAction SilentlyContinue)
    'Microsoft.VisualStudio.2022.BuildTools' = 'Outils de compilation C++ et SDK Windows (plusieurs Go)', [bool](
        (Test-Path $vswhere) -and (& $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath))
}
$manquants = @($outils.Keys | Where-Object { -not $outils[$_][1] })
if ($manquants) {
    Write-Output 'Seront installés avec winget, en acceptant leurs licences :'
    $manquants | ForEach-Object { Write-Output "  - $($outils[$_][0])" }
    if ((Read-Host 'Continuer ? (o/n)') -ne 'o') { exit 1 }
    foreach ($id in $manquants) {
        $options = @('install', '--id', $id, '-e', '--accept-package-agreements', '--accept-source-agreements')
        if ($id -like '*BuildTools') {
            $options += '--override', '--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
        }
        winget @options
        Assert-Ok "L'installation de $id"
    }
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
}
rustup toolchain install stable --component clippy
Assert-Ok "L'installation de Rust"

# La dernière version du runner, vérifiée par l'empreinte que GitHub publie avec elle.
$version = Invoke-RestMethod -UseBasicParsing https://api.github.com/repos/actions/runner/releases/latest
$fichier = $version.assets | Where-Object { $_.name -match '^actions-runner-win-x64-[\d.]+\.zip$' } | Select-Object -First 1
if (-not $fichier.digest) { throw 'GitHub ne donne pas d''empreinte pour le runner : rien n''est téléchargé.' }
$archive = Join-Path $env:TEMP $fichier.name
Invoke-WebRequest -UseBasicParsing -Uri $fichier.browser_download_url -OutFile $archive
if ("sha256:$((Get-FileHash -Algorithm SHA256 $archive).Hash)" -ne $fichier.digest) {
    throw 'Le runner téléchargé ne correspond pas à son empreinte.'
}
Expand-Archive -Path $archive -DestinationPath $dossier
Remove-Item -LiteralPath $archive

& "$dossier\config.cmd" --unattended --url "https://github.com/$Depot" --token (Jeton 'registration') `
    --name "$($env:COMPUTERNAME.ToLower())-kiln" --labels kiln-windows
Assert-Ok "L'inscription du runner"

# « conhost --headless » : le runner tourne sans ouvrir de fenêtre.
$action = New-ScheduledTaskAction -Execute "$env:SystemRoot\System32\conhost.exe" `
    -Argument "--headless cmd.exe /c `"$dossier\run.cmd`"" -WorkingDirectory $dossier
# Le nom complet du compte : par SSH, USERDOMAIN vaut « WORKGROUP », que Windows ne reconnaît pas.
$compte = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$declencheur = New-ScheduledTaskTrigger -AtLogOn -User $compte
$principal = New-ScheduledTaskPrincipal -UserId $compte -LogonType Interactive
$reglages = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit 0
Register-ScheduledTask -TaskName $tache -Action $action -Trigger $declencheur -Settings $reglages -Principal $principal | Out-Null
Start-ScheduledTask -TaskName $tache
Write-Output "Runner prêt. Il attend sans fenêtre, tant que votre session est ouverte. Lancer une construction : gh workflow run windows.yml"
