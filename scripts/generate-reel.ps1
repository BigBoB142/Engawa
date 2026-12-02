param([string]$Ffmpeg = 'ffmpeg.exe')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$resources = Join-Path $root 'desktop/src-tauri/resources'
& $Ffmpeg -hide_banner -loglevel error -y `
    -f lavfi -i 'gradients=s=960x540:r=24:c0=0x181830:c1=0x413568:c2=0x191627:c3=0xd28e91:n=4:type=circular:speed=0.035' `
    -f lavfi -i 'sine=frequency=196:sample_rate=48000' -f lavfi -i 'sine=frequency=293.66:sample_rate=48000' `
    -i (Join-Path $resources 'reel.ru.srt') -t 48 -map 0:v -map 1:a -map 2:a -map 3:s `
    -vf 'vignette=PI/4' -af 'volume=0.05,afade=t=in:d=2,afade=t=out:st=45:d=3' `
    -c:v libx264 -pix_fmt yuv420p -crf 25 -preset fast -c:a aac -b:a 48k -c:s mov_text `
    -metadata:s:a:0 handler_name='Тон · соль' -metadata:s:a:1 handler_name='Тон · ре' `
    -metadata:s:s:0 language=rus -movflags +faststart (Join-Path $resources 'reel.mp4')
if ($LASTEXITCODE -ne 0) { throw 'Cannot generate the demo reel' }
