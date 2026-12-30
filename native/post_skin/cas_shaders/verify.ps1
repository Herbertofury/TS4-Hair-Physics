# Detached graphics test. All original stage data stays in process memory.
param(
 [Parameter(Mandatory)][string]$Build,
 [Parameter(Mandatory)][string]$Precomp,
 [Parameter(Mandatory)][string]$Fxc,
 [Parameter(Mandatory)][string]$Rlib,
 [string]$Toolchain="1.99.0"
)
$ErrorActionPreference="Stop"
$Build=[IO.Path]::GetFullPath($Build)
$Precomp=(Resolve-Path -LiteralPath $Precomp).Path
$Rlib=(Resolve-Path -LiteralPath $Rlib).Path
$Fxc=(Resolve-Path -LiteralPath $Fxc).Path
$deps=Split-Path $Rlib
$ids=658,900,902,931,933,967,992
$inputs=@($Precomp,$Rlib,$Fxc,$PSCommandPath)
foreach ($file in @("cas.hlsl","contract.hpp","CMakeLists.txt","verify.cpp","verify.rs","../stage_catalog.hpp","../pose_contract.hpp")) {
    $inputs+=Join-Path $PSScriptRoot $file
}
function Get-FrameProofPins($paths){
    foreach ($p in $paths) {
        $f=Get-Item -LiteralPath $p
        [ordered]@{name=$f.Name;bytes=$f.Length;sha256=(Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash}
    }
}
$before=@(Get-FrameProofPins $inputs)
if ($before[0].sha256 -ne "62ffab0f85c3af8ace5a375c968216d1ada2b1c9c2d18f32aa4b25d250a0b101") {throw "Unsupported PRECOMP"}
cmake -S $PSScriptRoot -B $Build -G "Visual Studio 17 2022" -A x64 "-DTHP_FXC=$Fxc"
if($LASTEXITCODE){throw "Configure failed"}
cmake --build $Build --config Release --parallel 1
if($LASTEXITCODE){throw "Build failed"}
rustc "+$Toolchain" --edition=2021 --extern "external_cas_shader=$Rlib" -L "dependency=$deps" -L "native=$Build/Release" "$PSScriptRoot/verify.rs" -o "$Build/Release/verify.exe"
if($LASTEXITCODE){throw "Shader reader build failed"}
$artifacts=@("$Build/Release/verify.exe","$Build/Release/cas_warp.dll")
foreach($id in $ids){$artifacts+="$Build/cas_$id.cso";$artifacts+="$Build/cas_$id.hpp"}
$tested=@(Get-FrameProofPins $artifacts)
Push-Location -LiteralPath $Build
try{
    $lines=@(& ./Release/verify.exe $Precomp)
    if($LASTEXITCODE){throw "WARP stage test failed"}
}finally{Pop-Location}
foreach($id in $ids){
    if(@($lines|Where-Object {$_ -match "^VS$id [0-9]+ [a-f0-9]{64} PASS$"}).Count -ne 1){throw "Missing VS$id pass"}
    if(@($lines|Where-Object {$_ -match "^VS$id zero_exact=[1-9]"}).Count -ne 1){throw "Missing VS$id comparison"}
}
if(($before|ConvertTo-Json -Compress) -ne (@(Get-FrameProofPins $inputs)|ConvertTo-Json -Compress)){throw "Source changed"}
if(($tested|ConvertTo-Json -Compress) -ne (@(Get-FrameProofPins $artifacts)|ConvertTo-Json -Compress)){throw "Artifact changed"}
$report=[ordered]@{kind="detached-D3D11-WARP";game_activated=$false;source=$before;tested=$tested;stdout=$lines}
$receipt=Join-Path $Build ("qualification-"+(Get-FileHash -LiteralPath "$Build/Release/cas_warp.dll").Hash.Substring(0,16)+".json")
$raw=[Text.Encoding]::UTF8.GetBytes(($report|ConvertTo-Json -Depth 6))
if(Test-Path -LiteralPath $receipt){
    if((Get-Content -Raw -LiteralPath $receipt) -eq [Text.Encoding]::UTF8.GetString($raw)) {Get-FileHash -LiteralPath $receipt; return}
    $receipt=Join-Path $Build ("qualification-"+[guid]::NewGuid().ToString("N")+".json")
}
$file=[IO.File]::Open($receipt,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
try{$file.Write($raw,0,$raw.Length)}finally{$file.Dispose()}
$lines
Get-FileHash -LiteralPath $receipt
