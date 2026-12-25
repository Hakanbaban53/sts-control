# Uzaktan kontrol ve güncelleme planı (5. taslak, 22 Aralık 2026)

Bu bir plandır ve gerçek kartta hiçbir şey denenmedi. Kod parça parça yazılıyor; yazılanlar `CHANGELOG.md`'de.

## Bu taslakta değişenler
- Her kesimden önce basılan hazır düğmesi yok. Makine tamamen uzaktan başlar.
- Ağ kartının yazılımı tek bir üreticinin SDK'sına bağlı değil. Önerilen çip ESP32-S3 yerine ESP32-C6.
- Güncelleme sistemi eklendi: tek paket, model kilidi, yarıda kalınca eskiye dönme.
- Bağlantı kopunca ne olacağı alan sensörünün durumuna bağlandı. Test makinesinde sensör kapalı başlar.
- Yapım modu anahtarı yazılıma alındı, kartta fiziksel anahtar yok.
- Pico'larda Wi-Fi ve Bluetooth yok, yalnızca kablo.
- Güncelleme imzaları, kurulum denetimi ve hata adımları ayrıntılandı.

## Parçalar
| Parça | Görevi |
|---|---|
| Ana Pico (grblHAL) | X/Y hareketi, SD karttaki dosyayı kesme, acil stop |
| Kafa Pico | Torç, torcu indirip kaldıran motor, ark kontrolü |
| Ağ kartı (ESP32-C6, 16 MB, dış anten soketli) | Ağ, web arayüzünü dağıtma, eşleştirme, kontrol sırası, güncelleme |
| W5500 + RJ45 | Kablolu ağ (Ethernet) |
| Telefon, tablet, bilgisayar | Arayüzün çalıştığı yer |

## Bağlantı yolları
1. **USB kablo:** Bilgisayar doğrudan ana Pico'ya bağlanır, ağ kartı gerekmez.
2. **Tarayıcı:** Makinenin adresi açılır, arayüz tarayıcıya iner ve orada çalışır.
3. **Uygulama:** Android ya da masaüstü uygulaması makineyi ağda kendisi bulur.

Ethernet önce gelir, Wi-Fi yedektir, modem yoksa makine kendi Wi-Fi ağını açar. Makine ağda `sts17.local` adıyla görünür. Makine internete açılmaz.

**Pico'lara kablosuz erişim yoktur.** Firmware'leri Wi-Fi ve Bluetooth kodu olmadan derlenir. Uzaktan gelen her komut önce ağ kartına ulaşır, oradan ana Pico'ya kabloyla geçer. Bu yüzden kablosuz çipi olmayan düz Pico 2 de yeter.

## Eşleştirme
Kasada QR etiketi durur. Makinedeki **eşleştir** düğmesine basılır, 2 dakika içinde QR okutulur, cihaza ad verilir. Cihaz kendi anahtarını alır, bir daha sorulmaz. Bu düğme yalnızca yeni cihaz eklerken gerekir, kesimle ilgisi yoktur. Eşleşmiş cihazlar Ayarlar'da listelenir ve silinir. Tarayıcı bağlantısı yerel ağda HTTPS olmadan çalışacağı için en sağlam yol uygulamadır.

## Kontrol sırası
| Durum | Ne görür | Ne yapabilir |
|---|---|---|
| Kontrol sende | Tam arayüz | Her şey |
| Kontrol başkasında | Canlı izleme, kilitli düğmeler, kimde olduğu | DURDUR, "Kontrolü buraya al" |
| Kontrol boşta | Kilitli arayüz | "Kontrolü al" |

- SD kart takılıysa dosyanın tamamı önce karta yazılır, makine kendisi keser: kontrol geçince, uygulama kapanınca ya da kablo çıkınca kesim durmaz.
- SD kart yoksa satırları yöneten cihaz gönderir. Bu durumda kontrolü almak kesimi durdurur, önce sorulur.
- Elle hareket sürüyorsa kontrol geçmeden önce o durur.
- USB'deki bilgisayar ile ağ kartı aynı anda bağlıysa USB önceliklidir: yöneten tektir, diğeri izler. USB'ye geçiş yalnızca makine boştayken olur. DURDUR iki taraftan da çalışır.

