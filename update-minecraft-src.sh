#!/bin/bash
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MINECRAFT_SRC_DIR="$SCRIPT_DIR/minecraft-src"

# Minecraft version this checkout targets. Must match the `+mc` suffix of
# [workspace.package] version in Cargo.toml.
MC_VERSION="${MC_VERSION:-26.2}"

# GitCraft requires a JDK 25 toolchain (build.gradle pins VERSION_25) because
# Minecraft 26.x class files are Java 25. Point GITCRAFT_JAVA_HOME at one if the
# default `java` on PATH is older.
if [ -n "$GITCRAFT_JAVA_HOME" ]; then
    export JAVA_HOME="$GITCRAFT_JAVA_HOME"
fi

# Decompiling all of Minecraft needs a big heap. Default 10G from upstream is
# more than most dev machines have to spare.
GITCRAFT_HEAP="${GITCRAFT_HEAP:-8G}"

# Kept between runs: GitCraft caches downloaded jars and decompiled artifacts
# here, so an interrupted or repeated run does not start from zero.
WORK_DIR="$SCRIPT_DIR/.gitcraft-tmp"
mkdir -p "$WORK_DIR"

if [ -d "$WORK_DIR/GitCraft/.git" ]; then
    echo "Updating GitCraft in $WORK_DIR..."
    git -C "$WORK_DIR/GitCraft" pull --ff-only
else
    echo "Cloning GitCraft into $WORK_DIR..."
    git clone https://github.com/WinPlay02/GitCraft "$WORK_DIR/GitCraft"
fi

# Cap the decompiler heap
sed -i.bak -E "s/-Xmx[0-9]+G/-Xmx$GITCRAFT_HEAP/" "$WORK_DIR/GitCraft/build.gradle" && rm -f "$WORK_DIR/GitCraft/build.gradle.bak"

# Run GitCraft
cd "$WORK_DIR/GitCraft"
echo "Running GitCraft for Minecraft $MC_VERSION (heap $GITCRAFT_HEAP, JAVA_HOME=${JAVA_HOME:-<default>})..."
GITCRAFT_ARGS=(
    "--override-repo-target=$MINECRAFT_SRC_DIR"
    "--only-version=$MC_VERSION"
    "--only-unobfuscated"
    "--mappings=identity_unmapped"
)
./gradlew run --args="${GITCRAFT_ARGS[*]}"

echo "Done! minecraft-src has been updated."
