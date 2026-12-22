# Sous Windows : construit Kiln en version optimisée, puis écrit dans target\windows le paquet .msi, l'installeur qui le
# porte (…-installation.exe) et une archive portable. -Essai : un produit « Kiln Essai » à part, pour essayer.
# Il faut Rust (MSVC) et les outils de compilation C++ avec le SDK Windows (scripts\installer-runner.ps1 les installe).
# WiX 3.14 est téléchargé ici, vérifié par son empreinte.
param([switch]$Essai)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

function Assert-Ok($step) {
    if ($LASTEXITCODE -ne 0) { throw "$step a échoué (code $LASTEXITCODE)" }
}

# gpui compile ses shaders avec fxc.exe, fourni par le SDK Windows mais absent du PATH.
if (-not $env:GPUI_FXC_PATH) {
    $fxc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\fxc.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName | Select-Object -Last 1
    if (-not $fxc) { throw 'fxc.exe introuvable : installez le SDK Windows.' }
    $env:GPUI_FXC_PATH = $fxc.FullName
}
# Le runtime C++ est intégré aux exécutables : rien d'autre à installer chez l'utilisateur.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
# aws-lc (connexions chiffrées) : ses objets précompilés évitent d'installer l'assembleur NASM.
$env:AWS_LC_SYS_PREBUILT_NASM = '1'
cargo build --release --locked -p rsdev-app -p rsdev-cli
Assert-Ok 'La compilation'

