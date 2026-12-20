param(
    [Parameter(Mandatory=$true)][string]$FormFrame,
    [Parameter(Mandatory=$true)][string]$OutputFolder
)
$ErrorActionPreference = 'Stop'
$ff = (Resolve-Path -LiteralPath $FormFrame).Path
if (Test-Path -LiteralPath $OutputFolder) { throw 'Choose a new output folder.' }
$out = (New-Item -ItemType Directory -Path $OutputFolder).FullName
$source = Join-Path $PSScriptRoot 'source'
function Get-Inputs {
    $files = @($ff,$PSCommandPath) + @(Get-ChildItem -LiteralPath $source -File | Sort-Object Name | Select-Object -ExpandProperty FullName)
    Get-FileHash -LiteralPath $files -Algorithm SHA256 | ForEach-Object { "$($_.Hash)  $(Split-Path $_.Path -Leaf)" }
}
$inputsBefore = Get-Inputs
function New-FormFramePart([string]$name, [string]$file, [string]$surface) {
    $options = @('make-model','eval',"$source/$name.mm",'-o',"$out/$file.glb",'--preview',"$out/$file-preview.png",'--size','1200','--no-overwrite')
    if ($surface) { $options += @('--surface',"$out/$surface.glb") }
    $response = & $ff @options
    if ($LASTEXITCODE -ne 0) { throw "make-model $name $response" }
    $response | Set-Content -LiteralPath "$out/$file-build.json" -Encoding utf8
    $build = $response | ConvertFrom-Json
    if (!$build.totals.tris -or $build.alerts.non_manifold_parts) { throw "Check $file-build.json" }
}
function Invoke-FormFrameStep([string]$label, [hashtable]$job) {
    $response = $job | ConvertTo-Json -Depth 12 -Compress | & $ff submit --standalone --renderer cpu --threads 4 --json -
    if ($LASTEXITCODE -ne 0) { throw "$label $response" }
    $response | Set-Content -LiteralPath "$out/$label.json" -Encoding utf8
    $result = ($response | ConvertFrom-Json).result
    if ($null -eq $result) { throw "No result for $label" }
    return $result
}
New-FormFramePart 'sangun' 'sangun-body'
New-FormFramePart 'sangun-ink' 'sangun-ink' 'sangun-body'
$null = Invoke-FormFrameStep 'sangun-assembly' @{op='assemble';model="$out/sangun-body.glb";attach=@(@{model="$out/sangun-ink.glb";name='finish'});output="$out/sangun.glb"}
New-FormFramePart 'yi' 'yi'
New-FormFramePart 'teapot' 'teapot'
$heights = @{sangun=1.86529;yi=2.100;teapot=.300}
foreach ($name in 'sangun','yi','teapot') {
    $info = Invoke-FormFrameStep "$name-inspect" @{op='inspect';model="$out/$name.glb";compact=$true}
    if ([math]::Abs($info.bounds_min[1]) -gt .0001 -or !$info.mesh_nodes) { throw "$name ground/mesh check failed" }
    if ([math]::Abs($info.height - $heights[$name]) -gt .0001) { throw "$name height mismatch" }
    Write-Output "$name  height=$($info.height)  meshes=$($info.mesh_nodes.Count)"
}
$shots = Get-Content "$source/views.json" -Raw -Encoding utf8 | ConvertFrom-Json
foreach ($s in $shots) {
    $job = @{op='shot';frame=0;model="$out/$($s.name).glb";output="$out/$($s.name)-$($s.view).png";width=$s.w;height=$s.h;camera=$s.camera;quality='high';lighting='studio';shading='smooth';ssaa=$s.ssaa;tonemap_mode='agx';exposure=.85;ssao=$true;ao_strength=.91;contact_shadows=$false;floor=$false;shadows=$false;rim_light=0;texture_max=2048;background=@{top=@(230,217,196);bottom=@(255,251,240)}}
    $null = Invoke-FormFrameStep "$($s.name)-$($s.view)" $job
}
Get-ChildItem -LiteralPath $out -File | Where-Object Extension -In '.glb','.png' | Sort-Object Name | Get-FileHash -Algorithm SHA256 | ForEach-Object { "$($_.Hash)  $(Split-Path $_.Path -Leaf)" } | Set-Content -LiteralPath "$out/SHA256.txt" -Encoding ascii
foreach ($name in 'sangun','yi','teapot') {
    $style = if ($name -eq 'teapot') { 'hard_surface' } else { 'stylized' }
    $qa = Invoke-FormFrameStep "$name-qa" @{op='mesh-qa';model="$out/$name.glb";stage=4;style=$style}
    Write-Output "$name  $($qa.summary)"
    if ($null -eq $qa.topology.part_issues) { throw 'Build with per-part mesh-qa support required.' }
    if ($qa.topology.non_manifold_edges -ne 0) { throw "Non-manifold geometry in $name. Check topology.part_issues." }
    if ($qa.passed -ne $true) { Write-Warning "Review $name-qa.json before accepting the model." }
}
if (Compare-Object $inputsBefore (Get-Inputs)) { throw 'Input files changed during the build.' }
$inputsBefore | Set-Content -LiteralPath "$out/inputs.txt" -Encoding ascii