## Hazır düğmesinin yerine geçen korumalar
1. **Uygulamada bilinçli başlatma:** Kısa bir kontrol listesi, sonra 2 saniye basılı tutma. Yanlışlıkla dokununca başlamaz.
2. **Makinede uyarı:** İlk hareketten önce 10 saniye siren ve yanıp sönen ışık. Bu sürede her cihazdan ve acil stoptan iptal edilir.
3. **Makine başındaki kişi üstündür:** Acil stop basılıyken uzaktan hiçbir şey başlamaz ve uzaktan açılamaz. Makinede çalışan kişi onu basılı bırakarak uzaktan kontrolü kapatır.
4. **Alan sensörü:** Makinenin çevresini izleyen sensör (ışık perdesi, tarayıcı ya da kapı) için bir giriş. Biri alandayken kesim başlamaz, kesim sırasında girerse hareket durur ve torç söner. Ayrıntısı aşağıda.
5. **Kamera:** Ayrı bir ağ kamerasının görüntüsü arayüzde gösterilebilir. Sonraki aşama.
6. **Bağlantı kopması:** Alan sensörü açıksa iş sonuna kadar kesilir. Sensör kapalıysa makine 30 saniye bekler, elindeki parçayı bitirir ve durur. Süreyi ana Pico sayar, böylece ağ kartı kilitlense de çalışır. Elle hareket her durumda hemen durur.

### Alan sensörü ve yapım modu
| | Sensör açık | Yapım modu (sensör kapalı) |
|---|---|---|
| Kesim başlatma | Alan boşsa | Serbest, siren ve ışık yine çalışır |
| Biri alana girerse | Hareket durur, torç söner | Makine fark etmez |
| Bağlantı koparsa | İş sonuna kadar kesilir | 30 saniye sonra, parça bitince durur |
| Ark sönerse | Durur | Durur |

- **Şu anki test makinesi yapım modunda başlar.** Sensör takılı olmadan çalışır.
- Yapım modu ana Pico'da bir yazılım ayarıdır, kart kapanınca unutulmaz.
- Yalnızca bilgisayar **USB kablosuyla doğrudan ana Pico'ya bağlıyken** değiştirilir. Ağ kartından gelen değiştirme isteğini Pico reddeder. Telefonda ve tarayıcıda yalnızca durumu görünür.
- Test kartında sensör yalnızca Pico'ya bağlıdır, böylece yazılımdan kapatılabilir.
- Yapım modundayken uygulamada her ekranda "Yapım modu: alan sensörü kapalı" şeridi görünür, makinenin ışığı da farklı yanar. Bu mod kesim kaydına da yazılır.
- Ayar yalnızca makine boştayken değişir.
- Acil stop iki modda da aynı çalışır.

### Satışa giden makinede
- Üretimde kart kimliğine "satış" işareti bir kez yazılır ve geri alınamaz. Bu işaret varsa yapım modu açılamaz, USB ile bağlanılsa bile.
- Satış firmware'inde yapım modu kodu hiç bulunmaz. Test firmware'i satış kartına kurulmaz.
- Sensör hattı satış kartında bir lehim köprüsüyle torç tetiğini doğrudan da keser. Böylece kural yalnızca yazılıma kalmaz.
- Sensörün hattı normalde kapalıdır. Sensör takılı değilse, kablosu koptuysa ya da bozulduysa alan dolu sayılır ve kesim başlamaz.
- Her açılışta sensör denenir, bir kez kesilip geri gelmeden ilk kesime izin verilmez.
- Bakım için torç kapalıyken elle hareket edilebilir, torç yakılamaz.
- Güncelleme bu işareti değiştiremez.

### Kalan risk
Bu önlemler hazır düğmesinin yerini tam tutmaz. Yapım modunda uygulamadaki kişi makinenin yanında biri olduğunu bilemez. Yangını, düşen parçayı ya da sıkışan sacı da kimse görmeyebilir. Bu yüzden yapım modundaki bütün kesimlerde makinenin başında biri olmalı. Alan sensörü yangını görmez, bu risk satılan makinede de kalır.

### Makine satılacaksa
AB'nin yeni makine yönetmeliği (2023/1230) 20 Ocak 2027'de zorunlu oluyor. Operatör tehlikeli bölgede kimse olmadığını göremiyorsa ve sistem de bunu engellemiyorsa, makine başlamadan önce sesli ya da ışıklı uyarı istiyor (Ek III, 1.2.2). Kablosuz bağlantı kopunca tehlike doğmamasını da istiyor (1.2.1). Türkiye'deki karşılığı 16 Ekim 2026'da Resmî Gazete'de yayımlandı, metnini açamadım. Alan sensörü bu isteği karşılamak içindir, tek başına yeterli olduğu denetlenmedi. Sensörün güvenlik sınıfına ve yerine satıştan önce bir uygunluk uzmanı bakmalı.

## Üretici SDK'sına bağlı kalmamak
Ağ kartının yazılımı Rust ile iki katmanda yazılır.

