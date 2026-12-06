# Cria a chave que assina o APK de release do A Note para Android.
#
# Rode uma vez, num terminal PowerShell, e digite a senha quando pedir. A chave e o arquivo com
# a senha ficam fora do repositório, na pasta escolhida (por padrão %USERPROFILE%\.anote-assinatura).
# O Gradle (src-tauri/gen/android/app/build.gradle.kts) lê essa pasta; outra pasta pode ser
# indicada na variável ANOTE_KEYSTORE_PROPERTIES, com o caminho do keystore.properties.
#
# Guarde uma cópia da chave (.p12) e da senha fora do computador, por exemplo num gerenciador de
# senhas: sem elas não se publica atualização do app, e quem tiver as duas assina como o A Note.
#
#   powershell -ExecutionPolicy Bypass -File scripts\criar-chave-android.ps1
#   ... -Pasta D:\Android\keystores -Nome "CN=A Note, O=Seu Nome"
#   ... -SemSenhaNoArquivo   (a senha não é gravada; defina ANOTE_KEYSTORE_PASSWORD ao gerar o APK)

param(
    [string]$Pasta = (Join-Path $env:USERPROFILE ".anote-assinatura"),
    [string]$Nome = "CN=A Note",
    [switch]$SemSenhaNoArquivo
)

$ErrorActionPreference = "Stop"

$keytool = if ($env:JAVA_HOME) { Join-Path $env:JAVA_HOME "bin\keytool.exe" } else { "keytool.exe" }
if (-not (Get-Command $keytool -ErrorAction SilentlyContinue)) {
    throw "keytool não encontrado. Defina JAVA_HOME para o JDK (por exemplo D:\Android\jdk-17)."
}

$chave = Join-Path $Pasta "a-note-release.p12"
$propriedades = Join-Path $Pasta "keystore.properties"
if (Test-Path $chave) {
    throw "Já existe uma chave em $chave. Ela não será substituída: perder a chave antiga impede atualizar o app."
}

New-Item -ItemType Directory -Force -Path $Pasta | Out-Null
# Só o usuário atual lê a pasta
icacls $Pasta /inheritance:r /grant:r "$($env:USERNAME):(OI)(CI)F" | Out-Null

$senha1 = Read-Host "Senha da chave (12 caracteres ou mais)" -AsSecureString
$senha2 = Read-Host "Repita a senha" -AsSecureString
$ptr1 = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($senha1)
$ptr2 = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($senha2)
try {
    $texto1 = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr1)
    $texto2 = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr2)
    if ($texto1 -ne $texto2) { throw "As senhas não conferem." }
    if ($texto1.Length -lt 12) { throw "A senha precisa ter 12 caracteres ou mais." }

    # A senha vai ao keytool por variável de ambiente deste processo, não pela linha de comando
    $env:ANOTE_KS_PASS = $texto1
    & $keytool -genkeypair -keystore $chave -storetype PKCS12 -alias anote `
        -keyalg RSA -keysize 4096 -validity 10000 -dname $Nome `
        -storepass:env ANOTE_KS_PASS
    if ($LASTEXITCODE -ne 0) { throw "O keytool não criou a chave." }

    $linhas = @(
        "storeFile=$($chave -replace '\\', '/')",
        "keyAlias=anote"
    )
    if (-not $SemSenhaNoArquivo) { $linhas += "password=$texto1" }
    [IO.File]::WriteAllLines($propriedades, $linhas)
}
finally {
    Remove-Item Env:\ANOTE_KS_PASS -ErrorAction SilentlyContinue
    [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr1)
    [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr2)
}

Write-Host ""
Write-Host "Chave criada: $chave"
Write-Host "Configuração do Gradle: $propriedades"
if ($SemSenhaNoArquivo) {
    Write-Host "A senha não foi gravada: defina ANOTE_KEYSTORE_PASSWORD antes de gerar o APK."
}
Write-Host "Guarde uma cópia da chave e da senha fora deste computador."
