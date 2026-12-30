#!/usr/bin/env python3
"""Build the isolated Study Task Hub test APK with the SDK and NDK, without Gradle."""
import argparse
import hashlib
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "packaging/rust-android"
RUST = ROOT / "rust"
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", "/tmp/study-target-android")).resolve()
TOOLS = TARGET / "apk"
ABIS = {"x86_64": "x86_64-linux-android", "arm64-v8a": "aarch64-linux-android"}
WEBKIT = "https://dl.google.com/dl/android/maven2/androidx/webkit/webkit/1.12.1/webkit-1.12.1.aar"
WEBKIT_SHA = "18a0a51ad129e0c8563f031d46c8a7e61169f56ae84e562a0d75686941262111"
ANNOTATIONS = "https://dl.google.com/dl/android/maven2/androidx/annotation/annotation/1.3.0/annotation-1.3.0.jar"
ANNOTATIONS_SHA = "97dc45afefe3a1e421da42b8b6e9f90491477c45fc6178203e3a5e8a05ee8553"
LIB = "libstudy_task_android.so"
WIN = sys.platform == "win32"


def run(*args, **opts):
    subprocess.run([str(arg) for arg in args], check=True, **opts)


def artifact(url, checksum):
    path = TOOLS / url.rsplit("/", 1)[-1]
    if not path.exists():
        with urllib.request.urlopen(url, timeout=60) as source:
            data = source.read(8 * 1024 * 1024)
        if hashlib.sha256(data).hexdigest() != checksum:
            raise SystemExit(f"AndroidX checksum mismatch: {path.name}")
        path.write_bytes(data)
    if hashlib.sha256(path.read_bytes()).hexdigest() != checksum:
        raise SystemExit(f"Cached AndroidX checksum mismatch: {path.name}")
    return path


def webkit(work):
    aar = artifact(WEBKIT, WEBKIT_SHA)
    jar = work / "webkit.jar"
    with zipfile.ZipFile(aar) as archive:
        jar.write_bytes(archive.read("classes.jar"))
    return jar


def libraries(work, ndk, abis, release, skip_native=False):
    host = {"Linux": "linux", "Windows": "windows", "Darwin": "darwin"}[platform.system()]
    llvm = ndk / "toolchains/llvm/prebuilt" / (host + "-x86_64") / "bin"
    if not llvm.is_dir():
        raise SystemExit("Set ANDROID_NDK_HOME to the extracted NDK r28c directory")
    env = dict(os.environ, ANDROID_NDK_ROOT=str(ndk), ANDROID_NDK_HOME=str(ndk),
               PATH=str(llvm) + os.pathsep + os.environ["PATH"], CARGO_BUILD_JOBS="1",
               CARGO_TARGET_DIR=str(TARGET), CARGO_PROFILE_DEV_DEBUG="0")
    libs = {}
    for abi in abis:
        triple = ABIS[abi]
        name = triple.replace("-", "_")
        cc = triple + "28-clang" + (".cmd" if WIN else "")
        env["CC_" + name] = cc
        env["AR_" + name] = "llvm-ar"
        env["CARGO_TARGET_" + name.upper() + "_LINKER"] = cc
        if not skip_native:
            run("cargo", "build", "-j1", "--locked", "-p", "study-task-android", "--target", triple,
                *(["--release"] if release else []), cwd=RUST, env=env)
        built = TARGET / triple / ("release" if release else "debug") / LIB
        dest = work / abi / LIB
        dest.parent.mkdir()
        run(llvm / "llvm-strip", "--strip-unneeded", "-o", dest, built)
        symbols = subprocess.check_output([llvm / "llvm-readelf", "--dyn-syms", "--wide", dest], text=True)
        required = ["ANativeActivity_onCreate", "android_main"] + [
            "Java_io_github_studytaskhub_rust_HubActivity_" + method
            for method in ("closed", "current", "deliver", "lifecycle", "permitted")]
        if any(" " + symbol + "\n" not in symbols for symbol in required):
            raise SystemExit(f"Missing Android entry point in {abi}")
        segments = subprocess.check_output([llvm / "llvm-readelf", "-l", "--wide", dest], text=True)
        alignments = [int(line.split()[-1], 0) for line in segments.splitlines()
                      if line.lstrip().startswith("LOAD ")]
        if not alignments or min(alignments) < 16384:
            raise SystemExit(f"Need 16 KiB ELF alignment in {abi}")
        libs["lib/" + abi + "/" + LIB] = dest
    return libs


