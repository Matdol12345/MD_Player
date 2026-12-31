@echo off
setlocal
cd /d "%~dp0"

echo ==== MD_Player build ====

where cargo >nul 2>nul
if errorlevel 1 (
    echo [ERROR] cargo not found. Please install Rust.
    goto :fail
)

if "%MPV_SOURCE%"=="" (
    echo [ERROR] Environment variable MPV_SOURCE is not set.
    echo         Example: setx MPV_SOURCE C:\mpv-sdk   ^(then open a new terminal^)
    goto :fail
)

if not exist "%MPV_SOURCE%\64\mpv.lib" (
    echo [ERROR] "%MPV_SOURCE%\64\mpv.lib" not found.
    goto :fail
)
if not exist "%MPV_SOURCE%\64\libmpv-2.dll" (
    echo [ERROR] "%MPV_SOURCE%\64\libmpv-2.dll" not found.
    goto :fail
)

echo.
echo [1/2] cargo build --release
cargo build --release
if errorlevel 1 (
    echo [ERROR] Build failed. See the messages above.
    goto :fail
)

echo.
echo [2/2] Copying libmpv-2.dll
copy /y "%MPV_SOURCE%\64\libmpv-2.dll" "target\release\" >nul
if errorlevel 1 (
    echo [ERROR] Failed to copy DLL.
    goto :fail
)

rem vulkan-1.dll (optional): libmpv needs it on PCs without a graphics driver (WinPE)
if exist "%MPV_SOURCE%\64\vulkan-1.dll" copy /y "%MPV_SOURCE%\64\vulkan-1.dll" "target\release\" >nul

rem MDPlayerIco.dll (optional): per-extension file icons, made by ico\MakePlayerIcoDll.bat
if exist "ico\MDPlayerIco.dll" (
    copy /y "ico\MDPlayerIco.dll" "target\release\" >nul
) else (
    echo [WARNING] ico\MDPlayerIco.dll not found. Run ico\MakePlayerIcoDll.bat for file icons.
)

if not exist "target\release\whisper\models" mkdir "target\release\whisper\models"

echo.
echo Build complete: %~dp0target\release\MD_Player.exe
echo Drag a video file onto the exe, or onto the window after launch.
echo To make a distribution folder + zip, run package.bat ^(or package.bat lgpl^).
echo.
echo [Subtitle generation - optional] download the engine, model and ffmpeg in the app:
echo   Settings ^> Subtitle tab ^> component manager (saved under whisper\)
echo.
pause
exit /b 0

:fail
echo.
pause
exit /b 1
