<#
.SYNOPSIS
    Locally signs WirelessBattery.exe using a self-signed Authenticode certificate
    (for local testing / avoiding unsigned warnings on your own machine).
#>
param(
    [string]$ExePath = "$PSScriptRoot\..\target\release\wireless-battery.exe",
    [string]$CertSubject = "CN=WirelessBattery Local Dev"
)

if (-not (Test-Path $ExePath)) {
    Write-Error "Executable not found at $ExePath. Build with 'cargo build --release' first."
    exit 1
}

$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
    Where-Object { $_.Subject -eq $CertSubject } |
    Select-Object -First 1

if (-not $cert) {
    Write-Host "Creating self-signed local code-signing certificate ($CertSubject)..."
    $cert = New-SelfSignedCertificate `
        -Type CodeSigningCert `
        -Subject $CertSubject `
        -CertStoreLocation "Cert:\CurrentUser\My" `
        -NotAfter (Get-Date).AddYears(5)
    Write-Host "Certificate created. To trust it locally, import its public key into CurrentUser\Root."
}

$sig = Set-AuthenticodeSignature -FilePath $ExePath -Certificate $cert -HashAlgorithm SHA256
Write-Host "Signature status: $($sig.Status) ($($sig.StatusMessage))"