def assemble(work, bt, android, libs):
    res = work / "res"
    shutil.copytree(PACKAGE / "res", res)
    (res / "drawable-nodpi").mkdir()
    shutil.copyfile(RUST / "crates/desktop/assets/icon.png", res / "drawable-nodpi/icon.png")
    run(bt / "aapt2", "compile", "--dir", res, "-o", work / "resources.zip")
    run(bt / "aapt2", "link", "-I", android, "--manifest", PACKAGE / "AndroidManifest.xml",
        "-o", work / "base.apk", work / "resources.zip")
    jar = webkit(work)
    classes = work / "classes"
    classes.mkdir()
    annotations = artifact(ANNOTATIONS, ANNOTATIONS_SHA)
    classpath = os.pathsep.join(map(str, [android, jar, annotations]))
    run("javac", "--release", "17", "-encoding", "UTF-8", "-classpath", classpath,
        "-d", classes, *sorted((PACKAGE / "java").glob("*.java")))
    run("java", "-cp", bt / "lib/d8.jar", "com.android.tools.r8.D8", "--min-api", "28",
        "--lib", android, "--output", work, jar, *sorted(classes.rglob("*.class")))
    # Normalize timestamps and ordering before alignment and signing.
    with zipfile.ZipFile(work / "base.apk") as base, zipfile.ZipFile(work / "raw.apk", "w") as out:
        for entry in sorted(base.namelist()):
            out.writestr(zipfile.ZipInfo(entry), base.read(entry), base.getinfo(entry).compress_type)
        out.writestr(zipfile.ZipInfo("classes.dex"), (work / "classes.dex").read_bytes(), zipfile.ZIP_DEFLATED)
        for path, lib in sorted(libs.items()):
            out.writestr(zipfile.ZipInfo(path), lib.read_bytes(), zipfile.ZIP_STORED)
    run(bt / "zipalign", "-P", "16", "-f", "4", work / "raw.apk", work / "aligned.apk")


def sign(work, bt, apk):
    # Build-only identity scoped to this target directory. Never read the
    # user's Android home, release keys, or private signing configuration.
    key = TOOLS / "local-test.p12"
    env = dict(os.environ, HUB_TEST_PASSWORD="android")
    if not key.exists():
        run("keytool", "-genkeypair", "-keystore", key, "-storetype", "PKCS12",
            "-storepass:env", "HUB_TEST_PASSWORD", "-keyalg", "RSA", "-keysize", "2048",
            "-alias", "test", "-validity", "3650", "-dname", "CN=Study Task Hub Local Test", env=env)
    signer = ["java", "-jar", bt / "lib/apksigner.jar"]
    signed = work / "signed.apk"
    run(*signer, "sign", "--ks", key, "--ks-pass", "env:HUB_TEST_PASSWORD",
        "--v4-signing-enabled", "false", "--out", signed, work / "aligned.apk", env=env)
    run(*signer, "verify", "--verbose", signed)
    run(bt / "zipalign", "-c", "-P", "16", "4", signed)
    signed.replace(apk)
    print("APK", apk, "SHA256", hashlib.sha256(apk.read_bytes()).hexdigest())


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--abi", action="append", choices=list(ABIS), help="default builds both ABIs")
    args.add_argument("--release", action="store_true", help="optimized Rust, still local test signing")
    args.add_argument("--skip-native", action="store_true", help="repackage existing native outputs for Java-only checks")
    opt = args.parse_args()
    if sys.version_info < (3, 9):
        raise SystemExit("Python 3.9+ required")
    sdk = Path(os.getenv("ANDROID_SDK_ROOT") or os.getenv("ANDROID_HOME", "."))
    bt = Path(os.getenv("ANDROID_BUILD_TOOLS", sdk / "build-tools/35.0.0")).resolve()
    android = Path(os.getenv("ANDROID_JAR", sdk / "platforms/android-35/android.jar")).resolve()
    ndk = Path(os.getenv("ANDROID_NDK_HOME") or os.getenv("ANDROID_NDK_ROOT", sdk / "ndk/28.2.13676358")).resolve()
    if not android.is_file() or not bt.is_dir():
        raise SystemExit("Set ANDROID_SDK_ROOT or both ANDROID_JAR and ANDROID_BUILD_TOOLS (API 35)")
    abis = list(dict.fromkeys(opt.abi or ABIS))
    TOOLS.mkdir(parents=True, exist_ok=True)
    flavor = "universal" if len(abis) == 2 else abis[0]
    apk = TOOLS / ("study-task-rust-" + flavor + ("-optimized" if opt.release else "") + ".apk")
    with tempfile.TemporaryDirectory(dir=TOOLS) as tmp:
        work = Path(tmp)
        libs = libraries(work, ndk, abis, opt.release, opt.skip_native)
        assemble(work, bt, android, libs)
        sign(work, bt, apk)


if __name__ == "__main__":
    main()
