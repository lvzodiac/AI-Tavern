@echo off
cd /d "%~dp0"
python -X utf8 -u train_specialists.py %*
if errorlevel 1 pause
