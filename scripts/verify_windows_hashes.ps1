param(
    [Parameter(Mandatory = $true)][string]$Original,
    [Parameter(Mandatory = $true)][string]$Signed,
    [Parameter(Mandatory = $true)][string]$OriginalSha256,
    [Parameter(Mandatory = $true)][string]$SignedSha256
)

$ErrorActionPreference = 'Stop'
if ((Get-FileHash -LiteralPath $Original -Algorithm SHA256).Hash -ine $OriginalSha256) {
    throw 'Preserved unsigned executable hash does not match signing evidence'
}
if ((Get-FileHash -LiteralPath $Signed -Algorithm SHA256).Hash -ine $SignedSha256) {
    throw 'Signed executable hash does not match signing evidence'
}
