param(
 [Parameter(Mandatory)][ValidateSet("Stage","Rollback")][string]$Operation,
 [Parameter(Mandatory)][string]$GameBin,
 [Parameter(Mandatory)][string]$Receipt,
 [string]$HostSource,[string]$HostSha,[string]$AddonSource,[string]$AddonSha
)
$ErrorActionPreference = 'Stop'
$GameBin=(Resolve-Path -LiteralPath $GameBin).Path
if((Get-Item -LiteralPath $GameBin).Attributes -band [IO.FileAttributes]::ReparsePoint){throw "Reparse game Bin prohibited"}
if(Get-Process TS4* -ErrorAction SilentlyContinue){throw "Sims process exists; close normally first"}
function Pin([string]$Path) {
 $f=Get-Item -LiteralPath $Path
 if($f.PSIsContainer -or ($f.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw "Expected normal file"}
 [ordered]@{path=$f.FullName;bytes=$f.Length;sha256=(Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash}
}
function Save-New([string]$Path,$Value) {
 $raw=[Text.Encoding]::UTF8.GetBytes(($Value|ConvertTo-Json -Depth 10)+"`n")
 $f=[IO.File]::Open($Path,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
 try{$f.Write($raw,0,$raw.Length);$f.Flush($true)}finally{$f.Dispose()}
}
function Assert-Pin($Old) {
 $now=Pin $Old.path
 if($now.bytes -ne $Old.bytes -or $now.sha256 -ne $Old.sha256){throw "Physical pin differs: $($Old.path)"}
}
if($Operation -eq "Stage"){
 if(Test-Path -LiteralPath $Receipt){throw "Existing host stage; no replay"}
 $g=Pin (Join-Path $GameBin 'TS4_x64.exe'); $l=Pin (Join-Path $GameBin 'TS4_Launcher_x64.exe')
 foreach($x in @($g,$l)){
   $s=Get-AuthenticodeSignature -LiteralPath $x.path
   if($s.Status -ne 'Valid' -or $s.SignerCertificate.GetNameInfo('SimpleName',$false) -ne 'Electronic Arts, Inc.'){throw "Expected officially signed launcher/game"}
 }
 $hostPin=Pin $HostSource; $addon=Pin $AddonSource
 if($hostPin.sha256 -ne $HostSha -or $addon.sha256 -ne $AddonSha){throw "Host or addon source pin differs"}
 $before=@(Get-ChildItem -LiteralPath $GameBin -Force|ForEach-Object Name|Sort-Object)
 $arr=@(@{source=$hostPin;destination=(Join-Path $GameBin 'dxgi.dll')},@{source=$addon;destination=(Join-Path $GameBin 'ts4hp_reshade_observer.addon64')})
 foreach($x in $arr){if(Test-Path -LiteralPath $x.destination){throw "Existing destination: $($x.destination)"}}
 foreach($n in @('ReShade.ini','ReShade.log','dxgi.log','ReShadePreset.ini')){if(Test-Path -LiteralPath (Join-Path $GameBin $n)){throw "Existing ReShade state: $n"}}
 Save-New ($Receipt+'.pre.json') ([ordered]@{state='EXACT_TEMPORARY_HOST_BEFORE';game=$g;launcher=$l;gameBin=$GameBin;existingNames=$before;planned=$arr})
 $actual=@()
 foreach($x in $arr){
   $i=[IO.File]::Open($x.source.path,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
   try{$o=[IO.File]::Open($x.destination,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None);try{$i.CopyTo($o);$o.Flush($true)}finally{$o.Dispose()}}finally{$i.Dispose()}
   $p=Pin $x.destination
   if($p.sha256 -ne $x.source.sha256 -or $p.bytes -ne $x.source.bytes){throw "Copied host pin differs"}
   Assert-Pin $x.source; $actual+=$p
 }
 Assert-Pin $g; Assert-Pin $l
 $report=[ordered]@{state='EXACT_SUPPORTED_OBSERVER_HOST_STAGED_NO_LAUNCH';gameBin=$GameBin;game=$g;launcher=$l;existingNames=$before;sourceInputs=@($hostPin,$addon);temporaryFiles=$actual;obsOnly=$true}
 Save-New $Receipt $report
 $report|ConvertTo-Json -Depth 8
}else{
 $r=Get-Content -LiteralPath $Receipt -Raw|ConvertFrom-Json
 if($r.gameBin -ne $GameBin){throw "Receipt game root differs"}
 Assert-Pin $r.game; Assert-Pin $r.launcher
 foreach($p in $r.temporaryFiles){
   if((Split-Path -Parent $p.path) -ne $GameBin -or (Split-Path -Leaf $p.path) -notin @('dxgi.dll','ts4hp_reshade_observer.addon64')){throw "Unapproved rollback path"}
   Assert-Pin $p
 }
 foreach($p in $r.temporaryFiles){Remove-Item -LiteralPath $p.path}
 $after=@(Get-ChildItem -LiteralPath $GameBin -Force|ForEach-Object Name|Sort-Object)
 $new=@($after|Where-Object {$_ -notin $r.existingNames})
 $missing=@($r.existingNames|Where-Object {$_ -notin $after})
 Save-New ($Receipt+'.rollback.json') ([ordered]@{state='TEMPORARY_HOST_FILES_REMOVED';existingNamesMissing=$missing;newRuntimeStateRetainedForReview=$new;game=$r.game;launcher=$r.launcher})
 if($missing.Count){throw "Preexisting files missing"}
}
