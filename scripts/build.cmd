@echo off
setlocal
set "ROOT=%~dp0.."
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

echo === [1/3] Rust Workspace (Test + Release) ===
pushd "%ROOT%\core"
cargo test --workspace --all-targets || exit /b 1
cargo build --workspace --release || exit /b 1
popd

echo === [2/3] Staging dist\ ===
if exist "%ROOT%\dist" rmdir /s /q "%ROOT%\dist"
mkdir "%ROOT%\dist"
copy /Y "%ROOT%\core\target\release\pico-daemon.exe" "%ROOT%\dist\" >nul
copy /Y "%ROOT%\core\target\release\driver_pico_pipe_redirect.dll" "%ROOT%\dist\" >nul

echo === [3/3] Build Complete: %ROOT%\dist ===
dir /b "%ROOT%\dist"
