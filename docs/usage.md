# Kullanım

Kurulum ve acil stop [README](../README.md)'dedir.

## Sayfalar

- **Tezgah:** önizleme, konum, başlat/beklet/durdur, kesim hızı %; sekmeler: Elle, İş, SD, Plaka, Konsol.
- **Ayarlar:** kesim tercihleri, kesim tablosu, makinenin `$` ayarları ve yedeği.
- **Sistem:** kart bilgisi, sayaçlar, dil, tema, güncelleme, operatör PIN'i, olay günlüğü, log dosyası.

Önizlemede turuncu kesim, camgöbeği nokta delme (torcun yandığı yer), yeşil kesilen iz, ince gri boşta geçiştir.
Tarayıcı sürümü makineye ağ kartı üzerinden bağlanır, USB'deki karta bağlanmaz.

## Kesim

- **Plaka hizalama:** sac yamuk konduysa torcu iki kenar noktasına (ya da dört köşeye) götürüp her birinde "Köşeyi kaydet"e basılır.
  Uygulama açıyı hesaplar, iş o açıyla döndürülür ve ilk nokta sıfır olur. Dört köşede sacın ölçüsü ve işin sığıp sığmadığı denetlenir.
- **Kaldığı yerden devam:** iş sürerken ilerleme diske yazılır. Bağlantı koparsa ya da uygulama kapanırsa açılışta "Yarım kalan iş" çıkar;
  devam torç kapalı yaklaşıp yeniden delerek yapılır. Önizlemede sağ tıkla (telefonda basılı tut) istenen yerden de başlanabilir.
- **SD kart (isteğe bağlı):** kart takılıysa **Başlat** dosyanın tamamını önce karta yazar, sonra makine kendisi keser; uygulama kapansa ya da
  bağlantı kopsa da iş sürer. Kart yoksa satırlar tek tek gönderilir; bağlantı koparsa iş durur.
  SD sekmesi karttaki dosyaları listeler; birini seçip kesebilir ya da silebilirsiniz. Bilgisayarda karta kopyalanan dosya G-code olmalıdır, MPG değil.

## Android'de arka plan

Bağlıyken bir bildirim durur ve uygulama arkada, ekran kapalıyken de bağlı kalır. Bildirimde makinenin durumu, iş sürüyorsa ilerlemesi yazar;
dokununca uygulama açılır. Bildirimden makine yürütülemez ve durdurulamaz.

- **Arkaya geçince:** elle hareket durur. Satır satır giden kesim bekletilir, torç söner; dönünce **Devam** ile sürer. SD karttan kesim sürer.
  Dosya karta yazılırken arkaya geçilirse yazma biter ama kesim başlamaz, dönünce **Başlat**'a yeniden basılır.
- **Çıkış:** bildirimdeki **Çık** ya da Sistem > Uygulama > **Uygulamadan çık**. İş sürerken önce sorar.
- **Son açılanlardan silinince:** bağlıyken yalnız ekranı kapanır; bağlantı, bildirim ve SD karttan kesim sürer, satır satır giden kesim bekletilir.
  Bildirime ya da simgeye dokununca kaldığı yerden açılır. Bağlantı biterse uygulama kapanır. Bağlı değilken silinince hemen kapanır,
  uygulamanın içindeki sanal tezgah da onunla biter. Bağlan penceresindeki "Sanal makine" ise bağlantı sayılır, sürer.
- **Canlı bildirim:** Android 16'nın güncel sürümlerinde bildirim durum çubuğunda ve kilit ekranında canlı durur, kesimde yüzdesi yazar.
  Android 16'nın ilk sürümünde ya da telefon izin vermezse normal bildirim olarak kalır; hangisi olduğu log dosyasında yazar.
  Samsung bunu yalnız kendi seçtiği uygulamalara açar; ötekiler için geliştirici seçeneklerinde "Live notifications for all apps" anahtarı
  vardır (telefonda denenmedi).
- **Yine de koparsa:** Samsung'da Ayarlar > Uygulamalar > Steel's Plazma > Pil > **Kısıtlanmamış**.
- **Kopan bağlantı** kendiliğinden kurulur ama cihaz izleyen olarak döner; kontrolü **Kontrolü buraya al** ile siz alırsınız. SD karttan kesimde
  alan sensörü yoksa ve 30 saniye içinde kimse kontrolü almazsa makine o parçanın sonunda bekler.

## Yeni sürümler

Uygulama günde bir kez GitHub'daki sürümlere bakar. Yenisi çıkınca haber verir; **Sistem** sayfasının en üstünden indirilir ve kurulur. Siz basmadan hiçbir şey
inmez ve kurulmaz. Kurulurken uygulama kapanıp yeniden açılır, bu yüzden makine hareket ederken kurulamaz.

