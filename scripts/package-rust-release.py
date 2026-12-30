"""Assemble explicit Rust build outputs, hash every file, and read back archives."""
import argparse
import gzip
import hashlib
import io
import json
from pathlib import Path
import shutil
import tarfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VERSION = "0.8.0"
DOCS = ROOT / "docs/releases/rust-0.8.0"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def records(folder):
    return [{"name": p.relative_to(folder).as_posix(), "bytes": p.stat().st_size,
             "sha256": digest(p.read_bytes())} for p in sorted(folder.rglob("*")) if p.is_file()]


def archive(folder, output, linux=False):
    expected = {r["name"]: r["sha256"] for r in records(folder)}
    if linux:
        with output.open("xb") as stream, gzip.GzipFile(fileobj=stream, mode="wb", mtime=0, filename="") as compressed:
            with tarfile.open(fileobj=compressed, mode="w") as result:
                for name in expected:
                    data = (folder / name).read_bytes()
                    info = tarfile.TarInfo(folder.name + "/" + name)
                    info.size = len(data)
                    info.mode = 0o755 if name in {"study-task-desktop", "study-webview-linux", "study-task-migrate", "install.sh"} else 0o644
                    result.addfile(info, io.BytesIO(data))
        with tarfile.open(output, "r:gz") as result:
            actual = {p.name.split("/", 1)[1]: digest(result.extractfile(p).read()) for p in result.getmembers()}
    else:
        with zipfile.ZipFile(output, "x", compression=zipfile.ZIP_DEFLATED) as result:
            for name in expected:
                info = zipfile.ZipInfo(name, (2000, 1, 1, 0, 0, 0))
                result.writestr(info, (folder / name).read_bytes(), zipfile.ZIP_DEFLATED)
        with zipfile.ZipFile(output) as result:
            actual = {name: digest(result.read(name)) for name in result.namelist()}
    if actual != expected:
        raise RuntimeError("Archive read-back differs from the payload")
    return {"name": output.name, "bytes": output.stat().st_size, "sha256": digest(output.read_bytes())}


def package(options):
    output = options.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    bundles = {}
    for platform, build, files in [
        ("windows-x64", options.windows_build, {"StudyTaskHub-Rust.exe": "study-task-desktop.exe", "study-task-migrate.exe": "study-task-migrate.exe", "WebView2Loader.dll": "WebView2Loader.dll"}),
        ("linux-x64", options.linux_build, {name: name for name in ["study-task-desktop", "study-webview-linux", "study-task-migrate"]}),
        ("android", None, {"StudyTaskHub-Rust.apk": options.android_apk}),
    ]:
        folder = output / platform
        folder.mkdir()
        for target, source in files.items():
            source = build / source if build else Path(source)
            if source.is_symlink() or not source.is_file():
                raise ValueError("Build artifact is missing or linked: " + str(source))
            shutil.copyfile(source, folder / target)
        for source in [DOCS / "README.md", DOCS / "MIGRATION.md", options.notices,
                       ROOT / "rust/crates/desktop/assets/fonts/OFL.txt"]:
            shutil.copyfile(source, folder / source.name)
        if platform == "windows-x64":
            (folder / "演示模式.cmd").write_bytes(b'@echo off\r\ncd /d "%~dp0"\r\nstart "" "%~dp0StudyTaskHub-Rust.exe" --demo\r\n')
        if platform == "linux-x64":
            shutil.copyfile(ROOT / "packaging/rust-linux/install.sh", folder / "install.sh")
            shutil.copyfile(ROOT / "rust/crates/desktop/assets/icon.png", folder / "icon.png")
            for name in files.keys() | {"install.sh"}:
                (folder / name).chmod(0o755)
        payload = records(folder)
        (folder / "SHA256SUMS.txt").write_text("".join(r["sha256"] + "  " + r["name"] + "\n" for r in payload), encoding="utf-8", newline="\n")
        payload = records(folder)
        suffix = ".tar.gz" if platform == "linux-x64" else ".zip"
        packed = archive(folder, output / ("StudyTaskHub-Rust-" + VERSION + "-" + platform + suffix), platform == "linux-x64")
        bundles[platform] = {"files": payload, "archive": packed}
    manifest = {"version": VERSION, "bundles": bundles}
    (output / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"version": VERSION, "output": str(output), "archives_verified": len(bundles)}, ensure_ascii=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ["windows-build", "linux-build", "android-apk", "notices", "output"]:
        parser.add_argument("--" + flag, required=True, type=Path)
    package(parser.parse_args())
