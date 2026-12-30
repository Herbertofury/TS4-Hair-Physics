param(
 [Parameter(Mandatory)][string]$Build,
 [Parameter(Mandatory)][string]$Evidence,
 [Parameter(Mandatory)][string]$Precomp,
 [Parameter(Mandatory)][string]$Rlib,
 [Parameter(Mandatory)][string]$Fxc,
 [string]$Toolchain="1.99.0"
)
$ErrorActionPreference='Stop'
$Build=[IO.Path]::GetFullPath($Build,(Get-Location).Path)
$Evidence=[IO.Path]::GetFullPath($Evidence,(Get-Location).Path)
if(Test-Path -LiteralPath $Evidence){throw 'Expected an unused private receipt path'}
$Precomp=(Resolve-Path -LiteralPath $Precomp).Path
$Rlib=(Resolve-Path -LiteralPath $Rlib).Path
$Fxc=(Resolve-Path -LiteralPath $Fxc).Path
$loader=(Resolve-Path -LiteralPath "$PSScriptRoot/../../post_skin/cas_shaders/verify.rs").Path
$inputs=@($Precomp,$Rlib,$Fxc,$PSCommandPath,$loader)
foreach($name in @("CMakeLists.txt","tests.cpp","consumer.hlsl","residual.cpp","residual.rs","../current_pose.cpp","../current_pose.hpp","../current_pose.hlsl","../current_pose.correction.hlsl","../../post_skin/stage_catalog.hpp","../../post_skin/pose_contract.hpp","../../post_skin/cas_shaders/contract.hpp","../../post_skin/cas_shaders/cas.hlsl")){
    $inputs+=Join-Path $PSScriptRoot $name
}
$rust=(Resolve-Path -LiteralPath "$PSScriptRoot/../../../rust").Path
$inputs+=@(Get-ChildItem -LiteralPath "$rust/src" -File -Filter '*.rs' | Sort-Object Name | ForEach-Object FullName)
function Get-CurrentPosePins($files){
    foreach($file in $files){
        $f=Get-Item -LiteralPath $file
        [ordered]@{file=$f.Name;size=$f.Length;sha256=(Get-FileHash -LiteralPath $f.FullName).Hash}
    }
}
$inputs+=@(Get-ChildItem -LiteralPath "$PSScriptRoot/.." -Filter "guide_*" -File | Sort-Object Name | ForEach-Object FullName)
$inputs+=Join-Path $PSScriptRoot "../guide_warp/CMakeLists.txt"
$before=@(Get-CurrentPosePins $inputs)
if($before[0].sha256 -ne "62ffab0f85c3af8ace5a375c968216d1ada2b1c9c2d18f32aa4b25d250a0b101"){throw 'PRECOMP changed'}
cmake -S $PSScriptRoot -B $Build -G 'Visual Studio 17 2022' -A x64 "-DTHP_FXC=$Fxc"
if($LASTEXITCODE){throw 'Configuration failed'}
cmake --build $Build --config Release --parallel 1
if($LASTEXITCODE){throw 'Build failed'}
$runner="$Build/Release/verify.exe"
$deps=Split-Path $Rlib
rustc "+$Toolchain" --edition=2021 --extern "external_cas_shader=$Rlib" -L "dependency=$deps" -L "native=$Build/Release" $loader -o $runner
if($LASTEXITCODE){throw 'Reader build failed'}
$solver="$Build/Release/residual.exe"
$prior=$env:CARGO_MANIFEST_DIR
try{
    $env:CARGO_MANIFEST_DIR=$rust
    rustc "+$Toolchain" --test --edition=2021 --extern "external_cas_shader=$Rlib" -L "dependency=$deps" -L "native=$Build/Release" "$PSScriptRoot/residual.rs" -o $solver
    if($LASTEXITCODE){throw 'Moving-hand fixture build failed'}
}finally{$env:CARGO_MANIFEST_DIR=$prior}
$artifacts=@($runner,"$Build/Release/current_pose.lib","$Build/Release/cas_warp.dll","$Build/consumer.hpp","$Build/current_skin_bytecode.hpp","$Build/current_seal_bytecode.hpp")
$artifacts+=@($solver,"$Build/current_validate_bytecode.hpp","$Build/current_publish_bytecode.hpp")
$stages=@(658,900,902,931,933,967,992)
foreach($vs in $stages){$artifacts+="$Build/guarded_$vs.cso"}
$tested=@(Get-CurrentPosePins $artifacts)
$lines=@(& $runner $Precomp)
if($LASTEXITCODE){$lines;throw 'Original-stage comparison failed'}
foreach($vs in @(900,902,931,933,967,992)){
    foreach($mode in @('immediate','deferred')){
        if(@($lines|Where-Object {$_ -like "VS$vs $mode same-list world/root/palette PASS references=3 invalid_neutral=2 max_error=*"}).Count -ne 1){throw "Missing $mode VS$vs"}
    }
}
if($lines -notcontains 'VS658 no world transform: rejected'){throw 'Missing scaled-only rejection'}
$prior=$env:THP_TEST_SHADER_PATH
Push-Location -LiteralPath $Build
try{
    $env:THP_TEST_SHADER_PATH=$Precomp
    $moved=@(& $solver --exact solver_to_seven_passes --nocapture)
    if($LASTEXITCODE){$moved;throw 'Guarded shader comparison failed'}
}finally{Pop-Location;$env:THP_TEST_SHADER_PATH=$prior}
foreach($vs in $stages){
    foreach($mode in @('immediate','deferred')){
        if(@($moved|Where-Object {$_ -like "VS$vs $mode Rust contact -> guarded GS PASS valid=1 native_exact=7 bytes_per_pass=*"}).Count -ne 1){throw "Missing $mode guarded result VS$vs"}
    }
}
foreach($mode in @('immediate','deferred')){
    if(@($moved|Where-Object {$_ -eq "VS931/992 $mode paired basis and pose byte-exact ticks=6"}).Count -ne 1){throw "Missing $mode paired basis result"}
    if(@($moved|Where-Object {$_ -like "Current pose -> GPU guides -> 7 guarded passes $mode PASS*"}).Count -ne 1){throw "Missing $mode GPU solver"}
}
$lines+=$moved
if(($before|ConvertTo-Json -Compress) -ne (@(Get-CurrentPosePins $inputs)|ConvertTo-Json -Compress)){throw 'Inputs changed'}
if(($tested|ConvertTo-Json -Compress) -ne (@(Get-CurrentPosePins $artifacts)|ConvertTo-Json -Compress)){throw 'Artifacts changed'}
$record=[ordered]@{kind='detached D3D11.1 WARP';game_activated=$false;inputs=$before;tested=$tested;stdout=$lines}
$raw=[Text.Encoding]::UTF8.GetBytes(($record|ConvertTo-Json -Depth 6))
$stream=[IO.File]::Open($Evidence,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
try{$stream.Write($raw,0,$raw.Length);$stream.Flush($true)}finally{$stream.Dispose()}
$lines
Get-FileHash -LiteralPath $Evidence
