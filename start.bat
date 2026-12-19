@echo off
setlocal
cd /d "%~dp0"

if "%QUANT_SERVER_PORT%"=="" set QUANT_SERVER_PORT=8080

if not exist "web\dist\index.html" (
    echo [quant-rs] Building React frontend...
    pushd web
    if not exist "node_modules" call npm install
    call npm run build
    popd
)

echo ============================================================
echo   quant-rs All-in-One Quant Terminal
echo   Open in browser: http://127.0.0.1:%QUANT_SERVER_PORT%
echo ============================================================
set QUANT_RS_ROOT=%cd%
cargo run --release -p quant-server
endlocal
