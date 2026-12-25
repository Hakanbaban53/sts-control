#!/usr/bin/env bash
# Builds grblHAL for this computer with our settings and plugin (the fast mode of the virtual bench).
#   sim/native/build.sh           -> sim/native/out/sts17-native
#   sim/native/build.sh android   -> crates/sts-android/libs/arm64-v8a/libsts17-native.so (a program; Android unpacks only files with such a name)
# The core is the same version firmware/pico/build.sh downloads (taken from there if present). Run it again when something in
# firmware/pico/grblhal/ changes: my_plugin.c, sts17_defaults.h and my_machine.h are compiled straight from there.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FW="$HERE/../../firmware"; CACHE="$HERE/.cache"; SRC="$CACHE/Simulator"; OUT="$HERE/out"
ANDROID="${1:-}"; [[ -z "$ANDROID" || "$ANDROID" == android ]] || { echo "usage: $0 [android]"; exit 1; }
SIM_COMMIT="e95f5c0982898d501623046c4dbae8152d2c744a" # 2026-12-15, the version it was tested with
# `sed -i` is written differently on macOS, and its sed knows no \n or \t: a new line is a backslash and a real one
edit() { local f="$1"; shift; sed "$@" "$f" > "$f.new"; cat "$f.new" > "$f"; rm "$f.new"; } # file, options of sed...
mkdir -p "$CACHE" "$OUT"
if [[ ! -d "$SRC/.git" ]]; then
  git clone -q https://github.com/grblHAL/Simulator "$SRC"
fi
# The patches below are applied once. If this script has changed, the patched copy is cleaned and patched afresh.
PATCH="$(git hash-object "$HERE/build.sh")"
if [[ "$(cat "$SRC/.sts17-patch" 2>/dev/null)" != "$PATCH" ]]; then
  rm -rf "$SRC/src/grbl" "$CACHE/build" "$CACHE/buildandroid"
  git -C "$SRC" checkout -qf "$SIM_COMMIT" 2>/dev/null || { git -C "$SRC" fetch -q origin; git -C "$SRC" checkout -qf "$SIM_COMMIT"; }
  git -C "$SRC" submodule update -q --init --recursive --force --depth 1
fi
CORE="${GRBL_CORE:-$FW/.cache/grblhal-rp2040/grbl}"
if [[ -d "$CORE" ]]; then # same core as the firmware; file dates are kept so that unchanged files are not rebuilt
  rm -rf "$SRC/src/grbl.new"; cp -a "$CORE" "$SRC/src/grbl.new"; rm -rf "$SRC/src/grbl"; mv "$SRC/src/grbl.new" "$SRC/src/grbl"
fi
# Recent glibc (C23) uses the name powr itself; the core's function of that name fails to compile
grep -q grbl_powr "$SRC/src/grbl/real.h" || edit "$SRC/src/grbl/real.h" 's/^static inline real_t powr(/#define powr grbl_powr\
&/'
# The core declares its own time_t and struct tm unless it recognises the C library's; it does not know Android's
grep -q __ANDROID__ "$SRC/src/grbl/vfs.h" || edit "$SRC/src/grbl/vfs.h" 's/^#if !(defined(__time_t_defined)/#if !(defined(__ANDROID__) || defined(__time_t_defined)/'
cp "$HERE/sts_wires.c" "$FW/pico/grblhal/sts17_defaults.h" "$SRC/src/"
cp "$FW/pico/grblhal/my_plugin.c" "$SRC/src/sts17_plugin.c"
cp "$FW"/pico/grblhal/sts17_{head,net,update}.{c,h} "$HERE/sts_slots_native.c" "$SRC/src/"
# Package check: the same Rust code as on the real board. This build never goes to a machine; so that updates can be tried it
# accepts a test key that everyone knows (its secret is 32 sevens): crates/sts-sim/tests/update.rs
export STS_KEYS="test ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c"
# ${A[@]+"${A[@]}"}: the bash of macOS (3.2) takes an empty list for an unset name and stops
BUILD="$CACHE/build$ANDROID"; TARGET=(); TOOLCHAIN=(); VERIFY="$CACHE/verify"
if [[ -n "$ANDROID" ]]; then
  VERIFY+=/aarch64-linux-android; TARGET=(--target aarch64-linux-android)
  # The same oldest Android as crates/sts-android/Cargo.toml
  TOOLCHAIN=("-DCMAKE_TOOLCHAIN_FILE=$ANDROID_NDK_ROOT/build/cmake/android.toolchain.cmake" -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-26
    "-DCMAKE_C_FLAGS=-include strings.h") # ffs, which glibc declares along the way
