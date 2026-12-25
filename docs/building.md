# Kaynaktan kurulum ve derleme

Kısa yol [README](../README.md#kaynaktan-kurulum)'dedir. Burada işletim sistemine göre araçlar, `cargo sts`'in bütün komutları, kartların yazılımı,
Android, web ve paketler yazar.

Ubuntu 24.04'te denendi. Arch, Fedora, macOS ve Windows satırları, karta yükleme ve karta bağlanma henüz denenmedi.

## Hangi iş ne ister

Rust her işe gerekir: **1.95 ya da yenisi**, `rustup` ile. Hedefleri (`wasm32`, `thumbv8m`...) ve `wasm-bindgen`, `espflash`, `cargo-apk`
araçlarını `cargo sts` gerektikçe kendisi kurar.

| İş | Rust'tan başka |
|---|---|
| Uygulama, `sts` komutları, tarayıcı sürümü | C derleyicisi; Windows arm64'te ayrıca Visual Studio'nun Clang bileşeni |
| Sanal tezgah, `cargo sts test` | + git, CMake; Linux'ta pkg-config ve ALSA başlıkları |
| Ana kart ve kafa kartı | + git, CMake, Ninja (yoksa make), `arm-none-eabi-gcc` ve newlib |
| Sanal Pico testleri (`test pico`, `test all`) | ana kartınkiler + Node.js 18 ya da yenisi, npm |
| Ağ kartı | C derleyicisi |
| Android | JDK (11 ya da yenisi), Android SDK ve NDK; `--bench` için git ve CMake |

## Araçları kurma

Rust, Linux ve macOS'ta (Windows'ta [rustup.rs](https://rustup.rs)'taki kurucu):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Bitince yeni bir terminal açın, `cargo --version` cevap vermeli.

**Arch, CachyOS** (rustup depoda da var, kurduktan sonra `rustup default stable`):

```sh
sudo pacman -S --needed base-devel git cmake ninja alsa-lib
sudo pacman -S --needed arm-none-eabi-gcc arm-none-eabi-newlib   # firmware
sudo pacman -S --needed nodejs npm                               # sanal Pico testleri
```

**Debian, Ubuntu:**

```sh
sudo apt install build-essential git curl pkg-config cmake ninja-build libasound2-dev
sudo apt install gcc-arm-none-eabi libnewlib-arm-none-eabi libstdc++-arm-none-eabi-newlib   # firmware
sudo apt install nodejs npm                                                                 # sanal Pico testleri
```

**Fedora:**

```sh
sudo dnf install gcc gcc-c++ git pkgconf-pkg-config cmake ninja-build alsa-lib-devel
sudo dnf install arm-none-eabi-gcc-cs arm-none-eabi-gcc-cs-c++ arm-none-eabi-newlib   # firmware
sudo dnf install nodejs npm                                                           # sanal Pico testleri
```

**macOS:** C derleyicisi `xcode-select --install` ile gelir.

```sh
brew install cmake ninja node
brew install --cask gcc-arm-embedded   # firmware
```

**Windows:** Rust kurucusu Visual Studio C++ derleme araçlarını kurmayı önerir, kabul edin. [Git for Windows](https://git-scm.com/download/win) `bash`'i de getirir.
Uygulama ve `sts` komutları için bu kadarı yeter. Sanal tezgahın firmware'i bir de CMake ve `cc` adında bir C derleyicisi ister. WSL kuruluysa `bash` onu açabilir.

## Depoyu alma

```sh
git clone https://github.com/Hakanbaban53/sts-plazma.git
cd sts-plazma
```

İndirme yaklaşık 330 MB; geçmiş gerekmiyorsa `--depth 1` ekleyince 110 MB.

## `cargo sts` komutları

Ayrıca kurulmaz, depoyla gelir ve yalnızca depo klasöründe çalışır. Dosya yolları depo köküne göredir. İlk çalıştırma birkaç dakika sürer.

| Komut | Ne yapar | Çıktı |
|---|---|---|
| `cargo sts` | komutları listeler | |
| `cargo sts dev` | uygulamayı açar | |
| `cargo sts dev web` | tarayıcı sürümünü sanal makineyle `http://127.0.0.1:7717`'de açar | |
| `cargo sts dev bench` | sanal tezgahı ve ona bağlı uygulamayı açar | |
| `cargo sts dev bench only` | yalnızca tezgahı açar | |
| `cargo sts dev bench inside` | Android'deki gibi: tezgah uygulamanın bir sayfası, pencere telefon boyutunda | |
| `cargo sts test` | biçim, testler, clippy | |
| `cargo sts test pico` | yalnızca sanal Pico testleri; önce `firmware sim` ister | |
| `cargo sts test all` | hepsi, asıl firmware ile: bu bilgisayarda ve sanal Pico'da | |
| `cargo sts firmware` | ana kart (Pico 2 ve Pico 2 W, SD kart destekli) | `firmware/out/sts17-pico2.uf2` |
| `cargo sts firmware pico2-package` | aynısı, güncelleme paketiyle kurulabilen iki bölümlü | `sts17-pico2-package.uf2`, `.bin`, `partitions.uf2` |
| `cargo sts firmware head` | kafa kartı | `sts17-head.uf2` |
| `cargo sts firmware head-package` | aynısı, iki bölümlü | `sts17-head-package.uf2`, `.bin`, `partitions.uf2` |
| `cargo sts firmware net` | ağ kartı | `sts17-net-first.bin` (boş karta), `sts17-net.bin` (güncelleme paketine) |
| `cargo sts firmware sim` | sanal Pico testlerinin firmware'i | `sts17-sim.*`, `sts17-head-sim.hex` |
| `cargo sts web` | tarayıcı sürümü | `packaging/web/dist/` |
| `cargo sts apk` | Android uygulaması | `packaging/out/` |
| `cargo sts package` | bu işletim sistemi için bütün kurulum paketleri, uygulama ve tarayıcı sürümü | `packaging/out/` |
| `cargo sts package --bench`, `cargo sts apk --bench` | aynıları, içinde sanal tezgahla | adında `-bench` geçer |
| `cargo sts machines` | sanal tezgahın makine modelleri ve numaraları | |
| `cargo sts completions zsh` (ya da `bash`) | Tab ile tamamlama betiği | |

`dev` komutları açık kalır: kaynak dosya kaydedilince yalnızca değişen yer derlenip yeniden açılır. Ctrl+C kapatır.

Sondaki argümanlar programa geçer: `cargo sts dev parca.mpg`. Tezgahlı komutlarda tezgaha: `cargo sts dev bench --machine sim/machines/sts17.toml`.
Tezgahın seçenekleri: `cargo run -p sts-sim -- --help`.

**Tab ile tamamlama:** `~/.zshrc` içinde `compinit`'ten sonra `source <(cd /depo/yolu && cargo sts completions zsh)`; bash için `~/.bashrc` içinde `completions bash`.

### `sts` komutunu kurma

`sts info`, `sts convert` gibi tek satırlık komutlar için:

```sh
cargo run -p sts-cli -- info crates/sts-core/tests/fixtures/standard-reference.mpg   # kurmadan
cargo install --path crates/sts-cli                                                  # `sts` her yerde çalışsın
```

## Karta bağlanma (Linux)

Yönetici olmadan bağlanabilmek için bir kez:

```sh
sudo sh packaging/desktop/linux-permissions.sh
```

Sonra kabloyu çıkarıp takın.

## Kartların yazılımı

**Ana kart ve kafa kartı.** İlk derleme grblHAL'ın sınanmış sürümünü ve Pico SDK'yı `firmware/.cache/`'e indirir (yaklaşık 1 GB yer tutar). İki firmware
derlemesi aynı anda çalışmaz. BOOTSEL'e basılı tutup kartı takın, `.uf2` dosyasını açılan sürücüye kopyalayın. Ana kart sonra uygulamadan da
güncellenir: Sistem > Firmware güncelleme.

`-package` ile bitenler `.sts` güncelleme paketi içindir: karta bir kez USB'den önce `partitions.uf2`, sonra `-package.uf2` yüklenir.

**Ağ kartı.** Rust sürümünü `firmware/net-card/rust-toolchain.toml` seçer, rustup onu kendisi indirir. İlk yükleme USB'den:

```sh
espflash write-bin 0x0 firmware/out/sts17-net-first.bin
espflash monitor     # eşleştirme kodunu ve QR adresini yazar
```

**Güncelleme paketi (`.sts`).** Üç kartın `.bin` dosyası tek pakette toplanır ve imzalanır:

```sh
cargo sts firmware pico2-package && cargo sts firmware head-package && cargo sts firmware net
cargo run -p sts-cli -- package build --main firmware/out/sts17-pico2-package.bin --head firmware/out/sts17-head-package.bin --net firmware/out/sts17-net.bin
cargo run -p sts-cli -- package key test                                    # bir kez: test.pem, parola sorar
cargo run -p sts-cli -- package sign sts17-0.1.0.sts --key test.pem
```

`.pem` dosyası gizlidir, depoya konmaz. `package key`'in yazdığı satır `packaging/update/keys.txt`'e konur; o dosyada henüz anahtar olmadığı için
bugünkü kartlar hiçbir paketi kabul etmez.
Anahtarların anlamı ve nerede duracağı: [remote-control-plan.md](remote-control-plan.md), "İmzalar" bölümü.

## Android

1. Android Studio > SDK Manager'dan kurun: **Android 14 (API 34)** platformu, **Build-Tools 34.0.0**, **NDK**. Denenen NDK sürümü 30.0.16248370.
2. Yerlerini söyleyin (Linux'ta Android Studio'nun yeri; NDK klasörü kurduğunuz sürümün adıdır):

   ```sh
   export ANDROID_HOME="$HOME/Android/Sdk"
   export ANDROID_NDK_ROOT="$ANDROID_HOME/ndk/30.0.16248370"
   ```

3. İmza anahtarı ister, yoksa derleme sonunda `Configure a release keystore` hatası verir. Bir kez deneme anahtarı yapıp saklayın, depoya koymayın:

   ```sh
   keytool -genkeypair -keystore ~/sts-deneme.jks -storepass android -keypass android -alias androiddebugkey \
     -keyalg RSA -validity 3650 -dname "CN=Test"
   export CARGO_APK_RELEASE_KEYSTORE="$HOME/sts-deneme.jks"
   export CARGO_APK_RELEASE_KEYSTORE_PASSWORD=android
   ```

   Telefondaki uygulamanın üstüne yalnızca aynı anahtarla imzalanan APK kurulur.
4. `cargo sts apk`, sanal tezgahla `cargo sts apk --bench`. Telefona: `adb install -r packaging/out/steels-control-…-arm64.apk` ya da dosyayı telefona atıp açın.

Yalnızca kodu denetlemek için SDK gerekmez: `rustup target add aarch64-linux-android`, sonra `cargo check -p sts-android --target aarch64-linux-android`.

## Paketler

`cargo sts package` üzerinde çalıştığı işletim sistemi ve işlemci için bütün paketleri yapar. Linux'ta `mksquashfs` (paket `squashfs-tools`), Windows'ta
[NSIS](https://nsis.sourceforge.io) ister; deb, rpm, Arch paketi ve MSI'ı yapan nfpm'i kendisi indirir ve denetler. Dosyaların nereye konduğu
`crates/sts-dev/src/package.rs`, paketlerin adı ve gerekleri `packaging/desktop` ile `packaging/web` altındaki `nfpm.yaml` dosyalarındadır.
Linux'ta Windows paketlerini denemek için `mingw-w64` ve `nsis` kurup `cargo sts package --target x86_64-pc-windows-gnu`.

Bütün sistemlerin paketlerini GitHub'daki **CI** işi üretir: `main`'e her girişte ve elle başlatınca. Linux paketi hangi sistemde derlendiyse ondan eski
sistemlerde açılmaz; CI bu yüzden Ubuntu 22.04'te derler. Sürüm yayımlama ve imza anahtarları: [releasing.md](releasing.md).

Sanal tezgahlı pakete `sim/machines` altındaki bütün makineler girer. Seçmek için `--machines 1` ya da `--machines sts17`; değersiz `--machines` listeleyip
sorar (`q` iptal). Dosya adı seçimi gösterir: `steels-control-0.1.0-android-arm64-bench-sts17.apk`. Paketteki tezgah, içindeyse ST'S 17 ile açılır.

Derlenen tarayıcı sürümü: `cargo run -p sts-cli -- net-card --demo --web packaging/web/dist`. Ağdaki telefondan bakmak için sonuna `--listen 0.0.0.0:7717`.

## Takılınca

| Yazan | Yapılacak |
|---|---|
| `linker 'cc' not found` | C derleyicisi yok: yukarıdaki ilk satırı çalıştırın |
| `no such command: sts` | depo klasöründe değilsiniz |
| `rustc ... is not supported by the following packages` | Rust eski: `rustup update` |
| `alsa-sys` derlenirken `pkg-config` hatası | Linux'ta `pkg-config` ve ALSA başlıkları eksik |
| `Missing tool: ...` | altında yazan komutu çalıştırın |
| `Another firmware build is running` | başka derleme yoksa, yazdığı `rmdir` komutunu çalıştırın |
| `Configure a release keystore` | Android imza anahtarı: yukarıda 3. adım |
| uygulama makineyi ACİL STOP'ta gösteriyor | buton takılı değil: masada GP10'u GND'ye köprüleyin ([README](../README.md#acil-stop)) |
| port açılamıyor (Linux) | [Karta bağlanma](#karta-bağlanma-linux) |