| Ortak kod (kart değişince aynı kalır) | Karta özel ince katman |
|---|---|
| Kontrol sırası ve kilit | Açılış, saat ayarı, pinler |
| Eşleştirme ve cihaz anahtarları | Wi-Fi radyosu |
| Web sunucusu, canlı bağlantı, web dosyaları | Belleğe yazma ve sürümler arası geçiş |
| Güncelleme paketi, imza ve model denetimi | |
| Pico ile konuşma, Ethernet (W5500) | |

- **Denendi:** Ortak katmanın kullanacağı kütüphaneler (ağ, web sunucusu, W5500, imza) aynı ayarlarla üç hedefte hatasız derleme denetiminden geçti: ESP32-C6'nın işlemcisi, Pico 2 ve bilgisayar. Yazılım `firmware/net-card`'de, bir kartta çalıştırılmadı. Kuralları ve ana Pico'ya giden hattı sanal tezgahta asıl firmware ile denendi.
- **Neden C6:** ESP32-S3 için Rust'ın Espressif'in değiştirdiği sürümü gerekiyor. C6 standart Rust ile derleniyor. Dış anten soketli 16 MB modeli var: ESP32-C6-WROOM-1U-N16.
- **Bağımlılığın bittiği yer:** Wi-Fi sürücüsünün içi Espressif'in kapalı kodudur, ondan kaçış yok. Ethernet W5500 üzerinden gittiği için kart değişse de aynı kalır.
- **Kendi kartınızı yaparsanız:** Yalnızca ince katman yeniden yazılır. Wi-Fi'dan vazgeçilirse ağ kartı üçüncü bir Pico 2 bile olabilir.
- **Açılış programı:** Bozuk sürümden eskiye dönme özelliği ESP32'nin hazır açılış programında (bootloader) kapalı geliyor. Dönüşü şimdilik yazılımın kendisi yapar: onaylanmamış sürüm ikinci kez açılırsa eskisine geçer. Hiç açılmayan bir sürüm için açılış programı Espressif'in araçlarıyla bir kez derlenmelidir.
- **Bedeli:** Hazır ESP32 örnekleri doğrudan kullanılamaz, ilk yazım daha uzun sürer. Wi-Fi kütüphanesinin 1.0 sürümü henüz aday aşamasında.
- **Pico tarafı:** grblHAL Pico dışında başka işlemcilerde de çalışıyor, ama pin haritası ve kendi eklentimiz yeni karta uyarlanır.

## Güncelleme sistemi
### Tek paket
Her model için tek dosya çıkar, örneğin `sts17-1.4.0`. İçinde ana Pico, kafa Pico, ağ kartı ve web arayüzü birlikte bulunur. Böylece parçaların sürümleri birbirinden ayrı düşmez.

### Model karışmasın
Android'de her güncelleme paketi hangi cihaza ait olduğunu yazar ve başka cihaza kurulmaz. Aynı düzen burada da olur.
- Her karta üretimde bir kimlik yazılır: model (`sts17`), kart sürümü (`r1`), görevi (ana, kafa, ağ), türü (test ya da satış).
- Paket aynı bilgileri taşır ve imzalanır.
- Uygulama, ağ kartı ve Pico ayrı ayrı denetler. Model, görev ya da imza tutmazsa kurulmaz. "Yine de kur" seçeneği olmaz.
- Güncellemeler modele göre ayrı listede durur. sts17 yalnızca sts17 listesini görür.
- Uygulama tektir, bağlandığı makinenin modeline göre açılır. Yeni model gelince yeni uygulama gerekmez.

Başka modelin `.sts` paketi bugün de kurulmuyor. USB'den elle seçilen `.uf2` dosyasında uygulama şimdilik yalnızca uyarıyor, bu da engele dönüşecek.

### Sürümlerin uyumu
| Durum | Ne olur |
|---|---|
| Tarayıcı | Arayüz makineden geldiği için her zaman uyumludur |
| Uygulama makineden yeni | Eski makineyi de yönetir, güncelleme önerir |
| Uygulama makineden çok eski | Yalnızca izleme ve DURDUR, "uygulamayı güncelle" der |
| Kartların paket sürümü farklı | Kesim başlamaz, paket yeniden kurulur |

### İmzalar
Beş ayrı anahtar olur, biri ötekinin yerine geçmez.