fi
cargo build -q --release --manifest-path "$FW/pico/verify/Cargo.toml" --target-dir "$CACHE/verify" ${TARGET[@]+"${TARGET[@]}"}
VERIFY+=/release/libsts_verify.a; [[ -f "$VERIFY" ]] || VERIFY="$CACHE/verify/release/sts_verify.lib"
if [[ "$(cat "$SRC/.sts17-patch" 2>/dev/null)" != "$PATCH" ]]; then
  # Let the serial line carry the bytes 0x00, 0x06 and 0xFF too: uploading files to the SD card uses them
  edit "$SRC/src/mcu.c" -e 's/uint8_t char_in = sim.getchar();/extern int sts_getchar (void); int char_in = sts_getchar();/' \
         -e 's/if(char_in == 0xFF && !sim.socket_fd)/if(0)/' -e 's/^\( *\)if(char_in) {/\1if(char_in >= 0) {/'
  edit "$SRC/src/serial.c" 's/if(data == 0x06)/if(0)/'
  # As on the real board: nothing is written to a USB port that no app has opened. A full buffer would hold up the motion too
  edit "$SRC/src/serial.c" -e 's/^const io_stream_t \*serialInit/extern bool sts17_usb_up (void);\
&/' -e 's/\.is_connected = stream_connected/.is_connected = sts17_usb_up/'
  [[ $(grep -c "sts17_usb_up" "$SRC/src/serial.c") == 2 ]] || { echo "serial.c has changed: the USB port could not be patched"; exit 1; }
  [[ $(grep -cE "sts_getchar|char_in >= 0" "$SRC/src/mcu.c") == 2 ]] || { echo "mcu.c has changed: the serial line could not be patched"; exit 1; }
  # On the real board the serial interrupt finishes undivided on a single core; here it is a separate thread, so the buffer order must be atomic
  edit "$SRC/src/sdcard/ymodem.c" -E 's/volatile (uint_fast16_t (head|tail);)/_Atomic \1/'
  # Follow a speed change at once: a slice lasts at most a quarter of a virtual second, and sleeps at most 50 ms at its end
  edit "$SRC/src/simulator.c" -e 's|(uint64_t)1 << 40|F_CPU / 4|' \
         -e 's|platform_sleep((long)((wanted_ns - (double)ns_busy) / 1000.0));|{ double us = (wanted_ns - (double)ns_busy) / 1000.0; platform_sleep(us > 50000.0 ? 50000 : (long)us); }|'
  [[ $(grep -cE "F_CPU / 4;|us > 50000" "$SRC/src/simulator.c") == 2 ]] || { echo "simulator.c has changed: the speed change could not be patched"; exit 1; }
  # Android's C library has threads and timers built in, and no pthread_cancel. The thread is stopped at the end of the program, which ends it anyway
  edit "$SRC/CMakeLists.txt" 's/^    else(APPLE)/    elseif(NOT ANDROID)/'
  edit "$SRC/src/platform_linux.c" 's/pthread_cancel(th->tid);//'
  # The memory of the virtual board is always new: it need not tell every time that it started with the default settings
  edit "$SRC/src/grbl/nvs_buffer.c" 's/grbl.report.status_message(Status_SettingReadFail);/;/'
  # Unlike the one of the real board, this driver does not start plugins
  edit "$SRC/src/driver.c" 's/^[[:blank:]]board_init();/&\
    extern void my_plugin_init (void);\
    my_plugin_init();/'
  grep -q my_plugin_init "$SRC/src/driver.c" || { echo "driver.c has changed: starting the plugin could not be added"; exit 1; }
  # Virtual SD card: a folder on the computer (STS_SD). Uploading files (YMODEM) is on, as in the real firmware with an SD card
  edit "$SRC/src/driver.h" 's/^#define FS_ENABLE (FS_POSIX)/#define FS_ENABLE (FS_POSIX|FS_YMODEM)/'
  # Reading and writing must return a byte count as the real SD driver does (YMODEM looks at it)
  edit "$SRC/src/fs_posix.c" -E 's/(fread|fwrite)\(buffer, size, count,/\1(buffer, 1, size * count,/'
  # The file attributes are left unset: files were taken as hidden at random and missing from the list
  edit "$SRC/src/fs_posix.c" 's/if((vfs_errno = stat(get_path(filename), &f)) == 0) {/&\
        st->st_mode.mode = 0;/'
  grep -q 'st_mode.mode = 0;' "$SRC/src/fs_posix.c" || { echo "fs_posix.c has changed: the file attributes could not be patched"; exit 1; }
  cat >> "$SRC/CMakeLists.txt" <<'C'

