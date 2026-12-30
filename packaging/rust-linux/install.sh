#!/bin/sh
set -eu
root="$(CDPATH= cd -- "$(dirname "$0")" && pwd)"
dest="$HOME/.local/lib/study-task-hub-rust/0.8.0"
if [ -e "$dest" ]; then echo "Version directory already exists: $dest" >&2; exit 1; fi
umask 077
mkdir -p "$HOME/.local/lib/study-task-hub-rust" "$HOME/.local/bin" "$HOME/.local/share/applications"
mkdir "$dest"
cp "$root/study-task-desktop" "$root/study-webview-linux" "$root/study-task-migrate" "$root/icon.png" "$root/README.md" "$root/MIGRATION.md" "$root/OFL.txt" "$root/THIRD_PARTY_NOTICES.txt" "$dest/"
chmod 755 "$dest/study-task-desktop" "$dest/study-webview-linux" "$dest/study-task-migrate"
ln -sfn "$dest/study-task-desktop" "$HOME/.local/bin/study-task-hub-rust"
cat > "$HOME/.local/share/applications/study-task-hub-rust.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=学习任务中心 · Rust
Exec="$dest/study-task-desktop"
Icon=$dest/icon.png
Terminal=false
Categories=Education;Utility;
EOF
echo "Installed 0.8.0. Run: $HOME/.local/bin/study-task-hub-rust"