- **Linux (deb, rpm, Arch):** parolayı sistem sorar. Parola penceresi açılamıyorsa uygulama, terminalde çalıştırılacak komutu yazar.
- **Android:** ilk seferde Android bu uygulamanın kurulum yapmasına izin ister, sonra her sürümde kurulumu sorar.
- **Deneme sürümleri de:** daha erken çıkan, hatalı olabilen sürümleri de gösterir.
- **Kapatma:** "Yeni sürümlere bak". Elle bakmak için "Şimdi bak".

Tarayıcı sürümü makineyle birlikte güncellenir. Kaynaktan derlenen ya da bizim paketimizden kurulmayan uygulama kendini güncelleyemez, bunu yazar.

## Makinenin yanındaki bilgisayar

Kart USB ile ekransız bir bilgisayara (ör. Raspberry Pi) takılıysa oraya `steels-plazma-web` paketi kurulur; arayüz ağdaki telefon ve bilgisayarların
tarayıcısında açılır, port 7717. Bu paket kendini güncellemez.

```sh
sudo systemctl enable --now steels-plazma-web
sudo steels-plazma-web pair        # adres, QR kodu ve eşleştirme kodu; yeni cihaza 2 dakika izin verir
sudo steels-plazma-web list        # eşleşmiş cihazlar; atmak için: remove 2
```

Windows'ta başlat menüsündeki **Steels Plazma Web** aynısını bir pencerede açar; pencere kapanınca durur.

## Log dosyası

Bir şey ters gittiğinde (hata, donma, yanlış kesim, çökme) nedeni buradan bulunur. Sistem > Kayıt > **Log dosyası** satırındaki
"Dosyaya yaz" düğmesi bütün log'u tek dosyaya yazar. Uygulama açılmıyorsa dosya elle alınır:

| | Yeri |
|---|---|
| Linux | `~/.local/share/sts-plazma/sts.log` |
| Windows | `%APPDATA%\sts-plazma\sts.log` |
| macOS | `~/Library/Application Support/sts-plazma/sts.log` |
| Android | yalnızca düğmeyle, İndirilenler klasörüne |
| Tarayıcı | dosya yok, sayfa açık kaldıkça son 20.000 satır; çökerse son 1.000 satır bir sonraki açılışa kalır |

- **İçindekiler:** uygulamanın sürümü ve işletim sistemi, karta giden her satır, kartın yanıtları, kopmalar, açılan dosya, kesimin ayarları ve uyarıları,
  olay günlüğü, 3 saniyeden uzun donmalar, çökmenin yeri. "ok" yanıtları yazılmaz; durum satırı bir şey değişince, hareket ederken saniyede bir,
  dururken dakikada bir yazılır.
- **Boyut:** dosya 5 MB olunca adı `sts.old.log` olur ve yenisi başlar, ikisi birlikte 10 MB'ı geçmez. Gün sınırı yoktur.
- **Yazılmayanlar:** Wi-Fi parolası, eşleştirme kodu, cihaz anahtarı, operatör PIN'i. Dosya adları ve ağ adresi yazılır.
- Disk doluysa kesim ve uygulama sürer, yalnızca log satırları eksik kalır; Sistem sayfası bunu yazar.

Son satırı `closed` olmayan bir çalışma kendisi kapanmamıştır: çökmüş, öldürülmüş ya da elektrik gitmiştir.

## Ayarlar

- **Yedek:** Ayarlar > Makine ayarları > Yedek al, karttaki bütün `$` ayarlarını bir metin dosyasına yazar. Yedek, kesim dosyası gibi açılır;
  önce farklar gösterilir, onaylanınca yalnızca onlar yazılır ve karttan okunup denetlenir.
- **Operatör PIN'i:** ayarları, güncellemeyi ve elle komutu bu cihazda kilitler; kesim, elle hareket ve DURDUR açık kalır. PIN girilince 10 dakika açılır.
  Eşleşmiş başka bir cihazı ya da USB kablosunu durdurmaz.
  Unutulursa uygulama kapatılıp ayar dosyasındaki `pin:[...]` boşaltılır, `pin:[]` kalır: Linux'ta
  `~/.local/share/sts-plazma/settings.ron`.

Firmware'in ilk açılış değerleri (`firmware/pico/grblhal/sts17_defaults.h`), sonra `$` komutlarıyla değişir:

