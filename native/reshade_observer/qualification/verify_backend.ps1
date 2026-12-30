# Run only outside performance measurements. No host, game or profile access.
param(
    [Parameter(Mandatory)][string]$Build,
    [Parameter(Mandatory)][string]$Fxc,
    [Parameter(Mandatory)][string]$Evidence
)
$ErrorActionPreference='Stop'
$Build=(Resolve-Path -LiteralPath $Build).Path
$Fxc=(Resolve-Path -LiteralPath $Fxc).Path
$Evidence=[IO.Path]::GetFullPath($Evidence,(Get-Location).Path)
if(Test-Path -LiteralPath $Evidence){throw 'Use a new receipt path'}
$source=$PSScriptRoot
$release=Join-Path $Build 'Release'
function Measure-Inputs([string[]]$Paths) {
    foreach($item in $Paths) {
        $file=Get-Item -LiteralPath $item
        if($file.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Unexpected link'}
        [ordered]@{file=$file.Name;sha256=(Get-FileHash -LiteralPath $file.FullName).Hash;bytes=$file.Length}
    }
}
$files=@($Fxc)
foreach($name in @('CMakeLists.txt','dx11_backend.cpp','dx11_backend.hpp','post_skin.hlsl','backend_tests.cpp','rust_warp.rs','verify_backend.ps1')){
    $files+= Join-Path $source $name
}
$files+=@(Get-ChildItem -LiteralPath (Join-Path $source '../../../rust/src') -File -Filter '*.rs' | Sort-Object Name | ForEach-Object FullName)
$before=@(Measure-Inputs $files)
$rust=rustc --version
if($LASTEXITCODE){throw 'Rust compiler unavailable'}
$cmake=@(& cmake -S $source -B $Build "-DTHP_FXC=$Fxc")
if($LASTEXITCODE){throw 'Configuration failed'}
$compiled=@(& cmake --build $Build --config Release --target dx11_backend_tests dx11_rust_fixture --parallel 1)
if($LASTEXITCODE){$compiled;throw 'Backend compilation failed'}
$exe=Join-Path $release 'rust_warp.exe'
& rustc --edition=2021 --test (Join-Path $source 'rust_warp.rs') -L "native=$release" -o $exe
if($LASTEXITCODE){throw 'Rust fixture compilation failed'}
$binaries=@($exe)
foreach($name in @('dx11_backend_tests.exe','ts4hp_dx11_backend.lib','dx11_rust_fixture.dll')){
    $binaries+= Join-Path $release $name
}
$pins=@(Measure-Inputs $binaries)
$native=@(& $binaries[1])
if($LASTEXITCODE -or @($native | Where-Object {$_ -like '* PASS:*'}).Count -ne 4){$native;throw 'WARP state test failed'}
$callbacks=@(& $exe --exact real_packet_warp --nocapture)
if($LASTEXITCODE -or @($callbacks | Where-Object {$_ -like 'Rust hand contact*'}).Count -ne 2){$callbacks;throw 'Rust callback test failed'}
$after=@(Measure-Inputs $files)
$readback=@(Measure-Inputs $binaries)
if(($before|ConvertTo-Json -Compress) -ne ($after|ConvertTo-Json -Compress) -or
   ($pins|ConvertTo-Json -Compress) -ne ($readback|ConvertTo-Json -Compress)){throw 'Inputs changed during qualification'}
$receipt=[ordered]@{kind='detached-D3D11-WARP';game_activated=$false;source=$before;binaries=$pins;
    rust=$rust;configure=$cmake;build=$compiled;draw=$native;callback=$callbacks}
$data=[Text.Encoding]::UTF8.GetBytes(($receipt|ConvertTo-Json -Depth 6))
$out=[IO.File]::Open($Evidence,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
try{$out.Write($data,0,$data.Length);$out.Flush($true)}finally{$out.Dispose()}
$native
$callbacks
Get-FileHash -LiteralPath $Evidence

