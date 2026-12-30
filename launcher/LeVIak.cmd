@echo off
rem Double-click to open LeVIak, in the folder beside this project. To put a new build there:
rem   cargo build --profile quick -p leviak
rem   pwsh scripts\montar-windows.ps1 -Folder ..\LeVIak
start "" "%~dp0..\LeVIak\LeVIak.exe"