# Steel's Plazma ST-S
target_sources(grblHAL_sim PRIVATE src/sts_wires.c src/sts17_plugin.c src/sts17_head.c src/sts17_net.c src/sts17_update.c src/sts_slots_native.c)
target_link_libraries(grblHAL_sim PRIVATE ${STS17_VERIFY})
set_source_files_properties(src/sts17_plugin.c src/sts17_head.c src/sts17_net.c src/sts17_update.c src/sts_slots_native.c PROPERTIES COMPILE_DEFINITIONS "my_plugin_init=sts17_plugin_init;STS17_WIRES_ELSEWHERE;${STS17_DEFS}")
# As in firmware/pico/build.sh: our own files compile without a warning
set_source_files_properties(src/sts_wires.c src/sts17_plugin.c src/sts17_head.c src/sts17_net.c src/sts17_update.c src/sts_slots_native.c PROPERTIES COMPILE_OPTIONS "-Wall;-Wextra;-Werror;-Wno-error=cpp;-Wno-error=expansion-to-defined")
target_compile_options(grblHAL_sim PRIVATE -include ${CMAKE_CURRENT_LIST_DIR}/src/sts17_defaults.h)
C
  echo "$PATCH" > "$SRC/.sts17-patch"
fi
# Flags of the fitted parts come from my_machine.h, the emergency stop pin from the pin map
def() { sed -nE "s/^#define[[:space:]]+$1[[:space:]]+([0-9]+).*/\1/p" "$2" | head -1; }
DEFS="AUXINPUT0_PIN=$(def AUXINPUT0_PIN "$FW/pico/grblhal/my_machine_map.h")"
VERSION="$(sed -n 's/^version //p' "$HERE/../../packaging/update/version.txt")"
DEFS="$DEFS;STS17_UPDATE=1;STS17_VERSION=\"$VERSION\""
for n in STS17_HEAD STS17_SENSOR STS17_NET STS17_SALE; do DEFS="$DEFS;$n=$(def $n "$FW/pico/grblhal/my_machine.h")"; done
cmake -S "$SRC" -B "$BUILD" ${TOOLCHAIN[@]+"${TOOLCHAIN[@]}"} -Wno-dev "-DSTS17_DEFS=$DEFS" "-DSTS17_VERIFY=$VERIFY" > "$CACHE/cmake.log" 2>&1 || { cat "$CACHE/cmake.log"; exit 1; }
cmake --build "$BUILD" --target grblHAL_sim -j"$(nproc 2>/dev/null || echo 4)" > "$CACHE/build.log" 2>&1 || { grep -E "error:|undefined|Error [0-9]" -A3 "$CACHE/build.log"; exit 1; }
if [[ -n "$ANDROID" ]]; then OUT="$HERE/../../crates/sts-android/libs/arm64-v8a"; cp "$BUILD/grblHAL_sim" "$OUT/libsts17-native.so"; echo "Ready: $OUT/libsts17-native.so"; exit; fi
EXE=""; [[ -f "$CACHE/build/grblHAL_sim.exe" ]] && EXE=.exe
rm -f "$OUT/sts17-native$EXE" # an open bench may be using the old one
cp "$CACHE/build/grblHAL_sim$EXE" "$OUT/sts17-native$EXE"
echo "Ready: $OUT/sts17-native$EXE (grblHAL $(sed -nE 's/^#define GRBL_BUILD ([0-9]+).*/\1/p' "$SRC/src/grbl/grbl.h"))"
