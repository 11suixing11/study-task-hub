"""Install and restart an extracted Linux package under an isolated X11 session."""
import argparse
import ctypes as C
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time


class Data(C.Union):
    _fields_ = [("l", C.c_long * 5)]


class Client(C.Structure):
    _fields_ = [("type", C.c_int), ("serial", C.c_ulong), ("send_event", C.c_int),
                ("display", C.c_void_p), ("window", C.c_ulong),
                ("message_type", C.c_ulong), ("format", C.c_int), ("data", Data)]


class Event(C.Union):
    _fields_ = [("client", Client), ("pad", C.c_long * 24)]


class X11:
    def __init__(self):
        self.lib = C.CDLL("libX11.so.6")
        definitions = {
            "XOpenDisplay": (C.c_void_p, [C.c_char_p]),
            "XDefaultRootWindow": (C.c_ulong, [C.c_void_p]),
            "XQueryTree": (C.c_int, [C.c_void_p, C.c_ulong, C.POINTER(C.c_ulong), C.POINTER(C.c_ulong), C.POINTER(C.POINTER(C.c_ulong)), C.POINTER(C.c_uint)]),
            "XFetchName": (C.c_int, [C.c_void_p, C.c_ulong, C.POINTER(C.c_void_p)]),
            "XFree": (C.c_int, [C.c_void_p]),
            "XInternAtom": (C.c_ulong, [C.c_void_p, C.c_char_p, C.c_int]),
            "XSendEvent": (C.c_int, [C.c_void_p, C.c_ulong, C.c_int, C.c_long, C.POINTER(Event)]),
            "XFlush": (C.c_int, [C.c_void_p]),
            "XCloseDisplay": (C.c_int, [C.c_void_p]),
        }
        for name, (restype, args) in definitions.items():
            method = getattr(self.lib, name)
            method.restype, method.argtypes = restype, args
        self.display = self.lib.XOpenDisplay(None)
        if not self.display:
            raise RuntimeError("An isolated X11 display is required")

    def find(self):
        root, parent, count = C.c_ulong(), C.c_ulong(), C.c_uint()
        children = C.POINTER(C.c_ulong)()
        self.lib.XQueryTree(self.display, self.lib.XDefaultRootWindow(self.display), C.byref(root),
                            C.byref(parent), C.byref(children), C.byref(count))
        try:
            for index in range(count.value):
                name = C.c_void_p()
                self.lib.XFetchName(self.display, children[index], C.byref(name))
                try:
                    if name.value and C.string_at(name.value).decode("utf-8", errors="replace").startswith("学习任务中心"):
                        return children[index]
                finally:
                    if name.value:
                        self.lib.XFree(name)
        finally:
            if children:
                self.lib.XFree(children)

    def close(self, window):
        event = Event()
        event.client.type, event.client.send_event = 33, 1
        event.client.display, event.client.window = self.display, window
        event.client.message_type = self.lib.XInternAtom(self.display, b"WM_PROTOCOLS", 0)
        event.client.format = 32
        event.client.data.l[0] = self.lib.XInternAtom(self.display, b"WM_DELETE_WINDOW", 0)
        if not self.lib.XSendEvent(self.display, window, 0, 0, C.byref(event)):
            raise RuntimeError("Could not request a normal close")
        self.lib.XFlush(self.display)


def hashes(root):
    return {p.relative_to(root).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in root.rglob("*") if p.is_file()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--directory", type=Path, required=True)
    options = parser.parse_args()
    package = options.directory.resolve()
    before = hashes(package)
    for line in (package / "SHA256SUMS.txt").read_text().splitlines():
        digest, name = line.split("  ", 1)
        if before[name] != digest:
            raise RuntimeError("Package checksum mismatch")
    report = dict(archive_files_verified=len(before), runs=[])
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="study-linux-installed-") as work:
        home = Path(work)
        runtime = home / "runtime"
        runtime.mkdir(mode=0o700)
        env = dict(os.environ, HOME=str(home), XDG_RUNTIME_DIR=str(runtime),
                   XDG_DATA_HOME=str(home / "data"), LIBGL_ALWAYS_SOFTWARE="1")
        subprocess.run(["sh", str(package / "install.sh")], env=env, check=True, stdout=subprocess.DEVNULL)
        exe = home / ".local/bin/study-task-hub-rust"
        installed = exe.resolve().parent
        for name, digest in hashes(installed).items():
            if before[name] != digest:
                raise RuntimeError("Installed checksum mismatch")
        if not (installed / "study-webview-linux").is_file():
            raise RuntimeError("Missing adjacent helper")
        x11 = X11()
        try:
            data = home / "app-data"
            db = data / "preview.db"
            for index, args in enumerate((["--demo"], ["--data-dir", str(data)], ["--data-dir", str(data)])):
                with tempfile.TemporaryFile() as log:
                    child = subprocess.Popen([str(exe), *args], cwd=installed, env=env, stdout=log, stderr=log)
                    try:
                        deadline, window = time.monotonic() + 30, None
                        while time.monotonic() < deadline and child.poll() is None:
                            window = x11.find()
                            if window:
                                break
                            time.sleep(.15)
                        if not window:
                            log.seek(0)
                            diagnostic = log.read().decode("utf-8", errors="replace")[-3000:]
                            raise RuntimeError("Installed application window did not appear: " + diagnostic)
                        time.sleep(.5)
                        x11.close(window)
                        if child.wait(timeout=15) != 0:
                            raise RuntimeError("Installed application did not exit normally")
                    finally:
                        if child.poll() is None:
                            child.kill()
                            child.wait()
                if index == 0:
                    if db.exists():
                        raise RuntimeError("Demo wrote a database")
                else:
                    with sqlite3.connect(db) as connection:
                        if connection.execute("PRAGMA integrity_check").fetchone()[0] != "ok":
                            raise RuntimeError("Invalid database")
                        if index == 1:
                            connection.execute("CREATE TABLE package_marker(value TEXT)")
                            connection.execute("INSERT INTO package_marker VALUES ('synthetic')")
                        elif connection.execute("SELECT value FROM package_marker").fetchone() != ("synthetic",):
                            raise RuntimeError("Restart did not preserve the database")
                    if (data / "protection.key").stat().st_mode & 0o777 != 0o600:
                        raise RuntimeError("Unsafe key permissions")
                report["runs"].append(dict(mode=args[0], window=True, exit_code=0))
        finally:
            x11.lib.XCloseDisplay(x11.display)
    if hashes(package) != before:
        raise RuntimeError("Package changed after execution")
    report.update(ok=True, installed=True, persistent=True, payload_unchanged=True)
    print(json.dumps(report))


if __name__ == "__main__":
    main()
