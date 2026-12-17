# Builds DiskCanopy.exe. Usage:  .\build.ps1 [-Test] [-Bench] [-UiTest] [-Debug] [-Clean]
param([switch]$Test, [switch]$Bench, [switch]$UiTest, [switch]$Debug, [switch]$Clean)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
. "$root\tools\env.ps1"
$out = "$root\build"
if ($Clean -and (Test-Path $out)) { Remove-Item -Recurse -Force $out }

$common = @('/nologo', '/std:c++20', '/permissive-', '/utf-8', '/EHsc', '/W4', '/MP', '/FS',
            '/DUNICODE', '/D_UNICODE', '/DWINVER=0x0A00', '/D_WIN32_WINNT=0x0A00', "/I$root\src")
$opt = if ($Debug) { @('/Od', '/Zi', '/MTd', '/D_DEBUG') } else { @('/O2', '/GL', '/Gy', '/MT', '/DNDEBUG') }
$link = if ($Debug) { @('/DEBUG') } else { @('/LTCG', '/OPT:REF', '/OPT:ICF') }
$core = Get-ChildItem "$root\src\core\*.cpp" | ForEach-Object FullName

function Invoke-Build($name, $sources, $extraCl, $extraLink) {
    $obj = "$out\obj\$name"
    New-Item -ItemType Directory -Force $obj | Out-Null
    & cl.exe @common @opt @extraCl "/Fo$obj\" "/Fd$obj\" "/Fe$out\$name.exe" @sources /link @link @extraLink
    if ($LASTEXITCODE -ne 0) { throw "Build of $name failed" }
}

if ($Test) {
    Invoke-Build 'tests' ($core + "$root\tests\test_core.cpp") @() @('/SUBSYSTEM:CONSOLE')
    & "$out\tests.exe"
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed' }
    return
}

if ($Bench) {  # times a scan:  .\build\bench.exe C:\ [threads]
    Invoke-Build 'bench' ($core + "$root\tests\bench.cpp") @() @('/SUBSYSTEM:CONSOLE')
    return
}

$ui = Get-ChildItem "$root\src\ui\*.cpp" | ForEach-Object FullName
New-Item -ItemType Directory -Force $out | Out-Null
& rc.exe /nologo /fo "$out\app.res" "$root\res\app.rc"
if ($LASTEXITCODE -ne 0) { throw 'Resource build failed' }
$guiLink = @('/SUBSYSTEM:WINDOWS', "$out\app.res", '/MANIFEST:NO')
if ($UiTest) { Invoke-Build 'DiskCanopy_uitest' ($core + $ui) @('/DDC_UITEST') $guiLink; return }
Invoke-Build 'DiskCanopy' ($core + $ui) @() $guiLink
Copy-Item "$out\DiskCanopy.exe" "$root\DiskCanopy.exe" -Force
Write-Host "Built $root\DiskCanopy.exe"
