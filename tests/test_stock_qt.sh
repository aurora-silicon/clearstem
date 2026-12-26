#!/usr/bin/env bash
set -euo pipefail

cli="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/bin/clearstem"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export HOME="$work/home" PATH="$work/bin:$PATH" XDG_CURRENT_DESKTOP=KDE
mkdir -p "$HOME/.config/hypr" "$work/bin"
cat > "$work/bin/systemctl" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "$HOME/systemctl.log"
EOF
printf '#!/bin/sh\nexit 0\n' > "$work/bin/hyprctl"
chmod +x "$work/bin/"*
lua="$HOME/.config/hypr/hyprland.lua"
printf '%s\n' 'hl.env("UNRELATED", "keep")' > "$lua"
touch "$HOME/.config/hypr/clearstem.conf"
configs=("$HOME/.config/environment.d/10-clearstem.conf"
         "$HOME/.config/plasma-workspace/env/10-clearstem.sh"
         "$lua" "$HOME/.config/hypr/clearstem.conf")
qt='QML_DISABLE_DISTANCEFIELD|QT_SCALE_FACTOR_ROUNDING_POLICY'

bash "$cli" preset coretext
for config in "${configs[@]}"; do
    test "$(grep -Ec "$qt" "$config")" -eq 2
done
grep -q '^--user set-environment .*QML_DISABLE_DISTANCEFIELD=1 .*QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough' "$HOME/systemctl.log"

rm "$HOME/systemctl.log"
bash "$cli" preset stock
bash "$cli" preset stock
if grep -nE "$qt" "${configs[@]}"; then exit 1; fi
grep -Fxq 'hl.env("UNRELATED", "keep")' "$lua"
grep -Fxq -- '--user unset-environment QML_DISABLE_DISTANCEFIELD QT_SCALE_FACTOR_ROUNDING_POLICY' "$HOME/systemctl.log"
if grep '^--user set-environment' "$HOME/systemctl.log" | grep -E "$qt"; then exit 1; fi

printf '%s\n' 'hl.env("QT_SCALE_FACTOR_ROUNDING_POLICY", "Round")' >> "$lua"
bash "$cli" preset stock
grep -Fxq 'hl.env("QT_SCALE_FACTOR_ROUNDING_POLICY", "Round")' "$lua"
