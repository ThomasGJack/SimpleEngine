#!/usr/bin/env bash
# Fabrique l'installeur Windows dans la CI, sur une machine de GitHub ou sur le PC fixe.
# Usage : scripts/ci-installeur-windows.sh X.Y.Z    (résultat dans dist/)
set -euo pipefail
cd "$(dirname "$0")/.."
version="${1:?version attendue, ex. 0.2.3}"
# Le script écrit dans target/ : un dossier choisi ailleurs sur la machine l'égarerait.
unset CARGO_TARGET_DIR
# PowerShell 7 s'il est là, sinon celui de Windows.
shell=pwsh
command -v pwsh >/dev/null 2>&1 || shell=powershell.exe
"$shell" -NoProfile -ExecutionPolicy Bypass -File scripts/package-installer.ps1 -Version "$version" -Out dist
