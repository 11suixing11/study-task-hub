"""在 Windows 上验收已解压的 Rust 预览包，仅运行包内的桌面程序。"""

import ctypes
import json
import os
import sqlite3
import stat
import subprocess
import sys
import tempfile
import time
from contextlib import closing
from ctypes import wintypes as w
from pathlib import Path


EXE = "StudyTaskHub-Rust.exe"
TITLE = "学习任务中心 · Rust 开发预览"
APP_DIR = "StudyTaskHub-Rust-Preview"
MARKER_KEY = "test:rust-preview-persistence"
WM_CLOSE = 0x0010


class Failure(Exception):
    """仅携带允许输出的固定诊断信息。"""


def require(condition, reason):
    if not condition:
        raise Failure(reason)


def bind(dll, name, result, *args):
    fn = getattr(dll, name)
    fn.restype, fn.argtypes = result, args
    return fn


class Windows:
    def __init__(self):
        kernel = ctypes.WinDLL("kernel32")
        user = ctypes.WinDLL("user32")
        self.drive_type = bind(kernel, "GetDriveTypeW", w.UINT, w.LPCWSTR)
        self.error_mode = bind(kernel, "SetErrorMode", w.UINT, w.UINT)
        system_dir = bind(kernel, "GetSystemWindowsDirectoryW", w.UINT, w.LPWSTR, w.UINT)
        buffer = ctypes.create_unicode_buffer(32768)
        require(0 < system_dir(buffer, len(buffer)) < len(buffer), "无法定位 Windows 系统目录")
        self.system_root = buffer.value
        self.callback = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
        self.enum = bind(user, "EnumWindows", w.BOOL, self.callback, w.LPARAM)
        self.owner = bind(user, "GetWindowThreadProcessId", w.DWORD, w.HWND, ctypes.POINTER(w.DWORD))
        self.visible = bind(user, "IsWindowVisible", w.BOOL, w.HWND)
        self.title = bind(user, "GetWindowTextW", ctypes.c_int, w.HWND, w.LPWSTR, ctypes.c_int)
        self.post = bind(user, "PostMessageW", w.BOOL, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
        self.startup = subprocess.STARTUPINFO(
            dwFlags=subprocess.STARTF_USESHOWWINDOW, wShowWindow=7  # SW_SHOWMINNOACTIVE
        )
        self.flags = subprocess.CREATE_NO_WINDOW

    def is_local(self, path):
        # 排除 UNC、设备路径和映射网络盘。仅允许本机固定盘、移动盘和内存盘。
        if len(path.drive) != 2 or path.drive[1] != ":":
            return False
        return self.drive_type(path.anchor) in (2, 3, 6)

    def matches(self, hwnd, pid):
        owner = w.DWORD()
        if not self.owner(hwnd, ctypes.byref(owner)) or owner.value != pid or not self.visible(hwnd):
            return False
        title = ctypes.create_unicode_buffer(len(TITLE) + 2)
        return self.title(hwnd, title, len(title)) == len(TITLE) and title.value == TITLE

    def find(self, pid):
        handles = []
        collect = self.callback(lambda hwnd, _: handles.append(hwnd) or True)
        require(self.enum(collect, 0), "无法枚举窗口")
        return next((hwnd for hwnd in handles if self.matches(hwnd, pid)), None)


def local_entry(path, folder=False):
    try:
        info = path.lstat()
    except FileNotFoundError:
        return False
    expected = stat.S_ISDIR if folder else stat.S_ISREG
    attributes = getattr(info, "st_file_attributes", 0)
    require(expected(info.st_mode), "路径类型异常")
    require(not (attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT), "路径包含重解析点")
    require(folder or info.st_nlink == 1, "文件有其他硬链接")
    return True


def check_package(directory, win):
    package = Path(os.path.abspath(directory))
    require(win.is_local(package), "需要本地解压目录")
    for parent in (*reversed(package.parents), package):
        require(local_entry(parent, folder=True), "解压目录不存在")
    for name in (EXE, "WebView2Loader.dll", "演示模式.cmd"):
        require(local_entry(package / name), "缺少 " + name)
    return package / EXE


def check_storage(local, demo):
    app = local / APP_DIR
    require(local_entry(local, folder=True), "隔离目录已丢失")
    local_entry(app, folder=True)
    for folder in (local.parent, local, app):
        require(not local_entry(folder / "webview-profile-pta", folder=True), "发现 PTA 登录环境")
        require(not local_entry(folder / "study-profiles", folder=True), "未打开学习助手就创建了学习环境")
        require(not local_entry(folder / "sync-profiles", folder=True), "未启用平台同步就创建了登录环境")
        if demo or folder != app:
            require(not local_entry(folder / "preview.db"), "出现非预期数据库")
    require(not local_entry(local.parent / APP_DIR, folder=True), "数据目录未隔离")
    return app / "preview.db"


def check_database(path, marker, first):
    require(local_entry(path), "未生成预览库")
    for suffix in ("-journal", "-wal", "-shm"):
        local_entry(path.with_name(path.name + suffix))
    # 不允许校验程序创建缺失的库。复启后只读，确保无法补回丢失的哨兵。
    uri = path.as_uri() + ("?mode=rw" if first else "?mode=ro")
    with closing(sqlite3.connect(uri, uri=True)) as db, db:
        require(db.execute("PRAGMA application_id").fetchone() == (0x53544852,), "库标识不是 STHR")
        require(db.execute("PRAGMA user_version").fetchone() == (1,), "库版本不是 1")
        require(db.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "完整性检查失败")
        require(db.execute("PRAGMA foreign_key_check").fetchone() is None, "外键检查失败")
        require(db.execute("SELECT count(*) FROM tasks").fetchone() == (0,), "任务表非空")
        require(db.execute("SELECT count(*) FROM platform_sessions").fetchone() == (0,), "会话表非空")
        if first:
            db.execute("INSERT INTO settings(key,value) VALUES(?,?)", (MARKER_KEY, marker))
        else:
            saved = db.execute("SELECT value FROM settings WHERE key=?", (MARKER_KEY,))
            require(saved.fetchall() == [(marker,)], "复启后哨兵不匹配")
    return {"application_id": "STHR", "user_version": 1, "integrity_check": "ok",
            "foreign_key_check": 0, "tasks": 0, "platform_sessions": 0}


def wait_for_window(child, win):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        require(child.poll() is None, "启动进程提前退出")
        hwnd = win.find(child.pid)
        if hwnd:
            return hwnd
        time.sleep(0.1)
    raise Failure("等待预览窗口超时")


def run_once(exe, local, win, demo):
    # 不复制父进程的环境变量。仅提供系统目录和本次独占的可写目录。
    env = {key: str(local) for key in (
        "LOCALAPPDATA", "APPDATA", "USERPROFILE", "TEMP", "TMP", "ProgramData", "ALLUSERSPROFILE",
    )}
    env.update(SystemRoot=win.system_root, WINDIR=win.system_root)
    args = [str(exe), "--demo"] if demo else [str(exe)]
    previous = win.error_mode(0x8003)  # 子进程继承禁止系统错误对话框的设置
    try:
        child = subprocess.Popen(
            args, executable=str(exe), cwd=str(exe.parent), env=env, shell=False,
            startupinfo=win.startup, creationflags=win.flags, stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
    finally:
        win.error_mode(previous)
    try:
        hwnd = wait_for_window(child, win)
        try:
            time.sleep(0.75)
            check_storage(local, demo)
        finally:
            # 即使存储检查失败也优先正常退出，发送消息前再次确认窗口归属。
            require(child.poll() is None and win.matches(hwnd, child.pid), "预览窗口已失效")
            require(win.post(hwnd, WM_CLOSE, 0, 0), "无法发送 WM_CLOSE")
            require(child.wait(timeout=10) == 0, "预览进程异常退出")
    except subprocess.TimeoutExpired:
        raise Failure("关闭预览窗口超时") from None
    finally:
        if child.poll() is None:
            child.kill()
            child.wait(timeout=5)


def accept(directory, win, report):
    report.update(stage="检查便携包", runs=[])
    exe = check_package(directory, win)
    marker = os.urandom(16).hex()
    with tempfile.TemporaryDirectory(prefix=".sth-preview-", dir=exe.parent) as folder:
        local = Path(folder)
        check_storage(local, True)
        for index, stage in enumerate(("演示启动", "普通首启", "普通复启")):
            report["stage"] = stage
            run_once(exe, local, win, demo=index == 0)
            path = check_storage(local, demo=index == 0)
            result = {"mode": stage, "window": True, "exit_code": 0, "webview_profile": False}
            report["runs"].append(result)
            result["database"] = check_database(path, marker, first=index == 1) if index else None
        report.update(stage="清理临时目录", persistent=True)
    report.update(stage="完成", ok=True)


def main(argv):
    report = {"ok": False, "stage": "检查参数"}
    try:
        if len(argv) == 1 and argv[0].startswith("--directory="):
            argv = argv[0].split("=", 1)
        require(len(argv) == 2 and argv[0] == "--directory" and argv[1],
                "用法为 test-rust-preview.py --directory 已解压的预览包目录")
        report["stage"] = "检查系统"
        require(sys.platform == "win32", "需要 Windows 桌面环境")
        accept(argv[1], Windows(), report)
    except Failure as error:
        report["error"] = str(error)
    except (Exception, KeyboardInterrupt) as error:
        report["error"] = type(error).__name__  # 不输出异常原文、路径或数据库内容
    print(json.dumps(report, ensure_ascii=False))
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main(sys.argv[1:]))
