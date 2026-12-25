# Steel's Plazma ST-S

Pico 2 W ile sürülen X/Y plazma kesim tezgahının kontrolü. Hazır kesim dosyasını (SteelsCAM'in MPG/ESSI çıktısı, AJAN .CAM/.NC, G-code)
yükler, önizler, sıfırlar ve kesersiniz. Bilgisayarda, telefonda ve tarayıcıda çalışır; Türkçe, İngilizce ve Almanca.

> **Gerçek kartta ve makinede henüz denenmedi.** Testler sanal Pico'da ve sanal tezgahta yapıldı. İlk denemeyi torç ve plazma kaynağı kapalıyken,
> [ilk ölçüm adımlarıyla](docs/pins/README.md) yapın.

## Hazır paketler

GitHub'da **Releases** altında. Henüz sürüm çıkmadıysa **Actions > Release** çalışmalarının altındaki `package-…` dosyaları (GitHub hesabı ister).

| Sistem | Dosya |
|---|---|
| Debian, Ubuntu | `.deb`: `sudo apt install ./steels-plazma-….deb` |
| Fedora, openSUSE | `.rpm`: `sudo dnf install ./steels-plazma-….rpm` |
| Arch, CachyOS | `.pkg.tar.zst`: `sudo pacman -U steels-plazma-….pkg.tar.zst` |
| Öteki Linux'lar | `.AppImage`: çalıştırma izni verip açın. Karta erişim için bir kez `linux-permissions.sh` ([docs/building.md](docs/building.md#karta-bağlanma-linux)) |
| Windows | `-setup.exe`; bilgisayardaki herkes için `.msi`. "Windows bilgisayarınızı korudu" uyarısında Ek bilgi > Yine de çalıştır |
| Android (yeni telefonlar, arm64) | `.apk`; `-bench` olanda sanal tezgah da var |

Çoğu bilgisayar **x64**'tür; **arm64** Raspberry Pi ve ARM dizüstüler içindir. Uygulama sonraki sürümleri kendisi bulur ve kurar. `steels-plazma-web` ayrı bir
pakettir: makinenin yanındaki ekransız bilgisayara kurulur, arayüz ağdaki tarayıcılarda açılır ([docs/usage.md](docs/usage.md#makinenin-yanındaki-bilgisayar)).

Kartı USB'ye takıp uygulamayı açın; tek kart takılıysa kendiliğinden bağlanır. Android'de kart OTG adaptörüyle takılır.
Kart olmadan denemek için: Bağlan > Sanal makine.

## Kaynaktan kurulum

**1. Araçlar.** Rust 1.95 ya da yenisi ([rustup.rs](https://rustup.rs)) ve sisteminize göre:

| Sistem | Komut |
|---|---|
| Arch, CachyOS | `sudo pacman -S --needed base-devel git cmake ninja alsa-lib` |
| Debian, Ubuntu | `sudo apt install build-essential git pkg-config cmake ninja-build libasound2-dev` |
| Fedora, macOS, Windows | [docs/building.md](docs/building.md#araçları-kurma) |

**2. Depo.**

```sh
git clone https://github.com/Hakanbaban53/sts-plazma.git
cd sts-plazma
```

**3. Çalıştırma.** İlk derleme birkaç dakika sürer.

```sh
cargo sts dev                 # uygulama
cargo sts dev bench           # 3B sanal tezgah ve ona bağlı uygulama
cargo sts test                # testler
```

Linux'ta gerçek karta bağlanmak için bir kez `sudo sh packaging/desktop/linux-permissions.sh`, sonra kablo çıkarılıp takılır.

`cargo sts` bütün komutları listeler. Android, tarayıcı sürümü, kurulum paketi ve sık çıkan hatalar [docs/building.md](docs/building.md)'de.

## Karta yükleme

```sh
cargo sts firmware            # ana kart: firmware/out/sts17-pico2.uf2
cargo sts firmware head       # kafa kartı: firmware/out/sts17-head.uf2
```

Pico'yu BOOTSEL'e basılı tutarak takın, `.uf2` dosyasını açılan sürücüye kopyalayın. Derleme `arm-none-eabi-gcc` ister, ağ kartı ayrı yüklenir:
[docs/building.md](docs/building.md#kartların-yazılımı).

Kafa kartı, ağ kartı, alan sensörü ve SD kart isteğe bağlıdır; **Sistem** sayfası neyin eksik olduğunu yazar.
Bağlantı listeleri [docs/pins](docs/pins/README.md) klasöründe. **Plazma kaynağına giden iki hat (tetik ve ark tamam) yalıtılmadan bağlanmaz.**

## Acil stop

- **Donanım:** GPIO10'a NC (normalde kapalı) buton bağlanır. Butona basılınca ya da kablo koptuğunda grblHAL adım üretimini ve torcu
  anında keser, makine alarmda kalır; buton bırakılıp reset + `$X` gelmeden hareket etmez.
- **Buton takılı değilken** makine acil stopta bekler. Masada denemek için GPIO10'u GND'ye köprüleyin, yalnızca motor ve plazma gücü kapalıyken.
- **Önerilen:** aynı buton sürücülerin ve plazma kaynağının enerjisini de doğrudan kessin (yazılımdan bağımsız güvenlik).
- **Yazılım:** arayüzdeki DURDUR düğmesi ve Esc tuşu grblHAL'a anlık reset (Ctrl-X) gönderir.
- **Torç:** bekletmede söner, devamda yeniden yanar. Makine durduğu hâlde torç 4 saniye açık kalırsa (bağlantı koptu, akış durdu)
  torç söner ve makine resetlenir. Bu yüzden delme beklemesi en çok 3.5 saniyedir.
- **Ana kart donarsa** kendini yeniden başlatır ve torç söner: torç yanarken 2, sönükken 8 saniyede. Konum sıfırlanır; kesmeden önce iş sıfırı yeniden alınır.

## Desteklenen dosyalar

- **ESSI / MPG** (SteelsCAM). Pah (bevel) açıları yok sayılır.
- **AJAN G-code** (.CAM, .NC): `M7`/`M8` kesim, `M9`/`M10` markalama. `.NC` içinde ESSI varsa ESSI olarak okunur.
- **G-code** (.gcode, .ngc, .nc): `M3`/`M5` torç. Torç komutu yoksa G1/G2/G3 kesim, G0 boşta geçiş sayılır.

Markalama kafası olmadığı için markalama yolları varsayılan olarak atlanır (arayüzde açılabilir).

## Neresi ne

| Klasör | İçinde ne var |
|---|---|
| `crates/` | Rust kodu: ortak çekirdek `sts-core`, pencere `sts-ui`, `sts` komutları `sts-cli`, sanal tezgah `sts-sim`, Android `sts-android` |
| `firmware/pico/` | Ana kart: [grblHAL](https://github.com/grblHAL) + bu makinenin pinleri ve ayarları. Adım, ivme, acil stop, torç |
| `firmware/head-card/` | Kafa kartı (ikinci Pico 2): torç, onu indirip kaldıran motor, ark. Kararları `crates/sts-head`'de |
| `firmware/net-card/` | Ağ kartı (ESP32-C6): Ethernet ve Wi-Fi'ı ana karta bağlar, arayüzü tarayıcıya dağıtır. Kuralları `crates/sts-gate`'te |
| `sim/` | `native/`: aynı firmware'in bilgisayar derlemesi. `machines/`: sanal tezgahın modelleri. `pico/`: sanal Pico testleri |
| `packaging/` | Kullanıcıya giden dosyalar: `web/`, `desktop/`, `update/` (sürüm ve imza anahtarları) |
| `docs/` | [Kullanım](docs/usage.md), [kaynaktan derleme](docs/building.md), [pin listeleri](docs/pins/README.md), [eksik analizi](docs/gap-analysis.md), [uzaktan kontrol planı](docs/remote-control-plan.md) |

## Lisans

GPL v3 ya da sonrası (GPL-3.0-or-later): [LICENSE](LICENSE). Değiştirip dağıtan, kaynak kodunu da aynı lisansla vermek zorundadır.
Başkalarına ait dosyalar ve lisansları: [THIRD-PARTY.md](THIRD-PARTY.md).
