#!/bin/bash
# Every change ends in a commit and a GitHub release with the built apps. Raise the version in windows/Cargo.toml, android/AndroidManifest.xml and index.html (the website) and commit first.
#   release.sh build            where the compilers are: tests and builds everything into dist/release, and the packages for the two stores into dist/store
#   release.sh publish NOTES.md where gh is logged in: puts those files on GitHub as v<version>
set -euo pipefail
cd "$(dirname "$0")"
D=dist/release
V=$(sed -n 's/^version = "\(.*\)"/\1/p' windows/Cargo.toml | head -1); V=${V%.0}
grep -q "android:versionName=\"$V\"" android/AndroidManifest.xml || { echo "the two apps have different versions"; exit 1; }
[ "$(grep -o 'v[0-9.]*/fernsay-[0-9.]*[0-9]' index.html | sort -u)" = "v$V/fernsay-$V" ] && grep -q "Download Fernsay $V<" index.html || { echo "index.html offers another version"; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "commit first"; exit 1; }
HEAD=$(git rev-parse HEAD)
case ${1:-} in
build)
  mkdir -p "$D" dist/store; rm -f "$D"/* dist/store/*
  bash android/build.sh > "$D/android.log" 2>&1 & A=$!
  bash windows/build.sh > "$D/windows.log" 2>&1 & W=$!
  (cd server && python3 -m unittest test_gateway) > "$D/gateway.log" 2>&1 & G=$!
  for p in $A $W $G; do wait "$p" || { tail -20 "$D"/*.log; exit 1; }; done
  cp dist/fernsay.apk "$D/fernsay-$V.apk"; cp dist/fernsay.aab "dist/store/fernsay-$V.aab"
  for w in arm64 x64; do
    cp README.md LICENSE THIRD_PARTY.md PRIVACY.md "dist/$w/"
    python3 -c 'import shutil, sys; shutil.make_archive(sys.argv[1], "zip", sys.argv[2])' "$D/fernsay-$V-windows-$w" "dist/$w"
  done
  python3 windows/msix.py
  (cd "$D" && sha256sum fernsay-* > SHA256SUMS && cat SHA256SUMS)
  echo "$HEAD" > "$D/commit" ;;
publish)
  [ "$(cat "$D/commit")" = "$HEAD" ] || { echo "build this commit first"; exit 1; }
  (cd "$D" && sha256sum -c --quiet SHA256SUMS)
  git push -q
  gh release create "v$V" "$D"/fernsay-* "$D/SHA256SUMS" --target "$HEAD" --title "Fernsay $V" --notes-file "$2" ;;
*) sed -n 2,4p "$0"; exit 1 ;;
esac
