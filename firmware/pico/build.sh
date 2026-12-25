#!/usr/bin/env bash
# Steel's Plazma ST-S: builds the grblHAL firmware. Usually not called directly: `cargo sts firmware`.
#
#   firmware/pico/build.sh pico2          -> Pico 2 and Pico 2 W, USB serial, with SD card     -> out/sts17-pico2.uf2
#   firmware/pico/build.sh pico2-package  -> the same with two slots, installable with an update package
#                                     -> out/sts17-pico2-package.{uf2,bin} and out/partitions.uf2, flashed once
#   firmware/pico/build.sh head           -> head Pico (Pico 2): firmware/head-card            -> out/sts17-head.uf2
#   firmware/pico/build.sh head-package   -> the same with two slots, installable with an update package
#                                     -> out/sts17-head-package.{uf2,bin} and out/partitions.uf2, flashed once
#   firmware/pico/build.sh sim            -> Pico (RP2040), serial on UART0, simulation; with its head -> out/sts17-sim.elf, sts17-head-sim.hex
#
# Needs: cmake, ninja or make, arm-none-eabi-gcc, git; Rust too for the package targets, head and sim.
# If PICO_SDK_PATH is not set, SDK 2.1.1 is downloaded to .cache/ on the first run.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TARGET="${1:-pico2}"
CACHE="$HERE/../.cache"; mkdir -p "$CACHE" "$HERE/../out"
CACHE="$(cd "$CACHE" && pwd)"; OUT="$(cd "$HERE/../out" && pwd)"
GRBLHAL_REPO="https://github.com/grblHAL/RP2040"
GRBLHAL_COMMIT="649e7a33d84aa64ce32069ccc81ae574ffa3809a"   # 2026-12-21, the version it was tested with
SDK_TAG="2.1.1"

# Head card: no SDK needed, Rust is enough
build_head() { # target, extra options...
  cargo build -q --release --manifest-path "$HERE/../head-card/Cargo.toml" --target-dir "$CACHE/head" --target "$@"
  echo "$CACHE/head/$1/release/head-card"
}
find_picotool() { find "$CACHE"/build-*/_deps -type f -name picotool -perm -u+x 2>/dev/null | head -1; }
partition_table() { "$(find_picotool)" partition create --quiet "$HERE/grblhal/partitions.json" "$OUT/partitions.uf2"; } # the same on both Picos
VERSION="$(sed -n 's/^version //p' "$HERE/../../packaging/update/version.txt")"; IFS=. read -r MAJOR MINOR PATCH <<< "$VERSION"
MINOR=$((MINOR * 1000 + PATCH)) # the boot program compares this to pick the newer of the two slots
if [[ "$TARGET" == head || "$TARGET" == head-package ]]; then
  [[ -n "$(find_picotool)" ]] || "$0" pico2 # picotool comes with the build of the main board
  PICOTOOL="$(find_picotool)"
  if [[ "$TARGET" == head ]]; then
    ELF="$(build_head thumbv8m.main-none-eabihf)"
  else
    ELF="$CACHE/head/head-package.elf"
    "$PICOTOOL" seal --quiet --hash "$(build_head thumbv8m.main-none-eabihf --features package)" -t elf "$ELF" --major "$MAJOR" --minor "$MINOR"
    arm-none-eabi-objcopy -O binary "$ELF" "$OUT/sts17-$TARGET.bin"
    partition_table
  fi
  "$PICOTOOL" uf2 convert --quiet "$ELF" -t elf "$OUT/sts17-$TARGET.uf2" --family rp2350-arm-s
  echo "Ready: $OUT/sts17-$TARGET.*"
  exit
fi

# All targets are built from one patched source tree: two builds at the same time would mix their settings
LOCK="$CACHE/building"
mkdir "$LOCK" 2>/dev/null || { echo "Another firmware build is running. If not, one was cut off: rmdir $LOCK"; exit 1; }
trap 'rmdir "$LOCK"' EXIT
put() { # writes stdin to a file only if that changes it, so that what is unchanged is not compiled again
  cat > "$CACHE/new"; if cmp -s "$CACHE/new" "$1"; then rm "$CACHE/new"; else mv "$CACHE/new" "$1"; fi
}

