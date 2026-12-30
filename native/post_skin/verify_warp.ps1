param(
    [Parameter(Mandatory)][string]$Release,
    [Parameter(Mandatory)][string]$Precomp,
    [Parameter(Mandatory)][string]$Core,
    [Parameter(Mandatory)][string]$Evidence
)
$ErrorActionPreference='Stop'
if(Test-Path -LiteralPath $Evidence){throw 'Use an unused output receipt'}
$Release=(Resolve-Path -LiteralPath $Release).Path
$Precomp=(Resolve-Path -LiteralPath $Precomp).Path
$Core=(Resolve-Path -LiteralPath $Core).Path
$root=(Get-Location).Path
$items=@($Precomp,$Core)
foreach($file in @('test_stages.exe','warp_fixture.dll','post_skin.cso')){$items+=Join-Path $Release $file}
foreach($file in @('stage_metadata.rs','warp_fixture.cpp','post_skin.hlsl')){$items+=Join-Path $PSScriptRoot $file}
function Get-Identities {
    foreach($file in $items){
        $f=Get-Item -LiteralPath $file
        [ordered]@{name=$f.Name;bytes=$f.Length;sha256=(Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash}
    }
}
$before=@(Get-Identities)
if($before[0].sha256 -ne '62ffab0f85c3af8ace5a375c968216d1ada2b1c9c2d18f32aa4b25d250a0b101'){throw 'Unqualified PRECOMP'}
if((Split-Path $Core -Leaf) -ne 'ts4_hair_physics.dll' -or (Test-Path -LiteralPath (Join-Path $Release 'ts4_hair_physics.dll'))){throw 'Unexpected core binding'}
$oldPath=$env:PATH
try{
    $env:PATH="$(Split-Path $Core);$oldPath"
    Set-Location -LiteralPath $Release
    $lines=@(& ./test_stages.exe $Precomp vs924 vs978 ps3051)
    if($LASTEXITCODE -ne 0){throw "Stage fixture failed $LASTEXITCODE"}
}finally{
    $env:PATH=$oldPath
    Set-Location -LiteralPath $root
}
$after=@(Get-Identities)
if(($before|ConvertTo-Json -Compress) -ne ($after|ConvertTo-Json -Compress)){throw 'Evidence input changed'}
if(@($lines | Where-Object {$_ -like 'Rust V2*PASS'}).Count -ne 2 -or @($lines | Where-Object {$_ -like 'WARP:*PASS'}).Count -ne 2){throw 'Incomplete Rust or WARP coverage'}
$receipt=[ordered]@{kind='detached-WARP';game_activated=$false;inputs=$before;stdout=$lines}
$raw=[Text.Encoding]::UTF8.GetBytes(($receipt|ConvertTo-Json -Depth 6))
$file=[IO.File]::Open($Evidence,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
try{$file.Write($raw,0,$raw.Length);$file.Flush($true)}finally{$file.Dispose()}
Get-FileHash -LiteralPath $Evidence