| Anahtar | Ne imzalar | Nerede durur |
|---|---|---|
| Yayın | Satış ve test makinelerine giden paketler | Yalnızca sizin bilgisayarınızda, parola korumalı |
| Yedek | Yayın anahtarı kaybolur ya da çalınırsa onun yerine geçer | Çevrimdışı, iki ayrı yerde (ör. iki ayrı kişide) |
| Test | Geliştirme sürümleri | Geliştirme bilgisayarında. Satış makinesi kabul etmez |
| Uygulama | Masaüstü ve telefon uygulamasının sürümleri. Kartlar bunu kabul etmez | GitHub'da (gizli değer) ve yedeği sizde: [releasing.md](releasing.md) |
| Android | Uygulamanın APK'sı | Uygulama anahtarıyla aynı yerde |

- Makinede yalnızca **açık anahtarlar** bulunur (yayın ve yedek). Bunlarla imza denetlenir ama yeni imza atılamaz, makineyi açan biri anahtarınızı ele geçiremez.
- Kart paketinin imzası GitHub'da atılmaz. GitHub paketi derler, siz indirip kendi bilgisayarınızda imzalarsınız. Hesap ele geçirilse bile kartlara sahte güncelleme çıkamaz. Bedeli, her sürümde elle bir adım.
- **Yayın anahtarı çalınırsa:** Yedek anahtarla imzalı bir paket eskisini iptal eder ve yenisini tanıtır.
- **İkisi de kaybolursa:** Uzaktan güncelleme biter, makinelere USB ile tek tek gidilir. Bu yüzden yedek şart.
- **Eski sürüme dönme:** Bir önceki sürüme dönülebilir. Güvenlik açığı kapatan sürümde sayaç artar, sayacı düşük paket artık kurulmaz.

### Çipin kendi kilidi (yalnızca satışta)
Yukarıdaki denetim yazılımdadır, USB ile elle yükleyen birini durdurmaz. Pico 2 ve ESP32-C6 yalnızca sizin imzaladığınız yazılımı açacak biçimde kilitlenebilir.
- Bu kilit **geri alınamaz**. Anahtar kaybolursa o karta bir daha yazılım yüklenemez.
- İki çip farklı imza türü ister, paketi hazırlayan araç ikisini de üretir. ESP32-C6 en çok üç anahtar saklar, yayın ve yedek ikisi de yazılır.
- Test kartlarında açılmaz. Satışta da ancak imza ve yedekleme düzeni birkaç gerçek güncellemede sınandıktan sonra açılır.

### Kurulum adımları
1. **İndirme:** Uygulama yeni sürümü görür ve indirir. Makine internete çıkmaz. Yarım kalırsa kaldığı yerden sürer.
2. **Paket denetimi:** İmza, model, kart sürümü, tür (test ya da satış), sayaç ve her parçanın özeti (SHA-256). Biri tutmazsa hiçbir şey yazılmaz.
3. **Hazırlık:** Makine boşta, torç kapalı, motorlar duruyor, acil stop basılı değil. Makine ayarlarının yedeği alınır. Kontrolü elinde tutan kişi onaylar.
4. **Yazma:** Üç kart da yeni sürümü yedek bölüme yazar. Yazılan yer geri okunup özeti karşılaştırılır. Çalışan sürüme dokunulmaz.
5. **Deneme açılışı:** Sıra kafa Pico, ana Pico, ağ kartıdır. Üçü de yazılmadan hiçbiri yeni sürüme geçmez.
6. **Kendini denetleme:** Aşağıdaki listeyi geçen sürüm kalıcı olur.
7. **Kayıt:** Eski ve yeni sürüm, tarih, onaylayan cihaz ve sonuç saklanır.

| Kart | Kalıcı olmadan önce neyi denetler |
|---|---|
| Kafa Pico | Torç çıkışı kapalı, sensörler okunuyor, ana Pico ile konuşuyor |
| Ana Pico | Ayarlar okundu, acil stop ve SD kart görülüyor, kafa ve ağ kartıyla konuşuyor |
| Ağ kartı | Ağ açıldı, web dosyalarının özeti doğru, ana Pico ile konuşuyor |
| Hepsi | Paket sürümü üçünde de aynı |

Torç hattındaki direnç, kartlar yeniden başlarken de torcu kapalı tutar.