# `sed -i` is written differently on macOS, and its sed knows no \n or \t: a new line is a backslash and a real one
edit() { local f="$1"; shift; sed "$@" "$f" > "$f.new"; cat "$f.new" > "$f"; rm "$f.new"; } # file, options of sed...

# The pioasm tool of Pico SDK 2.1.1 does not include <cstdint> itself and fails to build with recent g++.
export CXXFLAGS="${CXXFLAGS:-} -include cstdint"

if [[ -z "${PICO_SDK_PATH:-}" ]]; then
  export PICO_SDK_PATH="$CACHE/pico-sdk"
  if [[ ! -d "$PICO_SDK_PATH" ]]; then
    git clone --depth 1 -b "$SDK_TAG" https://github.com/raspberrypi/pico-sdk "$PICO_SDK_PATH"
    git -C "$PICO_SDK_PATH" submodule update --init --depth 1 lib/tinyusb lib/cyw43-driver lib/btstack lib/lwip lib/mbedtls
  fi
fi

SRC="${GRBLHAL_DIR:-$CACHE/grblhal-rp2040}"
[[ -d "$SRC/.git" ]] || git clone -n "$GRBLHAL_REPO" "$SRC"
if [[ "$(git -C "$SRC" rev-parse HEAD)" != "$GRBLHAL_COMMIT" || ! -f "$SRC/flash.c" ]]; then # just downloaded, or the version above has changed
  git -C "$SRC" cat-file -e "$GRBLHAL_COMMIT" 2>/dev/null || git -C "$SRC" fetch -q origin
  git -C "$SRC" checkout -qf "$GRBLHAL_COMMIT"
  git -C "$SRC" submodule update --init --recursive --force --depth 1
fi

# Copy our files into the grblHAL source (that is why the source tree is a local copy).
put "$SRC/boards/my_machine_map.h" < "$HERE/grblhal/my_machine_map.h"
for f in sts17_defaults.h my_plugin.c sts17_{head,net,update,slots}.c sts17_{head,net,update}.h; do put "$SRC/$f" < "$HERE/grblhal/$f"; done
# grblHAL writes its settings to the end of the flash; with two slots that is outside the slot and must be read without the offset
grep -q STS17_FLASH_READ "$SRC/flash.c" || edit "$SRC/flash.c" 's|(XIP_BASE + FLASH_TARGET_OFFSET)|(STS17_FLASH_READ + FLASH_TARGET_OFFSET)|'
grep -q STS17_FLASH_READ "$SRC/flash.c" || { echo "flash.c has changed: the place where settings are read could not be patched"; exit 1; }
put "$SRC/sts17.cmake" <<'C'
# Steel's Plazma ST-S: defaults of the $ settings, and updates (written by firmware/pico/build.sh)
target_compile_options(grblHAL PRIVATE -include ${CMAKE_CURRENT_LIST_DIR}/sts17_defaults.h)
target_sources(grblHAL PRIVATE sts17_head.c sts17_net.c)
# Our own files compile without a warning; the two exceptions are warnings from grblHAL's own headers, which stay visible
set_source_files_properties(my_plugin.c sts17_head.c sts17_net.c sts17_update.c sts17_slots.c PROPERTIES COMPILE_OPTIONS "-Wall;-Wextra;-Werror;-Wno-error=cpp;-Wno-error=expansion-to-defined")
if(STS17_PACKAGE)
  target_sources(grblHAL PRIVATE sts17_update.c sts17_slots.c)
  target_link_libraries(grblHAL PRIVATE ${STS17_VERIFY} pico_bootrom)
  # TBYB: if the new version is not confirmed the chip goes back to the old one by itself
  target_compile_definitions(grblHAL PRIVATE STS17_UPDATE=1 STS17_VERSION="${STS17_VERSION}" PICO_CRT0_IMAGE_TYPE_TBYB=1
                             STS17_FLASH_READ=XIP_NOCACHE_NOALLOC_NOTRANSLATE_BASE)
  pico_set_binary_version(grblHAL MAJOR ${STS17_MAJOR} MINOR ${STS17_MINOR})
  pico_hash_binary(grblHAL)
