"""Collect the actual resolved registry packages' shipped license texts."""
import argparse
import hashlib
import json
from pathlib import Path


def collect(metadata_files, output, supplements=None):
    overrides = json.loads((supplements / "manifest.json").read_text(encoding="utf-8")) if supplements else {}
    packages = {}
    for path in metadata_files:
        for package in json.loads(path.read_text(encoding="utf-8-sig"))["packages"]:
            if package.get("source"):
                packages[(package["name"], package["version"])] = package
    sections = ["Study Task Hub Rust 0.8.0 — third-party notices", "Includes resolved build/test dependencies; some are not linked on every platform."]
    missing = []
    for key, package in sorted(packages.items()):
        root = Path(package["manifest_path"]).parent
        candidates = {p for p in root.iterdir() if p.is_file() and p.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"))}
        if package.get("license_file"):
            candidates.add(root / package["license_file"])
        if package["name"] == "epaint_default_fonts":
            candidates.update((root / "fonts").glob("*.txt"))
        if package["name"] == "openssl-src":
            candidates.update((root / "openssl").glob("LICENSE*"))
        sections.extend(["=" * 72, key[0] + " " + key[1], "Declared license: " + str(package.get("license"))])
        extra = overrides.get("@".join(key), [])
        if not candidates and not extra:
            missing.append(list(key))
        for record in extra:
            data = (supplements / record["file"]).read_bytes()
            if hashlib.sha256(data).hexdigest() != record["sha256"]:
                raise ValueError("Supplemental notice checksum mismatch")
            sections.extend(["--- " + record["source"] + " ---", data.decode("utf-8")])
        for file in sorted(candidates):
            if file.is_file():
                sections.extend(["--- " + file.name + " ---", file.read_text(encoding="utf-8", errors="replace")])
    output.write_text(chr(10).join(sections) + chr(10), encoding="utf-8")
    print(json.dumps({"resolved_packages": len(packages), "missing_top_level_license_text": missing}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--metadata", action="append", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--supplements", type=Path)
    options = parser.parse_args()
    collect(options.metadata, options.output, options.supplements)
