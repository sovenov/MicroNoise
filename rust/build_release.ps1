param(
    [string] $InnoCompiler,
    [string] $OutputDirectory
)

$ErrorActionPreference = 'Stop'
$source = $PSScriptRoot
$repo = Split-Path -Parent $source
$target = Join-Path $source 'target'
$version = '1.3.0'
$output = if ($OutputDirectory) { $OutputDirectory } else { Join-Path $repo "dist\rust\$version" }
$archiveName = "MicroNoise-$version-win-x64.zip"

if (-not $InnoCompiler) {
    $command = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($command) {
        $InnoCompiler = $command.Source
    } else {
        foreach ($directory in @($env:ProgramFiles, ${env:ProgramFiles(x86)})) {
            $candidate = Join-Path $directory 'Inno Setup 7\ISCC.exe'
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                $InnoCompiler = $candidate
                break
            }
        }
    }
}
if (-not $InnoCompiler -or -not (Test-Path -LiteralPath $InnoCompiler -PathType Leaf)) {
    throw 'Inno Setup compiler is missing. Pass -InnoCompiler with the path to ISCC.exe.'
}
$InnoCompiler = (Resolve-Path -LiteralPath $InnoCompiler).Path
$cargo = Get-Command cargo.exe -ErrorAction SilentlyContinue
$cargoPath = if ($cargo) { $cargo.Source } else { Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe' }

# Cargo loads its toolchain and target settings from its working directory.
$build = Start-Process -FilePath $cargoPath -WorkingDirectory $source -NoNewWindow -Wait -PassThru `
    -ArgumentList ('build --release --locked --target-dir "{0}"' -f $target)
if ($build.ExitCode -ne 0) { throw "Cargo exited with code $($build.ExitCode)" }

$binary = Join-Path $target 'x86_64-pc-windows-msvc\release\MicroNoise.exe'
if ((Get-Item -LiteralPath $binary).VersionInfo.FileVersion -ne $version) {
    throw "MicroNoise.exe has a different version than $version"
}

$stagingParent = (Resolve-Path -LiteralPath $target).Path
$staging = Join-Path $stagingParent ('package-' + [guid]::NewGuid().ToString('N'))
$portable = Join-Path $staging 'MicroNoise'
New-Item -ItemType Directory -Path $portable | Out-Null
try {
    $licenseSource = Join-Path $source 'runtime\licenses'
    Copy-Item -LiteralPath $binary -Destination $portable
    Copy-Item -LiteralPath $licenseSource -Destination $portable -Recurse

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = Join-Path $staging $archiveName
    [IO.Compression.ZipFile]::CreateFromDirectory(
        $portable, $archive, [IO.Compression.CompressionLevel]::Optimal, $true)

    $script = Join-Path $source 'installer\MicroNoise.iss'
    $setup = Start-Process -FilePath $InnoCompiler -WorkingDirectory $source -NoNewWindow -Wait -PassThru `
        -ArgumentList ('/Qp "/DSourceDir={0}" "/O{1}" "{2}"' -f $portable, $staging, $script)
    if ($setup.ExitCode -ne 0) { throw "Inno Setup exited with code $($setup.ExitCode)" }

    New-Item -ItemType Directory -Path $output -Force | Out-Null
    Copy-Item -LiteralPath $binary, $archive, (Join-Path $staging 'MicroNoise Setup.exe') -Destination $output -Force
    $licenses = Join-Path $output 'licenses'
    New-Item -ItemType Directory -Path $licenses -Force | Out-Null
    Get-ChildItem -LiteralPath $licenseSource -File | Copy-Item -Destination $licenses -Force
    Get-ChildItem -LiteralPath $output -File | Where-Object Name -in @('MicroNoise.exe', 'MicroNoise Setup.exe', $archiveName)
} finally {
    $resolved = (Resolve-Path -LiteralPath $staging).Path
    if ((Split-Path -Parent $resolved) -eq $stagingParent -and
        (Split-Path -Leaf $resolved) -match '^package-[0-9a-f]{32}$' -and
        -not ((Get-Item -LiteralPath $resolved).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
