#Requires -Version 7.0
<#
.SYNOPSIS
Converts the merged Qwen3-TTS RU-Stress-CF checkpoint to BF16 and Q4_K_M GGUF.

.DESCRIPTION
Use the converter and llama-quantize from llama.cpp b11120. Install the
converter's Python requirements and keep the quantizer next to its DLLs.
CheckpointDir is the downloaded Hugging Face model directory. The resulting
talker GGUF uses the stock Qwen3-TTS 1.7B Base mmproj at inference time.
#>
[CmdletBinding()]
param(
    [string]$CheckpointDir = (Join-Path $PSScriptRoot '../target/tts-ru-stress/hf'),
    [string]$LlamaCppDir = (Join-Path $PSScriptRoot '../target/tts-ru-stress/llama.cpp-b11120'),
    [string]$Quantizer = (Join-Path $PSScriptRoot '../target/tts-ru-stress/profile/tts-runtime/llama-quantize.exe'),
    [string]$OutputDir = (Join-Path $PSScriptRoot '../target/tts-ru-stress/reconverted'),
    [string]$Python = 'python'
)

$ErrorActionPreference = 'Stop'
$checkpoint = (Resolve-Path -LiteralPath $CheckpointDir).Path
$converter = (Resolve-Path -LiteralPath (Join-Path $LlamaCppDir 'convert_hf_to_gguf.py')).Path
$quantizerExe = (Resolve-Path -LiteralPath $Quantizer).Path
if (!(Test-Path -LiteralPath (Join-Path $checkpoint 'model.safetensors') -PathType Leaf)) {
    throw "Missing merged model.safetensors in $checkpoint"
}

$modelName = 'Qwen3-TTS-12Hz-1.7B-RU-Stress-CF'
$output = (New-Item -ItemType Directory -Path $OutputDir -Force).FullName
$stage = (New-Item -ItemType Directory -Path (Join-Path $output ".convert-$([guid]::NewGuid())")).FullName
$bf16Name = "$modelName-BF16.gguf"
$q4Name = "$modelName-Q4_K_M.gguf"
$stagedBf16 = Join-Path $stage $bf16Name
$stagedQ4 = Join-Path $stage $q4Name
$bf16 = Join-Path $output $bf16Name
$q4 = Join-Path $output $q4Name

try {
    & $Python $converter $checkpoint --model-name $modelName --outtype bf16 --outfile $stagedBf16
    if ($LASTEXITCODE -ne 0) {
        throw "GGUF conversion failed (exit $LASTEXITCODE)"
    }

    & $quantizerExe $stagedBf16 $stagedQ4 Q4_K_M
    if ($LASTEXITCODE -ne 0) {
        throw "Q4_K_M quantization failed (exit $LASTEXITCODE)"
    }

    [System.IO.File]::Move($stagedBf16, $bf16, $true)
    [System.IO.File]::Move($stagedQ4, $q4, $true)
    Get-Item -LiteralPath $bf16, $q4
} finally {
    Remove-Item -LiteralPath $stagedBf16, $stagedQ4 -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $stage -ErrorAction SilentlyContinue
}
