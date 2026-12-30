# Run only outside performance measurements. No host, game or profile access.
param(
    [Parameter(Mandatory)][string]$Build,
    [Parameter(Mandatory)][string]$Fxc,
    [Parameter(Mandatory)][string]$Evidence,
    [string]$Precomp,
    [string]$Rlib,
    [string]$Toolchain="1.99.0"
)
$ErrorActionPreference='Stop'
$Build=[IO.Path]::GetFullPath($Build,(Get-Location).Path)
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
if([bool]$Precomp -ne [bool]$Rlib){throw 'Supply both the installed PRECOMP and the matching External CAS reader'}
if($Precomp){
    $Precomp=(Resolve-Path -LiteralPath $Precomp).Path
    $Rlib=(Resolve-Path -LiteralPath $Rlib).Path
    $files+=@($Precomp,$Rlib)
}
foreach($name in @('CMakeLists.txt','dx11_backend.cpp','dx11_backend.hpp','post_skin.hlsl','backend_tests.cpp',
    'dx11_backend_cas_tests.hpp','rust_warp.rs','verify_backend.ps1','stage_catalog.hpp','pose_contract.hpp',
    '../dx11/current_pose.hpp','cas_shaders/contract.hpp','cas_shaders/cas.hlsl','cas_shaders/CMakeLists.txt','cas_shaders/verify.rs')){
    $files+= Join-Path $source $name
}
$files+=@(Get-ChildItem -LiteralPath (Join-Path $source '../../rust/src') -File -Filter '*.rs' | Sort-Object Name | ForEach-Object FullName)
$before=@(Measure-Inputs $files)
$rust=rustc --version
if($LASTEXITCODE){throw 'Rust compiler unavailable'}
$cmake=@(& cmake -S $source -B $Build "-DTHP_FXC=$Fxc")
if($LASTEXITCODE){throw 'Configuration failed'}
$targets=@('dx11_backend_tests','dx11_rust_fixture')
if($Precomp){$targets+='cas_warp'}
$compiled=@(& cmake --build $Build --config Release --target @targets --parallel 1)
if($LASTEXITCODE){$compiled;throw 'Backend compilation failed'}
$exe=Join-Path $release 'rust_warp.exe'
$oldManifest=$env:CARGO_MANIFEST_DIR
try{
    $env:CARGO_MANIFEST_DIR=(Resolve-Path -LiteralPath (Join-Path $source '../../rust')).Path
    & rustc --edition=2021 --test (Join-Path $source 'rust_warp.rs') -L "native=$release" -o $exe
}finally{$env:CARGO_MANIFEST_DIR=$oldManifest}
if($LASTEXITCODE){throw 'Rust fixture compilation failed'}
$binaries=@($exe)
foreach($name in @('dx11_backend_tests.exe','ts4hp_dx11_backend.lib','dx11_rust_fixture.dll')){
    $binaries+= Join-Path $release $name
}
$stages=@(658,900,902,931,933,967,992)
foreach($id in $stages){
    $binaries+=Join-Path $Build "cas_shaders/cas_$id.hpp"
    $binaries+=Join-Path $Build "guarded_$id.hpp"
}
$binaries+=Join-Path $Build 'ts4hp_post_skin.hpp'
if($Precomp){
    $runner=Join-Path $release 'verify_cas.exe'
    $deps=Split-Path $Rlib
    & rustc "+$Toolchain" --edition=2021 --extern "external_cas_shader=$Rlib" -L "dependency=$deps" -L "native=$release" (Join-Path $source 'cas_shaders/verify.rs') -o $runner
    if($LASTEXITCODE){throw 'Unable to compile CAS stage runner'}
    $binaries+=@($runner,(Join-Path $release 'cas_warp.dll'))
}
$pins=@(Measure-Inputs $binaries)
$native=@(& $binaries[1])
if($LASTEXITCODE -or @($native | Where-Object {$_ -like '* PASS:*'}).Count -ne 4){$native;throw 'WARP state test failed'}
$callbacks=@(& $exe --exact real_packet_warp --nocapture)
if($LASTEXITCODE -or @($callbacks | Where-Object {$_ -like 'Rust hand contact*'}).Count -ne 2){$callbacks;throw 'Rust callback test failed'}
$cas=@()
if($Precomp){
    $cas=@(& $runner $Precomp)
    if($LASTEXITCODE){$cas;throw 'Installed shader integration failed'}
    foreach($id in $stages){
        foreach($mode in @('immediate','deferred')){
            if(@($cas | Where-Object {$_ -eq "VS$id $mode displaced=1 restored=b0,b2,b3,b4,b5 issued=1 controls=1 PASS"}).Count -ne 1){
                throw "Missing $mode result for VS$id"
            }
            foreach($case in @('accepted','rejected-status','rejected-tick')){
                if(@($cas | Where-Object {$_ -eq "VS$id $mode GPU $case restored=t2,b6 issued=1 controls=1 PASS"}).Count -ne 1){
                    throw "Missing $mode GPU $case for VS$id"
                }
            }
        }
    }
}
$after=@(Measure-Inputs $files)
$readback=@(Measure-Inputs $binaries)
if(($before|ConvertTo-Json -Compress) -ne ($after|ConvertTo-Json -Compress) -or
   ($pins|ConvertTo-Json -Compress) -ne ($readback|ConvertTo-Json -Compress)){throw 'Inputs changed during qualification'}
$receipt=[ordered]@{kind='detached-D3D11-WARP';game_activated=$false;source=$before;binaries=$pins;
    rust=$rust;configure=$cmake;build=$compiled;draw=$native;callback=$callbacks;cas=$cas}
$data=[Text.Encoding]::UTF8.GetBytes(($receipt|ConvertTo-Json -Depth 6))
$out=[IO.File]::Open($Evidence,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
try{$out.Write($data,0,$data.Length);$out.Flush($true)}finally{$out.Dispose()}
$native
$callbacks
$cas
Get-FileHash -LiteralPath $Evidence

