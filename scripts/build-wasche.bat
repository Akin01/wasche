@echo off
setlocal
REM One-click builder for Wasche (dashboard + Rust -> single binary).
REM Mirrors the style of Operon\scripts\dev\run-desktop.bat.
REM
REM Usage:
REM   scripts\build-wasche.bat                 (interactive: choose Debug or Release)
REM   scripts\build-wasche.bat debug [--run]   (build target\debug\wasche.exe)
REM   scripts\build-wasche.bat release [--run] (build target\release\wasche.exe)

for %%I in ("%~dp0..") do set "REPO_ROOT=%%~fI"
set "DASHBOARD_DIR=%REPO_ROOT%\dashboard"
set "MODE="
set "RUN_AFTER=0"
set "INTERACTIVE=0"

:parse_args
if "%~1"=="" goto args_done
if /i "%~1"=="debug" (
    set "MODE=debug"
) else if /i "%~1"=="--debug" (
    set "MODE=debug"
) else if /i "%~1"=="release" (
    set "MODE=release"
) else if /i "%~1"=="--release" (
    set "MODE=release"
) else if /i "%~1"=="--run" (
    set "RUN_AFTER=1"
) else if /i "%~1"=="--help" (
    goto show_help
) else if /i "%~1"=="-h" (
    goto show_help
) else (
    echo [build-wasche.bat] Unknown argument: %~1
    goto show_help_err
)
shift
goto parse_args

:args_done
if not "%MODE%"=="" goto check_tools

set "INTERACTIVE=1"
echo.
echo ==========================================
echo   Wasche Single-Binary Builder
echo ==========================================
echo   [1] Debug   (faster compile -^> target\debug\wasche.exe)
echo   [2] Release (optimized      -^> target\release\wasche.exe)
echo.
set "CHOICE="
set /p "CHOICE=Choose build mode (1 or 2) [default: 2]: "
if "%CHOICE%"=="1" set "MODE=debug"
if /i "%CHOICE%"=="debug" set "MODE=debug"
if "%CHOICE%"=="" set "MODE=release"
if "%CHOICE%"=="2" set "MODE=release"
if /i "%CHOICE%"=="release" set "MODE=release"
if "%MODE%"=="" (
    echo [build-wasche.bat] Invalid choice: %CHOICE%
    set "ERR=1"
    goto fail
)

:check_tools
where node >nul 2>&1
if errorlevel 1 (
    echo [build-wasche.bat] Error: Node.js is not installed or not in PATH.
    set "ERR=1"
    goto fail
)

where cargo >nul 2>&1
if errorlevel 1 (
    echo [build-wasche.bat] Error: Cargo ^(Rust^) is not installed or not in PATH.
    set "ERR=1"
    goto fail
)

set "PKG_MGR="
where pnpm >nul 2>&1
if not errorlevel 1 (
    set "PKG_MGR=pnpm"
) else (
    where npm >nul 2>&1
    if not errorlevel 1 (
        set "PKG_MGR=npm"
    )
)
if "%PKG_MGR%"=="" (
    echo [build-wasche.bat] Error: Neither pnpm nor npm was found in PATH.
    set "ERR=1"
    goto fail
)

echo.
echo [build-wasche.bat] Mode: %MODE%
echo [build-wasche.bat] Package manager: %PKG_MGR%
echo [build-wasche.bat] Step 1/2: Building dashboard into dashboard\dist ...

pushd "%DASHBOARD_DIR%"
set "ERR=%errorlevel%"
if not "%ERR%"=="0" (
    echo [build-wasche.bat] Error: Could not enter "%DASHBOARD_DIR%".
    goto fail
)

if exist "node_modules" goto build_dashboard

echo [build-wasche.bat] Installing dashboard dependencies...
if "%PKG_MGR%"=="pnpm" (
    call pnpm install --frozen-lockfile
) else (
    REM Wasche uses SolidJS 2.0 while lucide-solid declares peer solid-js@^1.4.7.
    REM pnpm allows this via pnpm-lock.yaml; npm needs --legacy-peer-deps to match.
    echo [build-wasche.bat] Note: Using npm --legacy-peer-deps ^(install pnpm for exact pnpm-lock.yaml versions^).
    call npm install --legacy-peer-deps
)
set "ERR=%errorlevel%"
if not "%ERR%"=="0" (
    popd
    echo [build-wasche.bat] Error: Dashboard dependency install failed.
    goto fail
)

:build_dashboard
if "%PKG_MGR%"=="pnpm" (
    call pnpm run build
) else (
    call npm run build
)
set "ERR=%errorlevel%"
if not "%ERR%"=="0" (
    popd
    echo [build-wasche.bat] Error: Dashboard build failed.
    goto fail
)
popd

if not exist "%DASHBOARD_DIR%\dist\index.html" (
    echo [build-wasche.bat] Error: Expected "%DASHBOARD_DIR%\dist\index.html" after dashboard build.
    set "ERR=1"
    goto fail
)

echo.
echo [build-wasche.bat] Step 2/2: Compiling Rust single binary (embeds dashboard\dist)...
pushd "%REPO_ROOT%"
set "ERR=%errorlevel%"
if not "%ERR%"=="0" (
    echo [build-wasche.bat] Error: Could not enter "%REPO_ROOT%".
    goto fail
)

if "%MODE%"=="release" (
    set "BIN_PATH=%REPO_ROOT%\target\release\wasche.exe"
    cargo build --release --bin wasche
) else (
    set "BIN_PATH=%REPO_ROOT%\target\debug\wasche.exe"
    cargo build --bin wasche
)
set "ERR=%errorlevel%"
if not "%ERR%"=="0" (
    popd
    echo [build-wasche.bat] Error: Cargo build failed.
    goto fail
)
popd

if not exist "%BIN_PATH%" (
    echo [build-wasche.bat] Error: Expected binary was not found at "%BIN_PATH%".
    set "ERR=1"
    goto fail
)

echo.
echo [build-wasche.bat] Success! Single binary ready:
echo   %BIN_PATH%
for %%F in ("%BIN_PATH%") do echo   Size: %%~zF bytes

if "%RUN_AFTER%"=="1" goto launch
if not "%INTERACTIVE%"=="1" exit /b 0

echo.
set "LAUNCH_NOW="
set /p "LAUNCH_NOW=Launch wasche.exe now? (y/N): "
if /i "%LAUNCH_NOW%"=="y" goto launch
if /i "%LAUNCH_NOW%"=="yes" goto launch
echo.
pause
exit /b 0

:launch
echo.
echo [build-wasche.bat] Launching "%BIN_PATH%" ...
"%BIN_PATH%"
exit /b %errorlevel%

:show_help
echo Usage: scripts\build-wasche.bat [debug^|release] [--run]
exit /b 0

:show_help_err
echo Usage: scripts\build-wasche.bat [debug^|release] [--run]
set "ERR=1"
goto fail

:fail
echo.
echo [build-wasche.bat] Exited with error code %ERR%.
pause
exit /b %ERR%
