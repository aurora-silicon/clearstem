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
printf '%s\n' \
  'hl.env("UNRELATED", "keep")' \
  'hl.env("QML_DISABLE_DISTANCEFIELD", "1")' > "$lua"
touch "$HOME/.config/hypr/clearstem.conf"
configs=("$HOME/.config/environment.d/10-clearstem.conf"
         "$HOME/.config/plasma-workspace/env/10-clearstem.sh"
         "$lua" "$HOME/.config/hypr/clearstem.conf")
qt_active='QT_SCALE_FACTOR_ROUNDING_POLICY'
qt_legacy='QML_DISABLE_DISTANCEFIELD'

bash "$cli" preset coretext
for config in "${configs[@]}"; do
    test "$(grep -Ec "$qt_active" "$config")" -eq 1
    if grep -nE "$qt_legacy" "$config"; then exit 1; fi
done
grep -Fxq -- '--user unset-environment QML_DISABLE_DISTANCEFIELD' "$HOME/systemctl.log"
grep -q '^--user set-environment .*QT_SCALE_FACTOR_ROUNDING_POLICY=PassThrough' "$HOME/systemctl.log"
if grep '^--user set-environment' "$HOME/systemctl.log" | grep -E "$qt_legacy"; then exit 1; fi

rm "$HOME/systemctl.log"
bash "$cli" preset stock
bash "$cli" preset stock
if grep -nE "$qt_active|$qt_legacy" "${configs[@]}"; then exit 1; fi
grep -Fxq 'hl.env("UNRELATED", "keep")' "$lua"
grep -Fxq -- '--user unset-environment QML_DISABLE_DISTANCEFIELD QT_SCALE_FACTOR_ROUNDING_POLICY' "$HOME/systemctl.log"
if grep '^--user set-environment' "$HOME/systemctl.log" | grep -E "$qt_active|$qt_legacy"; then exit 1; fi

printf '%s\n' \
  'hl.env("QT_SCALE_FACTOR_ROUNDING_POLICY", "Round")' \
  'hl.env("QML_DISABLE_DISTANCEFIELD", "0")' >> "$lua"
bash "$cli" preset stock
grep -Fxq 'hl.env("QT_SCALE_FACTOR_ROUNDING_POLICY", "Round")' "$lua"
grep -Fxq 'hl.env("QML_DISABLE_DISTANCEFIELD", "0")' "$lua"
