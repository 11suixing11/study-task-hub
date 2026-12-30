@echo off
"%~dp0..\.tools\zig\ziglang\zig.exe" cc %* -target x86_64-windows-gnu