| Ayar | Değer |
|---|---|
| `$100` X adım/mm | 271.186 |
| `$101` Y adım/mm | 263.158 |
| `$110` / `$111` en yüksek hız | 4400 / 4500 mm/dk |
| `$120` / `$121` ivme | 1000 mm/s² |
| `$3` yön tersleme | Y |
| `$8` ikiz motor yön tersleme | X (2. motoru aynalı) |
| `$14` kontrol girişi tersleme | feed hold, cycle start (acil stop NC, butonlar NO) |
| `$21` / `$22` limit / sıfır arama | kapalı (switch yok) |

## `sts` komutları

Dosyalar için tek satırlık komutlar; makineyi uygulama yönetir. `sts` tek başına komutları listeler.
Kurma: [building.md](building.md#sts-komutunu-kurma).

```sh
sts info parca.mpg                     # özet ve uyarılar
sts convert parca.mpg -o parca.nc      # G-code'a çevirme; uyarıları ekrana yazar, kesilemeyecek dosyayı çevirmez
sts plate 100,50 898.9,91.87           # iki kenar noktası ya da dört köşe (makine koordinatı, mm)
```

## Kafa kartı (isteğe bağlı)

İkinci Pico 2, torcun yanındaki işleri yönetir: sacı bulur, torcu delme yüksekliğine getirir, yakar, ark geçince ana karta "hazır" der,
kesim başlayınca kesim yüksekliğine iner, sönünce kaldırır. Bağlantısı: [pins/head-pico.md](pins/head-pico.md).
**Plazma kaynağına giden iki hat (tetik ve ark tamam) yalıtılmadan bağlanmaz.**

Açmak için: Ayarlar > Kafa kartı > "Kafa kartı takılı" (`$450=1`). Kapalıyken torcu ana kart doğrudan yakar.
Yükseklikler, adım/mm ve hız aynı listede (`$451`-`$455`). Plazma kaynağının "ark tamam" çıkışı yoksa `$456=0`: kart yarım saniye bekleyip
arkın geçtiğini varsayar, arkın söndüğünü anlayamaz.

Kart sac bulamazsa, ark geçmezse ya da kesimde sönerse, torç bir yere çarparsa ya da kablosu koparsa torcu kendisi söndürür ve makine
durur; neden ekranda yazar.

## Ağ kartı (isteğe bağlı)

ESP32-C6 (16 MB) ve W5500 Ethernet çipi, ana Pico'ya iki telle bağlanır. Bağlantısı: [pins/esp32.md](pins/esp32.md).

- **Bağlanma:** aynı ağdaki cihaz `sts17.local` yazar ya da etiketteki QR'ı okutur. İlk seferde makinedeki eşleştir düğmesine basılır, 2 dakika içinde etiketteki kod girilir.
  QR kodu da taşır, onunla açılan sayfada kod yazılmaz. Kod önce girilirse uygulama düğmeyi 5 dakika bekler, "Vazgeç" ile bırakılır. Uygulamada QR'daki adres kod kutusuna olduğu gibi yapıştırılabilir.
- **Wi-Fi:** Sistem > Makinenin ağı'ndan ayarlanır. Kablo da ayarlı Wi-Fi da yoksa kart kendi ağını açar: adı `STS17-XXXX`, parolası etiketteki kod (çizgileriyle).
- **İzleyen cihaz** konumu, torcu, alarmları ve kesilen izi canlı görür, yalnız durdurabilir. Dosya yöneten cihazda olduğu için kesilecek yol ve kalan süre görünmez.
- **Işık:** sürekli yanıyorsa bağlı cihaz var, yavaş yanıp sönüyorsa yok, hızlıysa eşleştirme açık.
- **USB önceliklidir:** ana Pico'nun USB portunu bir uygulama açınca, makine boştaysa yönetim ona geçer. Ağdakiler izler ve durdurabilir.
- **Ağ kartı susarsa** elle hareket hemen durur. SD karttan kesim 30 saniye sonra, torcun söndüğü ilk yerde beklemeye geçer; alan sensörü takılıysa sürer.
- **Pico donarsa** ağ kartı onu 12 saniye sonra RUN hattından bir kez yeniden başlatır; DURDUR'a basılırsa beklemez. SD karttan keserken ve USB'den yönetilirken kendiliğinden karışmaz.
- **Cihaz atma:** Sistem > Eşleşmiş cihazlar'da, kontrol sizdeyken. Bilgisayardaki eşinde (`sts net-card`, `cargo sts dev web`) çalışırken terminale `list` yazınca cihazlar numarayla
  listelenir, `remove 2` ikincisini atar, boş Enter eşleştirmeyi açar. Atılan cihazın bağlantısı hemen kapanır. O sırada makineyi yürütüyorsa önce sorar; ikinci kez yazılınca
  makine torç kapalı durur. SD karttan kesim sürer.
- **Etiket:** kart açılınca kodu ve QR adresini kendi USB'sinden yazar (`espflash monitor`).
