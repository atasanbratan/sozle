#!/bin/sh
# linux.sh x64|arm64: packs the folder sozle/ (program, installer, menu entry, icon) for every kind of Linux into out/.
# Needs nfpm: go install github.com/goreleaser/nfpm/v2/cmd/nfpm@v2.49.2
set -e
cd "$(dirname "$0")/.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
GLIBC=$(grep -aoE 'GLIBC_2\.[0-9]+' sozle/sozle | sort -uV | tail -n 1 | cut -d_ -f2) # the oldest system it runs on
case $1 in
    x64) ARCH=amd64 kinds="deb rpm archlinux" ;;
    arm64) ARCH=arm64 kinds="deb rpm" ;; # Arch itself is for x64 only
    *) echo "linux.sh x64|arm64"; exit 1 ;;
esac
export VERSION GLIBC ARCH
mkdir -p out
tar -czf "out/sozle-linux-$1.tar.gz" sozle
for k in $kinds; do
    [ $k = archlinux ] && end=pkg.tar.zst || end=$k
    nfpm package -f package/nfpm.yaml -p $k -t "out/sozle-linux-$1.$end"
done
