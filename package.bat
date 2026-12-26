@echo off
setlocal
cd /d "%~dp0"

rem ---------------------------------------------------------------
rem  MD_Player distribution packager
rem
rem    package.bat          GPL build of libmpv-2.dll (default: includes GPL text)
rem    package.bat lgpl     LGPL build of libmpv-2.dll (no GPL text)
rem
rem  Run build.bat first. Output: dist\MD_Player_v<version>\ and .zip
rem  Optional: put ffmpeg.exe, whisper-cli.exe (+DLLs), whisper\ in an
rem  "extras" folder and they will be copied into the package.
rem ---------------------------------------------------------------

set "MODE=%~1"
if "%MODE%"=="" set "MODE=gpl"
if /i not "%MODE%"=="gpl" if /i not "%MODE%"=="lgpl" (
    echo [ERROR] Unknown option "%MODE%". Use: package.bat [gpl^|lgpl]
    goto :fail
)

echo ==== MD_Player package ^(%MODE%^) ====

if not exist "target\release\MD_Player.exe" (
    echo [ERROR] target\release\MD_Player.exe not found. Run build.bat first.
    goto :fail
)
if not exist "target\release\libmpv-2.dll" (
    echo [ERROR] target\release\libmpv-2.dll not found. Run build.bat first.
    goto :fail
)

set "VER="
for /f "tokens=3 delims= " %%a in ('findstr /b /c:"version = " Cargo.toml') do if not defined VER set "VER=%%~a"
if "%VER%"=="" (
    echo [ERROR] Could not read the version from Cargo.toml.
    goto :fail
)

set "NAME=MD_Player_v%VER%"
set "OUT=dist\%NAME%"

if exist "%OUT%" rmdir /s /q "%OUT%"
if exist "dist\%NAME%.zip" del /q "dist\%NAME%.zip"
mkdir "%OUT%" "%OUT%\licenses" "%OUT%\whisper\models" "%OUT%\source"
if errorlevel 1 (
    echo [ERROR] Could not create %OUT%
    goto :fail
)

echo [1/5] Program files
copy /y "target\release\MD_Player.exe" "%OUT%\" >nul || goto :fail
copy /y "target\release\libmpv-2.dll" "%OUT%\" >nul || goto :fail
if exist "target\release\vulkan-1.dll" (
    copy /y "target\release\vulkan-1.dll" "%OUT%\" >nul || goto :fail
) else (
    echo [WARNING] vulkan-1.dll not found. The package will not run without a graphics driver.
)

echo [2/5] Licenses
copy /y "licenses\README_LICENSES.txt" "%OUT%\licenses\" >nul || goto :fail
copy /y "licenses\LGPL-2.1.txt" "%OUT%\licenses\" >nul || goto :fail
copy /y "licenses\whisper.cpp-MIT.txt" "%OUT%\licenses\" >nul || goto :fail
copy /y "licenses\CrispASR-MIT.txt" "%OUT%\licenses\" >nul || goto :fail
copy /y "licenses\Vulkan-Loader-LICENSE.txt" "%OUT%\licenses\" >nul || goto :fail
copy /y "licenses\VulkanRT-License.txt" "%OUT%\licenses\" >nul || goto :fail
if /i "%MODE%"=="gpl" copy /y "licenses\GPL-3.0.txt" "%OUT%\licenses\" >nul

echo [3/5] Source archive
set "LIST='src','assets','.cargo','Cargo.toml','build.rs','build.bat','package.bat'"
if exist "Cargo.lock" set "LIST=%LIST%,'Cargo.lock'"
powershell -NoProfile -ExecutionPolicy Bypass -Command "Compress-Archive -Path %LIST% -DestinationPath '%OUT%\source\MD_Player_source_%VER%.zip' -Force"
if errorlevel 1 (
    echo [ERROR] Failed to create the source archive.
    goto :fail
)

echo [4/5] Extras (optional)
if exist "extras" (
    xcopy /e /i /y "extras\*" "%OUT%\" >nul
    echo        copied the contents of extras\
) else (
    echo        no extras folder, skipped
)

echo [5/5] Zip
powershell -NoProfile -ExecutionPolicy Bypass -Command "Compress-Archive -Path '%OUT%' -DestinationPath 'dist\%NAME%.zip' -Force"
if errorlevel 1 (
    echo [ERROR] Failed to create the zip.
    goto :fail
)

echo.
echo Package folder: %~dp0%OUT%
echo Package zip   : %~dp0dist\%NAME%.zip
echo.
echo BEFORE SHARING: open %OUT%\licenses\README_LICENSES.txt and
echo check that the component versions (libmpv, vulkan) are up to date.
echo Then test on a clean PC using the checklist txt in the project folder.
echo.
pause
exit /b 0

:fail
echo.
pause
exit /b 1
