"""Collect upstream notices omitted from registry archives, pinned to crate commits."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import urllib.parse
import urllib.request
import urllib.error


def inventory(metadata):
    packages = {}
    for file in metadata:
        for package in json.loads(file.read_text(encoding="utf-8-sig"))["packages"]:
            if not package.get("source"):
                continue
            root = Path(package["manifest_path"]).parent
            if any(p.is_file() and notice(p.name) for p in root.iterdir()):
                continue
            vcs = json.loads((root / ".cargo_vcs_info.json").read_text(encoding="utf-8"))
            parsed = urllib.parse.urlparse(package["repository"])
            parts = parsed.path.strip("/").split("/")
            if parsed.hostname != "github.com" or len(parts) < 2:
                raise ValueError("Unsupported upstream for " + package["name"])
            commit = vcs["git"]["sha1"]
            if not re.fullmatch(r"[0-9a-f]{40}", commit):
                raise ValueError("Invalid crate source commit")
            key = package["name"] + "@" + package["version"]
            packages[key] = dict(repository="/".join(parts[:2]).removesuffix(".git"),
                                 commit=commit, path=vcs.get("path_in_vcs", ""))
    return packages


def notice(name):
    return name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"))


def get(url):
    request = urllib.request.Request(url, headers={"User-Agent": "StudyTaskHub-license-collector"})
    with urllib.request.urlopen(request, timeout=30) as reply:
        return reply.read(8 * 1024 * 1024)


def fetch(inventories, output):
    output.mkdir(parents=True, exist_ok=True)
    packages = {}
    for path in inventories:
        packages.update(json.loads(path.read_text(encoding="utf-8")))
    upstream, files, result, missing = {}, {}, {}, []
    for key, package in sorted(packages.items()):
        repo, commit = package["repository"], package["commit"]
        cache = (repo, commit)
        if cache not in upstream:
            found = {}
            parents = [PurePosixPath("."), *reversed(PurePosixPath(package["path"]).parents), PurePosixPath(package["path"])]
            for parent in dict.fromkeys(parents):
                for name in ("LICENSE-MIT", "LICENSE", "LICENSE-APACHE", "LICENSE-MIT.txt", "LICENSE-APACHE.txt", "LICENSE.txt", "LICENSE.md", "LICENCE", "COPYING"):
                    path = str(parent / name)
                    local = output / repo.replace("/", "_") / commit / path
                    try:
                        found[path] = local.read_bytes() if local.is_file() else get(f"https://raw.githubusercontent.com/{repo}/{commit}/{path}")
                        break
                    except urllib.error.HTTPError as error:
                        if error.code != 404:
                            raise
                if found:
                    break
            if found:
                try:
                    found["NOTICE"] = get(f"https://raw.githubusercontent.com/{repo}/{commit}/NOTICE")
                except urllib.error.HTTPError as error:
                    if error.code != 404:
                        raise
            upstream[cache] = found
        candidates = upstream[cache]
        if not candidates:
            missing.append(key)
            continue
        records = []
        for path in sorted(candidates):
            local = repo.replace("/", "_") + "/" + commit + "/" + path
            url = f"https://raw.githubusercontent.com/{repo}/{commit}/{path}"
            target = output / local
            if local not in files:
                data = candidates[path]
                data.decode("utf-8")
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(data)
                files[local] = hashlib.sha256(data).hexdigest()
            records.append(dict(file=local, sha256=files[local], source=url))
        result[key] = records
    (output / "manifest.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(dict(packages=len(result), upstream_files=len(files), missing_pinned_upstream_notice=missing)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    inv = sub.add_parser("inventory")
    inv.add_argument("--metadata", action="append", type=Path, required=True)
    inv.add_argument("--output", type=Path, required=True)
    down = sub.add_parser("fetch")
    down.add_argument("--inventory", action="append", type=Path, required=True)
    down.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "inventory":
        args.output.write_text(json.dumps(inventory(args.metadata), indent=2) + "\n", encoding="utf-8")
    else:
        fetch(args.inventory, args.output)
