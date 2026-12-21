#!/bin/bash
set -e
# run from the root of the checkout
cd "$(dirname "$0")/.."

VERSION=$1
[ -z $VERSION ] && echo "require a version; e.g. 0.3.2" && exit 1
git status | grep "Changes not staged for commit" && echo "require a clean working tree" && exit 1

# ensure pregenerated boot files are up to date
echo "--- make pregen"
make pregen
git add src/boot/*.tlb

echo "--- git add Cargo.toml"
# update the version in Cargo.toml (the first version line: the package's)
sed -i .o -e "1,/^version = /s/^version = .*/version = \"$VERSION\"/" Cargo.toml && rm -f Cargo.toml.o
cargo update -q -p hotel
git add Cargo.toml Cargo.lock

echo "--- git commit and tag"
# create commit and tag
git commit -m"releasing $VERSION"
git tag -a $VERSION -m"$VERSION"

echo "--- make test"
# make sure it works
make clean
make test

echo "--- all good, pushing"
git push origin $VERSION HEAD