# Aucune télémétrie : `mxc-sdk` (l'enclos de l'atelier) en enverrait à Microsoft sans le réglage de .cargo\config.toml.
$dossier = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
$reglages = @(Get-ChildItem (Join-Path $dossier 'release\build') -Recurse -Filter provider_def.rs)
if (-not $reglages) { throw 'mxc-sdk : réglage de la télémétrie introuvable, à revoir.' }
if ($reglages | Where-Object { -not (Select-String -Quiet -SimpleMatch 'IS_UTC_ROUTED: bool = false' $_.FullName) }) {
    throw 'mxc-sdk est compilé avec sa télémétrie : voir .cargo\config.toml.'
}

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches.Groups[1].Value
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path (Get-Location) 'target' }
$targetAvant = $env:CARGO_TARGET_DIR
$binaries = Join-Path $target 'release'
$base = if ($Essai) { "Kiln-essai-$version-windows-x64" } else { "Kiln-$version-windows-x64" }
$oui = if ($Essai) { 'oui' } else { 'non' }
New-Item -ItemType Directory -Force target\windows | Out-Null
Compress-Archive -Force -DestinationPath "target\windows\Kiln-$version-windows-x64.zip" `
    -Path "$binaries\rsdev.exe", "$binaries\rsdev-cli.exe"

# WiX 3.14, par le SHA-256 de ses binaires, dans le dossier de travail : rien n'entre dans le .msi depuis le reste du PC.
$wix = Join-Path (Get-Location) 'target\wix314'
if (-not (Test-Path "$wix\candle.exe")) {
    $ProgressPreference = 'SilentlyContinue'
    New-Item -ItemType Directory -Force $wix | Out-Null
    $zip = "$wix.zip"
    Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' -OutFile $zip
    if ((Get-FileHash -Algorithm SHA256 $zip).Hash -ne '6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31') {
        throw 'WiX : empreinte inattendue.'
    }
    Expand-Archive -Force $zip $wix
    Remove-Item $zip
}
# La marque d'une installation faite par le .msi (crates/rsdev-core/src/update.rs).
Set-Content -Encoding ascii -Path target\windows\PAQUET -Value 'msi'
& "$wix\candle.exe" -nologo -arch x64 "-dVersion=$version" "-dBinaries=$binaries" "-dEssai=$oui" -out target\windows\kiln.wixobj packaging\windows\kiln.wxs
Assert-Ok 'candle'
$msi = "target\windows\$base.msi"
# ICE38, 64 et 91 : propres à toute installation pour un seul utilisateur. ICE61 : le même numéro remplace (voulu).
# WixUIExtension : les fenêtres de progression, d'erreur et de fin du .msi, en français.
& "$wix\light.exe" -nologo -spdb -ext "$wix\WixUIExtension.dll" -cultures:fr-fr -sice:ICE38 -sice:ICE61 -sice:ICE64 -sice:ICE91 -out $msi target\windows\kiln.wixobj
Assert-Ok 'light'
Remove-Item target\windows\kiln.wixobj, target\windows\PAQUET
$hash = (Get-FileHash -Algorithm SHA256 $msi).Hash.ToLower()
Set-Content -Encoding ascii -Path "$msi.sha256" -Value "$hash  $base.msi"

# L'installeur aux couleurs de Kiln (packaging\windows\installation, repris de SkollN) : une application GPUI qui porte
# le .msi en ressources RT_RCDATA (101 : le .msi, 102 : son SHA-256, 103 : son nom) et le pilote sans les fenêtres de
# Windows Installer. La mise à jour depuis l'application, elle, n'emploie que le .msi.
$env:CARGO_TARGET_DIR = Join-Path $target 'installation'
Push-Location packaging\windows\installation
try {
    cargo build --release --locked
    Assert-Ok "La compilation de l'installeur"
} finally {
    Pop-Location
    $env:CARGO_TARGET_DIR = $targetAvant
}
Add-Type -TypeDefinition @'
using System; using System.ComponentModel; using System.IO; using System.Runtime.InteropServices;
public static class IconeExeGpui {
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr BeginUpdateResource(string fichier, bool effacer);
  [DllImport("kernel32", SetLastError = true)] static extern bool UpdateResource(IntPtr h, IntPtr genre, IntPtr nom, ushort langue, byte[] donnees, uint taille);
  [DllImport("kernel32", SetLastError = true)] static extern bool EndUpdateResource(IntPtr h, bool abandonner);
  public static void Poser(string exe, string ico) {
    byte[] o = File.ReadAllBytes(ico);
    int n = BitConverter.ToUInt16(o, 4);
    IntPtr h = BeginUpdateResource(exe, false);
    if (h == IntPtr.Zero) throw new Win32Exception();
    byte[] groupe = new byte[6 + 14 * n];
    Array.Copy(o, 0, groupe, 0, 6);
    for (int i = 0; i < n; i++) {
      int e = 6 + 16 * i, taille = BitConverter.ToInt32(o, e + 8), debut = BitConverter.ToInt32(o, e + 12);
      byte[] image = new byte[taille];
      Array.Copy(o, debut, image, 0, taille);
      if (!UpdateResource(h, (IntPtr)3, (IntPtr)(i + 1), 0, image, (uint)taille)) throw new Win32Exception();
      Array.Copy(o, e, groupe, 6 + 14 * i, 12);
      groupe[6 + 14 * i + 12] = (byte)(i + 1);
    }
    if (!UpdateResource(h, (IntPtr)14, (IntPtr)1, 0, groupe, (uint)groupe.Length)) throw new Win32Exception();
    if (!EndUpdateResource(h, false)) throw new Win32Exception();
  }
}
'@
Add-Type -TypeDefinition @'
using System; using System.ComponentModel; using System.Runtime.InteropServices; using System.Text;
public static class PaquetJoint {
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr BeginUpdateResource(string fichier, bool effacer);
  [DllImport("kernel32", SetLastError = true)] static extern bool UpdateResource(IntPtr h, IntPtr genre, IntPtr nom, ushort langue, byte[] donnees, uint taille);
  [DllImport("kernel32", SetLastError = true)] static extern bool EndUpdateResource(IntPtr h, bool abandonner);
  public static void Joindre(string exe, byte[] msi, string empreinte, string nom) {
    IntPtr h = BeginUpdateResource(exe, false);
    if (h == IntPtr.Zero) throw new Win32Exception();
    byte[][] donnees = { msi, Encoding.ASCII.GetBytes(empreinte), Encoding.UTF8.GetBytes(nom) };
    for (int i = 0; i < 3; i++) {
      if (!UpdateResource(h, (IntPtr)10, (IntPtr)(101 + i), 0, donnees[i], (uint)donnees[i].Length)) { EndUpdateResource(h, true); throw new Win32Exception(); }
    }
    if (!EndUpdateResource(h, false)) throw new Win32Exception();
  }
}
'@
$installeur = Join-Path (Get-Location) "target\windows\$base-installation.exe"
Copy-Item (Join-Path $target 'installation\release\kiln-installation.exe') $installeur -Force
[IconeExeGpui]::Poser($installeur, (Join-Path (Get-Location) 'assets\Kiln.ico'))
[PaquetJoint]::Joindre($installeur, [IO.File]::ReadAllBytes((Resolve-Path $msi)), $hash, "$base.msi")
$empreinte = (Get-FileHash -Algorithm SHA256 $installeur).Hash.ToLower()
Set-Content -Encoding ascii -Path "$installeur.sha256" -Value "$empreinte  $base-installation.exe"
Get-ChildItem target\windows | ForEach-Object { $_.FullName }
