# Builds build/wifi_bench_idf.bin with the ESP-IDF installation that VS Code uses.
$idf = (Get-Content C:\Espressif\tools\eim_idf.json -Raw | ConvertFrom-Json).idfInstalled[0]
. $idf.activationScript *> $null
Set-Location $PSScriptRoot
& $idf.python "$($idf.path)\tools\idf.py" app
exit $LASTEXITCODE
