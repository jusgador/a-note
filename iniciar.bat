@echo off
setlocal
chcp 65001 >nul
cd /d "%~dp0"

REM Garante Rust/Cargo no PATH mesmo ao abrir pelo Explorer
if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
)

where pnpm >nul 2>&1
if errorlevel 1 (
    echo [ERRO] pnpm nao encontrado no PATH. Instale Node.js + pnpm primeiro.
    pause
    exit /b 1
)

where cargo >nul 2>&1
if errorlevel 1 (
    echo [ERRO] cargo ^(Rust^) nao encontrado em "%USERPROFILE%\.cargo\bin" nem no PATH.
    pause
    exit /b 1
)

if not exist "node_modules" (
    echo Instalando dependencias do frontend...
    call pnpm install
    if errorlevel 1 (
        echo [ERRO] Falha ao instalar dependencias.
        pause
        exit /b 1
    )
)

if /i "%~1"=="build" (
    echo ============================================
    echo  A Note - Gerando instalador Windows
    echo ============================================
    REM Pelo script, e nao por "pnpm tauri build" direto: ele tira dos binarios os
    REM caminhos das pastas desta maquina: a pasta do usuario e a do projeto.
    call pnpm release
    if errorlevel 1 (
        echo.
        echo [ERRO] O build falhou. Veja as mensagens acima.
        pause
        exit /b 1
    )
    echo.
    echo Instaladores gerados em: src-tauri\target\release\bundle\
    pause
    exit /b 0
)

if /i "%~1"=="test" (
    echo ============================================
    echo  A Note - Rodando testes
    echo ============================================
    call pnpm exec tsc --noEmit
    if errorlevel 1 (
        pause
        exit /b 1
    )
    call pnpm test
    if errorlevel 1 (
        pause
        exit /b 1
    )
    cargo test --manifest-path src-tauri\Cargo.toml
    if errorlevel 1 (
        pause
        exit /b 1
    )
    echo.
    echo Todos os testes passaram!
    pause
    exit /b 0
)

echo ============================================
echo  A Note - Modo Desenvolvimento
echo ============================================
echo  (Dica: use "iniciar.bat build" para gerar o instalador)
echo.
call pnpm tauri dev
if errorlevel 1 (
    echo.
    echo [ERRO] O aplicativo encerrou com erro. Veja as mensagens acima.
    pause
    exit /b 1
)