else()
  target_compile_definitions(grblHAL PRIVATE STS17_FLASH_READ=XIP_BASE)
endif()
C
if ! grep -q sts17.cmake "$SRC/CMakeLists.txt"; then
  edit "$SRC/CMakeLists.txt" -e '/sts17_defaults/d' -e "/Steel's Plazma/d" -e 's|^pico_add_extra_outputs(grblHAL)|include(sts17.cmake)\
&|'
fi

# Wi-Fi and Bluetooth are not used on the Picos; remote control is the network card's job. The same file also runs on a Pico 2 W.
EXTRA=$'#define SDCARD_ENABLE 2\n'   # includes uploading files with YMODEM; works without a card too
PACKAGE=OFF
case "$TARGET" in
  pico2)       BOARD=pico2 ;;
  pico2-package) BOARD=pico2; PACKAGE=ON ;;
  sim)         BOARD=pico; EXTRA+=$'#define USB_SERIAL_CDC 0\n#define STS17_NET 0\n' ;;
  *) echo "unknown target: $TARGET (pico2 | pico2-package | head | head-package | sim)"; exit 2 ;;
esac
NAME="sts17-$TARGET"

# Definitions for the target go at the top of my_machine.h (CMAKE_C_FLAGS would override the SDK's processor flags).
{ printf '%s' "$EXTRA"; cat "$HERE/grblhal/my_machine.h"; } | put "$SRC/my_machine.h"

VERIFY=""
if [[ $PACKAGE == ON ]]; then # signature and model check: the same Rust code as in the app
  cargo build -q --release --manifest-path "$HERE/verify/Cargo.toml" --target thumbv8m.main-none-eabi --target-dir "$CACHE/verify"
  VERIFY="$CACHE/verify/thumbv8m.main-none-eabi/release/libsts_verify.a"
fi

BUILD="$CACHE/build-$TARGET"
GEN=(); command -v ninja >/dev/null && GEN=(-G Ninja) # below: the bash of macOS (3.2) takes an empty list for an unset name and stops
cmake -S "$SRC" -B "$BUILD" ${GEN[@]+"${GEN[@]}"} -DPICO_BOARD="$BOARD" -DCMAKE_BUILD_TYPE=Release -DAddMyPlugin=ON \
      -DSTS17_PACKAGE=$PACKAGE -DSTS17_VERIFY="$VERIFY" -DSTS17_VERSION="$VERSION" -DSTS17_MAJOR="$MAJOR" -DSTS17_MINOR="$MINOR" \
      -Wno-dev > "$BUILD.cmake.log"
cmake --build "$BUILD" -j"$(nproc 2>/dev/null || echo 4)"

cp "$BUILD/grblHAL.elf" "$OUT/$NAME.elf"
[[ -f "$BUILD/grblHAL.uf2" ]] && cp "$BUILD/grblHAL.uf2" "$OUT/$NAME.uf2"
[[ -f "$BUILD/grblHAL.hex" ]] && cp "$BUILD/grblHAL.hex" "$OUT/$NAME.hex"
if [[ "$TARGET" == sim ]]; then
  arm-none-eabi-objcopy -O ihex "$(build_head thumbv6m-none-eabi --no-default-features --features rp2040)" "$OUT/sts17-head-sim.hex"
fi
if [[ $PACKAGE == ON ]]; then
  cp "$BUILD/grblHAL.bin" "$OUT/$NAME.bin"
  partition_table
fi
echo "Ready: $OUT/$NAME.*"