### Hata olunca
| Ne oldu | Makine ne yapar | Kullanıcı ne görür |
|---|---|---|
| İndirme koptu | Kaldığı yerden sürer | "İndirme sürüyor" |
| İmza ya da model tutmadı | Paketi siler, hiçbir şey yazmaz | "Bu paket bu makineye ait değil" ya da "imza geçersiz" |
| Yazma hatası | 3 kez dener, olmazsa vazgeçer. Eski sürüm çalışmayı sürdürür | "Kurulamadı, eski sürümdesiniz" |
| Yazarken elektrik gitti | Eski sürümle açılır, yarım bölümü siler | "Güncelleme yarım kaldı, yeniden deneyin" |
| Yeni sürüm açılmadı ya da dondu | Pico yaklaşık 17 saniyede, ağ kartı yeniden başlayınca eskiye döner | "Yeni sürüm açılmadı, eskiye dönüldü" |
| Bir kart geçti, öteki geçemedi | Üçü de önceki pakete döner, ayarlar yedekten gelir | Hangi kartın geçemediği |
| Geri dönüş de tutmadı | Kesim kilitli kalır, yalnızca izleme ve kurtarma açık | "Kurtarma gerekli" ve USB adımları |
| Kartın iki bölümü de bozuk | Pico USB yükleme moduna geçer | Masaüstü uygulaması kartı tanır ve paketi yükler |

- Başarısız olan sürüm o makineye bir daha kendiliğinden önerilmez.
- Sürümler tutmadıkça kesim ve torç kilitlidir. DURDUR ve acil stop her durumda çalışır.
- Hata kaydı tek düğmeyle dosya olarak alınır, size gönderilebilir.
- Ağ kartı yanıt vermeyen Pico'yu yeniden başlatabilsin diye iki Pico'nun da reset (RUN) hattı ağ kartına bağlanır. SD karttan keserken kendiliğinden kullanılmaz; DURDUR'a basılır da kart yanıt vermezse kullanılır.

### Çözülecek ve denenecek işler
- grblHAL ayarlarını bellekte sabit bir yere yazıyor, iki bölümlü düzende bu yer ayarlanmalı. Firmware yaklaşık 300 KB, Pico 2'nin 4 MB belleğinde iki kopyaya bol yer var.
- Kalıcı olmuş bir sürümden topluca geri dönme, Pico'da ayrıca yazılıp denenmeli.
- Her adımda elektrik kesilerek deneme yapılmalı, her hata satırı en az bir kez gerçek kartta görülmeli.

### Uygulamanın güncellemesi
- **Web:** Makine paketiyle birlikte gelir.
- **Masaüstü ve Android:** Uygulama yeni sürümü kendi bulur, indirir ve kurar (yapıldı; imza anahtarları konunca açılır: [releasing.md](releasing.md)). Android'de kurulumu kullanıcı onaylar. Google 2027'de geliştirici doğrulamasını bütün ülkelere yayıyor, mağaza dışından dağıtım için kayıt olmak gerekebilir.
- **Dağıtım yeri:** Bu deponun GitHub'daki sürümleri. Depo herkese açık olmalıdır, gizli depodaki sürümleri uygulama göremez.
- **Deneme kanalı:** `0.3.0-beta.1` gibi numaralanan sürümü yalnızca "Deneme sürümleri de" seçeneğini açanlar görür.

## Karta eklenecekler
- ESP32-C6-WROOM-1U-N16 ve kasaya çıkan anten soketi
- W5500 ve ağ için RJ45
- İki Pico'nun reset (RUN) hattı ağ kartına
- Torç hattında harici direnç, kartlar yeniden başlarken torç kapalı kalsın
- Eşleştir düğmesi ve durum ışığı
- Siren ve uyarı ışığı çıkışı
- Alan sensörü girişi (Pico'ya). Yanında bir lehim köprüsü yeri: satış kartında kapatılır, sensör torç tetiğini doğrudan da keser
- Her kartın USB'sine ve elle yükleme düğmesine kasayı açınca ulaşılabilmesi

## Yapılış sırası
1. Kontrol sırası ve kilit ekranı, bilgisayarda çalışan ağ kartı taklidiyle
2. Paket biçimi, imza ve model denetimi
3. Web sürümüne makine bağlantısı
4. Ağ kartının ince katmanı, Ethernet ve Wi-Fi
5. Pico'larda iki bölümlü güncelleme ve eskiye dönme, elektrik kesme denemeleriyle
6. Gerçek kartta torç bağlı olmadan bütün senaryolar, sonra kesim

## Kaynaklar (22 Aralık 2026'da bakıldı)
- Pico 2'de iki bölümlü güncelleme: raspberrypi/pico-examples, `pico_w/wifi/ota_update`
- Android paketinde cihaz denetimi ve iki bölümlü güncelleme: source.android.com, OTA belgeleri
- ESP32-C6 modülü, güvenli açılış ve Rust araçları: Espressif'in kendi belgeleri ve esp-hal kaynak kodu
- Pico 2 güvenli açılışı: Raspberry Pi, "Understanding RP2350's security features"
- grblHAL davranışı: grblHAL/core ve grblHAL/RP2040 kaynak kodu
- Makine yönetmeliği: 2023/1230 Ek III
