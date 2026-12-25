# Değişiklik günlüğü

## Yayımlanmadı

### Eklendi
- **Uygulama kendini günceller:** günde bir kez yeni sürüme bakar; çıkınca haber verir ve Sistem sayfasının en üstüne koyar. İndirme ve kurma düğmeyle olur, yarıda kesilen indirme kaldığı yerden sürer. Yalnızca bizim imzaladığımız ve daha yeni olan sürüm kurulur; makine hareket ederken kurulmaz, kurulurken makine hareket ettirilemez. AppImage, deb, rpm, Arch paketi, Windows kurulumları ve Android. İnternet yoksa sessizce geçer; "Yeni sürümlere bak" ile kapatılır. Deneme sürümü "Deneme" etiketiyle görünür. İmza anahtarı konana kadar kapalıdır ([docs/releasing.md](docs/releasing.md)).
- **Kurulum paketleri:** Linux için deb, rpm, Arch paketi ve AppImage, Windows için kurulum ve MSI; hem uygulama hem tarayıcı sürümü (`steels-plazma-web`), x64 ve arm64. Taşınabilir (kurulmayan) paketler kalktı. Hepsi elle başlatılan tek bir GitHub işinden çıkar (`release.yml`).
- **Tarayıcı sürümünün servisi:** ekransız bir bilgisayara (ör. Raspberry Pi) kurulunca makineyi ağdaki tarayıcılara açar, kart takılınca bağlanır. Eşleştirme: `sudo steels-plazma-web pair`.
- **Yapıştır simgesi ve menüsü:** dokunmatik ekranda eşleştirme kodu kutusunun içinde simge, her yazı kutusunda sağ tık ya da uzun basma. Telefonun tarayıcısı panoyu uygulamaya vermediği için orada küçük bir pencere açılır; kutusuna yapıştırılınca kendisi kapanır. Bilgisayarda Ctrl+V vardır, simge çıkmaz.
- **Android arka planda bağlı kalır:** bağlıyken kalıcı bir bildirim durur; makinenin durumunu, iş sürüyorsa ilerlemesini ve kalan süreyi gösterir. Başka uygulamaya geçince ya da ekran kapanınca bağlantı kopmaz. Bağlantı kesilince bildirim kalkar, kopan bağlantı 2 dakika aranır. Arkaya geçince elle hareket durur, satır satır giden kesim ve yarıda kalan "şuraya git" bekletilir; karta yazılmakta olan kesim kendiliğinden başlamaz.
- **Android'de çıkış:** bildirimdeki "Çık" ve Sistem > Uygulama'daki "Uygulamadan çık". Uygulamadaki her zaman, bildirimdeki iş sürerken önce sorar.
- **Android'de son açılanlardan silme:** bağlıyken yalnız ekran kapanır; bağlantı, bildirim ve SD karttan kesim sürer, bildirime dokununca aynı oturum açılır. Uygulamanın içindeki sanal tezgah da sürer. Bağlı değilken ya da bağlantı bitince uygulama kapanır. Önceden ekran kapanırken uygulamanın yarısı açık kalıyordu.
- **Canlı bildirim (güncel Android 16):** bağlıyken bildirim durum çubuğunda ve kilit ekranında canlı durur, kesimde yüzdesi yazar. Samsung'da geliştirici seçeneklerinden izin ister. Telefonda denenmedi, öykünücüde görüldü.
- **Kod kutusu kendisi düzeltir:** yazılanı büyük harfe çevirir ve dörderli ayırır. Kod tireli, tiresiz ya da QR'daki adresin tamamı olarak yapıştırılabilir; adres varsa makine adresi de dolar. Türkçe klavyedeki ı ve İ de 1 sayılır.
- **Terminalden cihaz listeleme ve atma:** `sts net-card` ve `cargo sts dev web` çalışırken `list` eşleşmiş cihazları, bağlı olanı ve kontrolün kimde olduğunu yazar, `remove 2` ikincisini atar. Makineyi o sırada yürüten cihaz için ikinci kez yazmak gerekir.
- **Düğmeyi bekleyerek eşleşme:** kod varken makinedeki eşleştir düğmesine henüz basılmadıysa uygulama 5 dakika bekler, basılınca kendiliğinden bağlanır. Beklerken pencere yerinde durur, "Vazgeç" ile ya da kod değiştirilerek bırakılır.
- **Log dosyası:** hata, donma, çökme ya da yanlış kesimin nedeni sonradan bulunabilsin diye kartla konuşma, kesimin ayarları, kopmalar, uyarılar ve çökmenin yeri dosyaya yazılır. Pencerede, tarayıcıda ve Android'de aynıdır, Sistem > Kayıt'tan dışa aktarılır, 10 MB'ı geçmez. Parola, eşleştirme kodu ve PIN yazılmaz. Yeri ve içeriği [docs/usage.md](docs/usage.md#log-dosyası)'de.
- **Belirgin "Dosya aç" düğmesi:** çizimin üstünde yalnız klasör simgesi ve dosya adı vardı, düğme olduğu anlaşılmıyordu. Artık adın önünde "Dosya aç" yazar. İş sürerken soluktur, basılırsa neden açılamadığını söyler.
- **Kaynaktan kurulum rehberi:** README'de üç adım, ayrıntısı [docs/building.md](docs/building.md)'de: işletim sistemine göre araçlar, bütün `cargo sts` komutları, kartların yazılımı, Android imzası, güncelleme paketi ve sık çıkan hatalar.
- **Başlat penceresinde delme beklemesi ve kesim hızı:** kesim hangi değerlerle yapılacaksa başlamadan yazar, dosyanın kendi değerleri varsa onları, birden çoksa en küçüğünü ve en büyüğünü.
- **Telefonda çekilen panel:** dik telefonda çizimin altındaki panel aşağı çekilince çizim ekranı alır, altta konum ve iş ilerlemesi tek satır kalır. Yukarı çekilince uzun listelere yer açar. Harita uygulamalarındaki gibi her yerinden tutulur: önce panel açılır, sonra içi kayar; içi en üstteyken aşağı çekilince panel iner. Başlat, Beklet ve DURDUR panelin altındadır, yerleri hiç değişmez. Alarmda ve bağlantı kopunca panel kendisi açılır. Sanal tezgahın paneli de aynı şekilde çekilir.
- **Android'de geri tuşu:** önce açık pencereyi kapatır, sonra Makine sayfasına döner, sonra uygulamayı arkaya alır. Satır satır giden kesim sürüyorsa önce sorar.
- **Sanal tezgahta ses:** motorlar hızlandıkça incelen bir uğultuyla gövdeyi titreştirir, raylar hafifçe hışırdar, ark delerken ve keserken hışırdar, düşen parça tınlar. Sesler makinenin hareketinden hesaplanır, kayıt kullanılmaz. Görünüş düğmelerinin yanındaki hoparlörle kapanır. Linux'ta derlemek için ALSA başlıkları gerekir (`alsa-lib`, `libasound2-dev`).
- **Devam noktası çizimden seçilir:** "Kaldığı yerden devam" penceresinde artık kesimin çizimi var, dokunulan yerden başlanır. Önceden pencere çizimin üstünü kapatıyordu.
- **Yarım kalan işi baştan başlatırken uyarı:** Başlat penceresi işin yarım kaldığını ve ne kadarının kesildiğini söyler.
- **Kesimde sade ekran:** kesim başlayınca kilitli sekmeler kalkar, çizim büyür. Kalan süre, bitiş saati ve kaçıncı delmede olduğu iş kartında yazar. DURDUR'un yeri değişmez.
- **Kart ayarlarının yedeği:** bütün `$` ayarları bir metin dosyasına yazılır. Yedek açılınca önce farklar gösterilir, onaydan sonra yalnızca farklı olanlar yazılır; kart kabul etmediği ayar olursa adıyla bildirilir.
- **Operatör PIN'i:** ayarları, güncellemeyi ve elle komutu bu cihazda kilitler. Kesim, elle hareket ve DURDUR açık kalır. Girilince 10 dakika açılır.
- **Olay günlüğü:** bağlantı, iş, alarm, acil stop ve ayar değişiklikleri tarih ve saatiyle saklanır, Sistem sayfasında görünür ve dosyaya yazılır.
- **Pin listeleri:** `docs/pins` altında ana Pico, kafa Pico ve ağ kartı için bağlantı listeleri; firmware'le aynı oldukları sınanır.
- **Pinleri karttan okuma:** Sistem > Kart > Pinler yüklü firmware'in pinlerini gösterir, girişlerin o anda GND'de mi boşta mı olduğunu yazar.
- **Adım/mm düzeltme:** eksen elle yürütülür, gerçek yol ölçülüp yazılır, `$100`/`$101` kendisi hesaplanır.
- **Android'de USB kablosu:** telefon ya da tablet karta OTG adaptörüyle bağlanır; kart takılınca uygulama Android'den izin ister ve kendisi bağlanır. Kesim sürerken telefonun ekranı kapanmaz. Gerçek telefonda denenmedi.
- **Paketlerde makine seçimi:** sanal tezgahlı APK ve bilgisayar paketi artık bütün makine modellerini taşır (önceden yalnız CLDMSTR-1 vardı) ve ST'S 17 ile açılır. `--machines` ile seçilir, `cargo sts machines` listeler; seçim dosya adına yazılır.
- **Android'de sanal tezgah:** `cargo sts apk --bench` tezgahı uygulamanın içine bir sayfa olarak koyar. Bilgisayarda telefon boyutunda da açılır (`cargo sts dev bench inside`). Bir telefonda (Galaxy S23 FE) denendi.
- **Ağ kartı (ESP32-C6):** makineye ağ kablosu ya da Wi-Fi ile bağlanılır, arayüzü tarayıcıya kendisi dağıtır, adı `sts17.local`. Wi-Fi, Sistem > Makinenin ağı'ndan ayarlanır; parola ağdan açık geçmez. Ağ yoksa kart kendi Wi-Fi'ını açar. USB'deki bilgisayar önceliklidir, ağdakiler izler ve durdurabilir. Ağ kartı susarsa elle hareket hemen, SD karttan kesim 30 saniye sonra torç sönünce durur. `cargo sts firmware net`; sanal tezgahta `--net`. Rehber README'de, pinler `docs/pins/esp32.md`'de. Kartta denenmedi.
- **Kafa kartı:** ikinci Pico torcu, onu indirip kaldıran motoru ve arkı yönetir: sacı bulur, delme yüksekliğinde yakar, kesimde iner, sönünce kaldırır. Sac yoksa, ark geçmez ya da sönerse, torç çarparsa ya da kablo koparsa makine durur ve neden ekranda yazar. Ayarlar > Kafa kartı'ndan açılır; sanal tezgahta denenebilir. Pinleri tek dosyada. İki kartın yazılımı sanal Pico'larda birlikte sınandı, gerçek kartta denenmedi. SD kartın CS pini 21'den 22'ye taşındı.
- **Donan kart kendiliğinden yeniden başlar:** ana kartın bekçisi torç yanarken 2 saniyede devreye girer ve torcu söndürür. Yetmezse ağ kartı ana Pico'yu ya da kafa Pico'sunu RUN hattından yeniden başlatır. Uygulama uyarır: konum sıfırlandı, iş sıfırı yeniden alınmalı.
- **Tek komutla geliştirme:** depo kökünde `cargo sts dev`. Kod değişince yalnızca değişen yer derlenip yeniden açılır; `dev bench` (`only`: yalnız tezgah), `dev web`, `test`, `firmware`, `apk`, `package` da aynı yerden. `cd app` gerekmez.
- **İngilizce ve Almanca:** pencere ve `sts` komutlarının yardımıyla çıktısı üç dilde. Dil ilk açılışta sistemden alınır, Sistem > Uygulama'dan ya da `--lang en` ile seçilir. Komut ve seçenek adları İngilizcedir (`sts info`, `sts convert --pierce`).
- **Tema sistemi izler:** Sistem, Açık, Koyu. Pencere başlığında makinenin durumu yazar; iş bitince ya da makine durunca, pencere arkadaysa görev çubuğunda dikkat çeker. İş sürerken pencere kapatılırsa ne olacağı söylenip sorulur. Uygulama simgesi eklendi.
- **Eşleştirme:** ağ üzerinden bağlanan cihaz etiketteki kodla (QR) bir kez eşleşir, sonra kendi anahtarıyla girer. Kod ve anahtar ağdan geçmez, her komut imzalanır. Eşleşen cihazlar Sistem sayfasında listelenir ve silinir.
- **Tarayıcıdan bağlanma:** ağ kartı arayüzü kendisi dağıtır; telefon QR'ı okutunca kurulum olmadan makineye bağlanır.
- **İmzalı güncelleme paketi (`.sts`):** ana kartın, kafa kartının ve ağ kartının yazılımı tek dosyada. Model, kart ve sürüm denetlenir, yedek bölüme yazılır, denenir; biri açılmazsa hepsi eskisine döner. Kafa kartına ana kart üzerinden, var olan seri hattan gider. `sts package` hazırlar ve imzalar. Pico tarafı bilgisayardaki derlemeyle sınandı, gerçek kartta denenmedi.
- Sanal tezgahta sacın boyu, eni, kalınlığı, yeri ve açısı değiştirdikçe uygulanır; yeri ve açısı değişince sac kesikleriyle birlikte kayar.
- **Plaka:** köşeler hangi sırayla kaydedilirse kaydedilsin kabul edilir; iki köşe açıyı bulur, üçüncüsü sacı da ölçer. Elle hareket tuşları plaka sayfasında da var.
- **Sanal tezgah (`sts-bench`):** asıl firmware bilgisayarda çalışır, 3B makine onun adımlarıyla yürür, sacı keser, parça düşer. Uygulama "Sanal tezgah" bağlantısıyla gerçek karta bağlanır gibi bağlanır; ayrı bir programdır, bağlantı listesinde açıkken ya da paketin içindeyse görünür. Acil stop, kablo çekme, elektrik kesme, ark sönmesi, motor sıkışması ve alana giren kişi düğmeyle denenir. Yeni firmware dosyası seçilip denenebilir. Ekransız çalışıp sonucu yazan hızlı kipi de var.
- **Makine modelleri:** ST'S 17 ve CLDMSTR-1; ST'S 17 kendi çizimiyle görünür, içindeki hazır parçaların (motor, ray, torç, kaynak makinesi) yerinde basit şekiller durur. SolidWorks montajı da doğrudan okunur. Yeni model bir dosyadır; çizim güncellenince yalnızca dosyası değişir. Motor, torç ve köprü adlarından tanınır (`sim/machines/template.toml`), tanınmayan parça ekranda tıklanıp işaretlenir.
- **Yeni makine için başlangıç dosyası ve rehber:** `sim/machines/new-machine.toml.example` ve `sim/machines/AGENTS.md`. `--parts` çizimde hangi parçanın tanınmadığını yazar; bozuk model dosyası artık sessizce listeden düşmez, nedeni yazılır.
- **Hareket kaydı:** Sistem > Kayıt'tan başlatılır, makinenin konumunu, torcunu ve alarmlarını dosyaya yazar; sanal tezgah bunu oynatır.
- **Kesim SD karttan:** kart takılıysa Başlat dosyanın tamamını önce karta yazar (`CUT.NC`, her kesimde üzerine yazılır), sonra makine kendisi keser. Uygulama kapanınca, kablo çıkınca ya da kontrol başka cihaza geçince kesim sürer. Kart yoksa satırlar eskisi gibi tek tek gider. Onay penceresindeki "SD karttan kes" ile kapatılır. Gerçek kartta denenmedi.
- **Kilitlerin tek listesi:** hangi işin ne zaman kapalı olduğu `sts-core/src/app/rules.rs` tablosundadır; ekranda ayarların yanında "Bu cihazda" ya da "Kartta" yazar, kapalı olanın nedeni görünür.
- Firmware güncelleme yalnızca USB'den: ağdan gelen `$UF2` ve `$DFU` kart tarafında da reddedilir.
- **Kontrol sırası (ağ kartı için):** makineyi aynı anda tek cihaz yönetir, diğerleri izler. İzleyen cihaz "Kontrolü buraya al" ile devralır; karşı cihaz satır satır kesiyorsa önce sorulur ve kesim durdurulur, karta dosya yüklenirken alınmaz, SD karttan kesim devralınca sürer. DURDUR her cihazda çalışır. Yöneten cihaz 3 sn susarsa iş güvenle durur. Çekirdek `sts-gate`, donanımdan bağımsızdır.
- `sts net-card`: ağ kartının bilgisayardaki eşi. Kart gelmeden iki uygulamayı aynı makineye bağlayıp denemek için.
- **Bilgisayardan kabloyla kullanım:** uygulama açılınca USB'deki tek karta kendiliğinden bağlanır (Sistem > Uygulama'dan kapatılır). Bağlantı penceresi kartı adıyla gösterir, boş kartı ve yükleme modundaki kartı ayırt eder. Port açılamazsa nedeni ve çözümü yazar.
- **Eksik parça hata değil:** kafa kartı, alan sensörü, ağ kartı ve SD yuvası olmadan da çalışır; Sistem sayfasındaki "Parçalar" neyin takılı olmadığını ve ne anlama geldiğini söyler. Firmware bunu `$I` ile bildirir.
- Acil stop butonu takılı değilse uyarı, masada denemek için hangi iki pinin birleştirileceğini yazar.
- `cargo sts package --bench` sanal tezgahı da pakete koyar. Ekran kartı sürücüsü bir çizim yolunu açamazsa öteki denenir.
- `sim/pico/bridge.mjs`: sanal Pico'daki asıl firmware'e uygulamadan bağlanma.
- **Karttaki dosyayı önizleme:** SD sekmesinde "Önizle", dosyayı karttan okuyup çizer (`$F<=`); kesim onayı, ekrandaki işle aynı olup olmadığını söyler. Komutun firmware'de olduğu sanal Pico'da görüldü, dosya okuma yalnızca uygulamanın sanal makinesinde sınandı.
- **Bağlantı koptu uyarısı:** kart 8 sn susarsa (Wi-Fi kopması) ya da kablo çıkarsa kırmızı kutu ve "Yeniden bağlan" düğmesi. Kart bu arada yeniden başladıysa iş sıfırını yeniden almanızı ister.
- **DURDUR her sayfada:** makine çalışırken Ayarlar ve Sistem'de üst çubukta; Esc yazı alanındayken ve pencere açıkken de durdurur.
- Kalan süre makinenin kendi hız ve ivme ayarlarıyla hesaplanır. Kartın reddettiği komut ekranda bildirilir.
- **SD kart sekmesi:** karttaki dosyaları listeler, seçtirir, keser ve siler; açık işi (yerleşim ve plaka hizalaması uygulanmış) karta yükler. Kesme, silme ve aynı adın üzerine yazma onay ister. Yükleme ve karttan kesim ilerlemesi her ekranda görünür. Sanal makinede sınandı, gerçek kartta denenmedi.
- **Önizlemede delme noktaları ayrı:** torcun yandığı yer küçük camgöbeği nokta, kesim turuncu, kesilen iz yeşil, boşta geçiş soluk gri. Büyük konturlarda kesim yönü oku. Açıklama yalnızca ekranda olan renkleri gösterir.
- Ana düğme duruma göre değişir: Bağlan, Dosya aç, Başlat. Telefonda iş ilerlemesi ve kesim hızı artık görünür.
- **Telefon, tablet, kare ekran ve Android:** arayüz ekran boyuna göre düzen değiştirir. Telefonda alt çubukta Başlat/Beklet/DURDUR, sekmeler (Elle, İş, SD, Plaka, Konsol). Android uygulaması `sts-android` (eframe yerel uygulama).
- **Yeni görünüm:** Inter yazı tipi, Phosphor simgeleri, kenarlık yerine ince halka gölgeler, eşit genişlikte rakamlı konum göstergesi, liste biçiminde ayarlar. Pencereler telefonda alttan açılır. Makine ayarları gruplu; 0/1 ayarlar anahtar, değişen satırda "Yaz" düğmesi.
- **Plaka hizalama:** 2 kenar noktası ya da 4 köşeden sacın açısı hesaplanır, iş döndürülür, ilk nokta sıfır olur; 4 köşede sac ölçüsü ve sığma denetimi. Arayüzde Plaka sekmesi, komutlarda `sts plate` ve `--point`.
- **Kaldığı yerden devam:** ilerleme diske yazılır; açılışta "Yarım kalan iş" ile torç kapalı yaklaşıp yeniden delerek sürer. Önizlemeden istenen noktadan başlatma.
- **SD kart (isteğe bağlı):** iş karta YMODEM ile yüklenip oradan kesilir, ilerleme durum satırından izlenir. Pinler 22/26/27/28. Sanal Pico'da önyükleme ve komutlar sınandı; kartla gerçek kartta denenmedi.
- **İş öncesi denetim:** hız, tabla sınırı, delme süresi ve sac dışına taşma uyarıları; çerçeve (sınır turu), kuru çalıştırma, ayna/90°/sıfıra yaslama.
- **Sayaçlar ve kesim tablosu:** delme sayısı, ark süresi, kesim mesafesi; sac kalınlığına göre hız/delme tablosu.
- **Basılı tutarak elle hareket**, uygulama içi dosya seçici, MDI ve G-code listesi.

### Güvenlik
- Ağdan gelen `$UF2` ve `$DFU` boşluklu ya da değerli yazılınca (`$ UF2`, `$UF2=1`) da reddedilir; önceden eşleşmiş bir cihaz kartı böyle yükleme moduna sokabiliyordu.
- **Bekletmede torç söner**, devamda yeniden yanar (grblHAL varsayılanında torç açık kalıyordu). Firmware eklentisi `my_plugin.c`.
- **Akış durursa torç söner:** makine duruyorken torç 4 sn açık kalırsa söner ve reset atılır. Delme beklemesi en çok 3.5 sn.

### Düzeltildi
- **Android'de açılırken kapanma:** uygulama açılırken, ilk ekranı gelmeden telefon döner ya da teması değişirse uygulama sessizce kapanıyordu.
- **SteelsCAM V0.1.3'ün kimi MPG dosyaları kesilemiyordu:** program eksi sıfırı `+-0` diye yazıyor, okuyucu o hareketi okunamadı sayıp işi başlatmıyordu. Artık sıfır olarak okunur.
- **Parça adı `X9` gibi başlayan ESSI, `.nc` ya da `.txt` uzantısıyla açılınca G-code sanılıyordu.**
- **MPG okuyucusu baştan yazıldı:** kuralları ISO 6582'den, Hypertherm'in herkese açık programlama kılavuzundan ve örnek dosyalardan. Dosya açmak yaklaşık üçte bir daha hızlı ve yarı bellekle.
- **Karttan iki dosya üst üste okununca yanlış çizim:** büyük bir dosya önizlenirken başka dosyanın "Karttan kes"ine basılınca ilk dosyanın kalanı ikincinin adıyla çiziliyor, "Önizlemede gördüğünüz iş kesilecek" diye soruluyordu. Artık okuma bitene kadar başka okuma, yükleme ve kesim başlamaz, düğmeler soluktur.
- **Okunamayan torç söndürme satırı:** dosyada `M5` satırı bozuksa yalnız uyarı çıkıyordu ve kesim başlatılabiliyordu; torç bir sonraki parçaya kadar yanık giderdi. Artık G ya da M komutu taşıyan okunamayan satır da eksik hareket gibi hata sayılır, iş başlamaz. ESSI dosyasında da böyledir.
- **Üslü sayılar:** `X1.5e-5` gibi yazılan çok küçük sayı 1,5 mm okunuyordu.
- **Yarım işin yeri kaybolabiliyordu:** "Buradan kes"ten sonra iş karta yazılırken DURDUR'a basılınca ya da yükleme başarısız olunca yarım iş kaydı siliniyordu. Artık hiç kesmeye başlamadıysa kayıt durur.
- **Kablo çıkınca kesilenler sayılmıyordu:** satır satır kesimde kablo çıkınca kart elindeki satırları kesmeyi sürdürür, uygulama ise son gördüğü yeri yazıyordu; "Devam et" kesilmiş yolu yeniden kesiyordu. Artık yeniden bağlanınca torcun durduğu yerden sayar ve devam etmeden sacdaki yere bakmanızı ister. Kopma uyarısı ve Başlat penceresi de makinenin hemen durmadığını söyler.
- **Kaybolan sıfır uyarısı:** kart yeniden başladıktan sonra makine yürütülüp uygulama kapatılınca, yeniden açılışta "iş sıfırını yeniden alın" uyarısı çıkmıyor, "Devam et" yanlış yerden kesebiliyordu. Artık yeni sıfır alınana kadar hatırlanır.
- **Yarım işte markalama ayarı:** iş durduktan sonra "Markalamayı torçla kes" değiştirilirse "Devam et" yanlış yerden başlıyordu. Artık ayar iş kesilirkenki haline döner; iş sürerken değiştirilemez.
- **Konsolda yazarken imleç kayboluyordu:** üstte bir kart belirince ya da kapanınca yazı kutusu bırakılıyordu; basılan ok tuşu makineyi yürütür, boşluk bekletilen kesimi sürdürürdü.
- Bekletip sürdürünce kesilen yolun yeşil izinde küçük bir boşluk kalabiliyordu.
- "Parça iş sıfırının soluna taşıyor, kalıyor" uyarısının cümlesi bozuktu.
- **İnç ayarı (`$13`):** kart ayarlarından açılınca konum, plaka köşeleri ve kesilen yol 25,4 kat yanlış görünüyordu. Artık her durumda mm gösterilir. Konsoldan yazılan ayarlar da artık hemen geri okunur.
- **Kesim tablosuna hız olarak 0 yazılabiliyordu;** dosya açılınca kendiliğinden uygulanıp işi başlatılamaz yapıyordu. En az 50 mm/dk.
- Karttan dosya açılınca pencere başlığında önceki dosyanın adı kalıyordu.
- **Ağ kartında takılan indirme:** sayfayı isteyip almayan tarayıcı az sayıdaki bağlantı yerinden birini süresiz tutuyordu; artık 20 saniye sonra bırakılır.
- Sanal tezgah sıfıra her dönüşte "yolun sonuna dayandı, motor adım kaçırıyor" diyordu, oysa adım kaybı yoktu.
- **Yapıştırma çalışmıyordu:** masaüstü ve Android uygulaması sistemin panosuna hiç bağlı değildi, yalnız uygulamanın içinde kopyalanan yapışıyordu. Android'de denenmedi.
- **Telefonda klavye yazılan kutuyu örtüyordu:** tarayıcıda sayfa artık klavyenin üstünde kalan yere sığar, yazılan kutu görünür yere kayar. Konsolda klavye açıkken çizim yer verir, DURDUR ekranda kalır. Telefonda denendi.
- **Tarayıcıda altta siyah bant kalabiliyordu:** sayfanın boyu, adres çubuğu gizlenince ya da klavye kapanınca yeniden ölçülmüyordu.
- **İzleyen cihaz yanlış kesim çiziyordu:** seyrek gelen konumlar düz çizgiyle birleşiyor, önceki işin izi ekranda kalıyordu; dairenin içinden çizgi geçiyor, köşeler kesik görünüyordu. Artık yeni iş başlayınca, cihaz o sırada bağlı olmasa da, iz silinir; ağ kartı izleyen varken konumu daha sık sorar, köşeler iki kenarın kesiştiği yerden bulunur, arada konum kaçtıysa çizgi çekilmez. Arkada kalan sekme öne gelince kaçırdığını çizer. Dosya izleyende olmadığı için daireler az köşeli, bir konturun son birkaç milimetresi eksik görünebilir.
- **İzleyende yanlış durumlar:** kesimin ortasında bağlanan cihaz torcu sönük, alarmı numarasız gösteriyordu. Karta dosya yazılırken "Yanıt yok" deniyordu. Kısa dosyada kesim başlar başlamaz "%100" yazıyordu; artık "Kesiyor" der. Kartın reddettiği satırı yalnız yöneten cihaz öğreniyordu.
- **Bağlantı penceresi kapanıp açılıyordu:** eşleştirme düğmesi beklenirken her deneme ekrandaki bağlantının yerine geçiyor, durum "Bağlanıyor" ile "Bağlı değil" arasında gidip geliyordu. Artık yeni bağlantı makine cihazı içeri alınca ekrana gelir.
- `sts net-card` sayfayı indiren tarayıcıyı da bağlı cihaz sayıyordu; artık yalnız giriş yapanları sayar.
- **Eşleşmiş telefon QR'ı yeniden okutunca "Eşleştirme kapalı" deniyordu:** makine telefonu tanıyorsa artık düğmeye basmadan bağlanır. Açık sekmede okutulan QR da işe yarar.
- **Kendiliğinden geri bağlanan cihaz kontrolü almaz:** ağdan kopup geri gelen cihaz, kontrol boşta olsa bile izleyen olarak döner; kontrolü "Kontrolü buraya al" ile kullanıcı alır. Önceden arkada kalan telefon dönünce boştaki kontrolü hemen kendisi alıyordu.
- **Sanal tezgahta ağ kartıyla hareket duraklayabiliyordu:** sanal ana kart, kimsenin açmadığı USB hattına da yazıyordu; hat dolunca kart takılıyor, elle hareket "kesim" sayılıp ağ kartı susunca durmuyordu. Gerçek kartın sürücüsü açılmamış USB'ye yazmaz.
- **Ayarlar elektrik kesintisinde kaybolabiliyordu:** ayarlar, eşleşmeler, sayaçlar ve PIN, dosyanın üstüne yazılıyordu; yazarken elektrik giderse uygulama sessizce boş ayarlarla açılıyordu. Artık önce ayrı dosyaya yazılır, diske indikten sonra eskisinin yerine geçer (`settings.ron`). Okunamayan dosyanın kopyası saklanır ve uygulama bunu söyler.
- **Dosya penceresi uygulamayı donduruyordu:** sistemin dosya açma ya da kaydetme penceresi açıkken uygulama yanıt vermiyor, konum ilerlemiyor, ekrandaki DURDUR çalışmıyordu; ağdan bağlıyken kontrol de kaybedilebiliyordu. Artık uygulama arkada çalışmayı sürdürür. Pencere yalnız makine dururken açılır, o sırada başlayan işin dosyası değişmez. Pencere uygulamanın arkasında kalırsa düğmeye yeniden basmak öne yenisini açar. Sanal tezgahın firmware ve kayıt seçme pencereleri tezgahı durduruyordu, onlar da düzeldi.
- **Virgüllü sayılar:** sayı kutularına `0,5` yazınca `0` oluyordu; delme beklemesi böyle fark edilmeden sıfırlanabiliyordu. Artık virgül de nokta da kabul edilir.
- **Yarım işte değişen sıfır:** iş durduktan sonra iş sıfırı değiştirilip "Devam et" denince kalan kesim uyarısız o kadar kayık gidiyordu. Artık ne kadar kaydığı yazar, "Eski sıfıra dön" eski yerine alır.
- **Kesilen yolun izi:** iş sıfırı değişince yeşil iz sacdaki yerinde kalır; önceden yeni sıfıra göre yanlış yerde görünüyordu.
- **Yazı kutuları:** kutunun yalnız ortasındaki ince satıra değil, her yerine dokunulabilir.
- **Kart yeniden başladıktan sonra plaka:** köşeler yeniden alınınca "iş sıfırını yeniden alın" uyarısı artık kalkar; önceden yarım iş yoksa kalıyordu. Kart donup yeniden başlayınca eski köşeler de silinir, yenileriyle karışmaz.
- **Uyarı yazısı:** pencere açıkken üstte çıkar, alttaki "Vazgeç" düğmesinin üzerine gelmez.
- **macOS'ta derleme betikleri:** ana kartın ve sanal tezgahın betikleri macOS'un eski bash'inde duruyordu, ayrıca GNU sed istiyordu. Artık ikisi de gerekmez. Aynı eski bash sürümüyle Linux'ta denendi, macOS'ta denenmedi.
- Eksik araç uyarısının Ubuntu ve Fedora için yazdığı kurulum satırında `pkg-config` eksikti.
- Sanal tezgahta açılı duran sacın yeri artık elle yazılabilir; yazarken rakamlar değişiyordu.
- **Android'de arkaya atılınca sıfırlanma:** telefonun teması değişince uygulama baştan açılıyor, bağlantı ve makine gidiyordu. Artık yerinde kalır. Kesimin satırlarını bu telefon gönderiyorsa uygulama arkaya gidince makine bekletilir (torç söner), dönünce nedeni yazar ve Devam beklenir; SD karttan kesim sürer. Ayarlar da Android'de kaydedilmiyordu, artık kaydedilir.
- **Sistem teması:** uygulama açıkken değişen tema Android'de hemen, Linux'ta birkaç saniyede uygulanır (önceden Linux'ta yalnız pencere öne gelince soruluyordu).
- **Sanal tezgah açılırken donma:** makinenin çizimi arka planda hazırlanır, bu sırada "Makine yükleniyor" yazar.
- **Küçük kalan listeler:** olay günlüğü, günlük ve G-code listesi telefonda birkaç satıra sıkışıyordu; artık ekranın yarısına kadar büyür.
- **Sanal tezgahta motor sesi:** motorlar artık takırdamak yerine hızla incelen düzgün bir uğultu çıkarır, dişli ve ray hışırtısı kısıldı. Yolun sonuna dayanan ya da takılan motor şırıldamaz, zorlanıp diş atlar gibi tek tek ses çıkarır.
- **Android'de dosya açma:** listede yalnız klasörler görünüyordu, kesim dosyaları hiç çıkmıyordu, çünkü uygulama dosya iznini istemiyordu. Artık "Dosya erişimine izin ver" düğmesi telefonun izin sayfasını açar, geri dönünce dosyalar görünür (Android 11 ve sonrası).
- **Uyarı balonu DURDUR'u örtmüyor:** tablette ve yan tutulan telefonda balon DURDUR'un üstüne geliyordu ve oraya basmak makineyi durdurmuyordu. Artık her ekranda düğmenin yanında ya da üst tarafında durur.
- **Kesim dosyası olmayan dosya açılmaz:** resim ya da çizim dosyası seçilince boş bir iş açılıyordu. Artık neden açılmadığı yazar, açık olan dosya yerinde kalır.
- **Delerken boşluk tuşu:** pencerede de bekletir.
- **Ağdan izleyen cihaz:** dosya o cihazda olmasa da kesim çizimi ekrana sığar. İşe yaramayan hız düğmeleri izlerken kapalıdır.
- Ayarlar kaydırılmışken Sistem'e geçince sayfa ortasından açılıyordu. Artık her sayfanın kaydırma yeri ayrı.
- SD kart sayfası, kesim için geçici yazılan dosyaya ve silinen dosyaya "karta yüklendi" demez. Bağlantı koptuğunda Ayarlar ve SD kart "okunuyor" demez.
- **Torç giderken plaka köşesi kaydedilebiliyordu:** konum ekrana geldiğinde torç çoktan ilerlemiş oluyor, köşe yanlış yere yazılıyordu. Artık köşe, "Sıfır yap" gibi yalnızca makine dururken kaydedilir.
- **"İş sıfırını yeniden alın" bildirimi kesim boyunca ekranda kalıyor,** küçük pencerede başlatma sorusunun düğmelerini örtüyordu. Artık soru açılınca kapanır, aynı uyarı sorunun içinde durur.
- **Telefonda sıfır yaptıktan sonra "-0.00" yazıyordu.** Delme süresi çok kısayken de çizimde kontur başları kesilmemiş görünüyordu.
- **Sanal tezgah:** makine her pencere boyutunda görünüşe sığar (ST'S 17'nin sağ ucu dışarıda kalıyordu). Büyük parça düşerken görüntü takılmaz. Sac bu boyda daha fazla dönemiyorsa en çok kaç derece dönebileceği yazar. Olay listesi okunacak kadar yüksektir ve bütün yazılar seçili dildedir.
- **Boştayken işlemci kullanımı:** makine dururken ekran saniyede 30 yerine 10 kez yenilenir; bilgisayar daha az ısınır, telefonun pili daha uzun gider. Tuşa ve dokunmaya hemen karşılık verir, hareket başlayınca eskisi gibi hızlanır.
- **Binlerce delikli sacda yavaşlama:** pencere çizimi yarı yarıya hafifledi.
- **Telefonda ayarlar sayfasında yazıların üstüne düğme biniyordu:** "Makine ayarları" başlığı "Yeniden oku"nun altında kalıyordu. Başlık ve düğme yan yana sığmazsa düğme alta iner; adım/mm düzeltme ve kesim tablosu dar ekranda düzenli satırlara bölünür; uzun durum yazısı üst çubukta logonun üstüne binmez. Üç dilde, 320 noktaya kadar sınanır.
- **Sanal tezgaha bağlanınca "Ayarlar okunamadı" uyarısı çıkıyordu.** Gerçek kartta ayarlar silinmişse artık "komut reddedildi" demez, yedeği yüklemeyi ya da adım/mm'yi denetlemeyi söyler.
- **Elektrik kesintisinden sonra yanlış yerden kesmek kolaydı:** kart açılınca konumunu 0 sanır, uyarı ise birkaç saniyelik bir bildirimdi. Artık iş sıfırı yeniden alınana kadar "Yarım kalan iş" kutusunda ve bütün kesim onaylarında yazar; uygulama da kapanmışsa açılınca anlar. Sac köşeleri yeniden alındıysa devam ederken eski köşeler değil bunlar kullanılır.
- **Karttaki dosyadan başlatılan kesim yarıda kalınca devam edilemiyordu:** ilerlemesi artık tutulur, kalan süre ve delme görünür. Dosya yalnızca karttaysa "Devam et" onu karttan okur.
- **Delerken "Hazır" yazıyordu,** torç yandığı hâlde. Artık "Deliyor" yazar, "Beklet" delerken de çalışır: delme biter bitmez makine durur ve torç söner.
- **Başka cihaz DURDUR'a basınca izleyen ekranda "Alarm 0" yazıyordu.** Artık iki ekranda da "Durdu" yazar.
- **Adım/mm düzeltilince kart değeri aldığı hâlde "almadı" deniyordu.** En yüksek hız, ivme ve adım/mm 0 yapılabiliyordu, o eksen bir daha yürümezdi; artık yazılmaz. Ayar kutusunda Enter da yazar.
- Devam edilen işin yüzdesi kalan parçaya göreydi (%1'den başlıyordu), artık bütün işe göredir. "Unut" önce sorar. Kuru çalıştırırken "kesiliyor" yazmaz. Acil stoptan sonra sıfırı denetlemeyi de hatırlatır.
- Sanal tezgahta karttaki dosyalar listeden rastgele düşüyordu, eşleştirme kodu da kesik görünüyordu.
- **"Beklet"ten sonra devam edince torç yanarken "Torç kapalı" yazıyordu:** makine kesiyor ama ekran bir iki saniye bunu bilmiyordu; o arada kesilen yer çizimde ve iş günlüğünde eksik kalıyordu. Ağ kartı da aynı yanlışı yapıyordu.
- **Kablo çıkıkken ya da uygulama kapalıyken SD karttan biten iş "yarım kaldı" görünüyordu:** "Devam et" denirse kesilmiş yer yeniden kesilirdi. Torç işin bittiği yerdeyse uygulama artık işin büyük olasılıkla tamamlandığını yazar.
- **Uygulama kesim sürerken yeniden açılınca işi tanımıyordu:** artık dosyayı kendisi açar, kesilen yeri, kalan süreyi ve delmeyi göstererek izlemeye devam eder.
- **Kopan bağlantı kendiliğinden kurulur:** USB kablosu ya da ağ gidip gelince uygulama iki saniyede bir yeniden dener. Kesim SD karttansa kırmızı kutu makinenin kesmeye devam ettiğini söyler.
- **Ana Pico yeniden başlayınca telefon kontrolü kaybedebiliyordu:** firmware açılışta bir an "USB'de bilgisayar var" diyordu, ekranda "Makineyi kimse kontrol etmiyor" kalıyordu.
- **Devam edilen işte önceden kesilen yerler çizimden siliniyordu,** kalan süre de bütün işe göre hesaplanıyordu. Konturların son birkaç milimetresi kesildiği hâlde turuncu kalabiliyordu.
- Sıfır yapınca konum 0.001 görünüyordu; konum artık iki haneyle yazılır (motorun bir adımı 0,004 mm).
- DURDUR'dan sonra "Alarm 3" yerine "Durdu" yazar ve sıfırı denetlemeyi hatırlatır. "Unut" deyince duran işin kutusu da kalkar.
- **Okunamayan satırı olan dosya kesilebiliyordu:** atlanan hareketten sonraki yol kayıyor, parça yanlış kesiliyordu. Artık denetim kaç hareketin okunamadığını yazar ve kesim başlamaz. Hatalı bir iş hangi yoldan başlatılırsa başlatılsın (Başlat, devam, SD) durdurulur.
- **Kesim sırasında dosya kaydetmek işi durdurabiliyordu:** sistemin kaydetme penceresi açıkken satır gitmiyor, ekrandaki DURDUR çalışmıyordu. Artık makine durunca kaydedilir.
- **Ağdan bağlanırken pencere donuyordu:** bağlantı arkada kurulur, düğmede "Bağlanıyor" yazar. Makine bulunamazsa neye bakılacağı söylenir.
- **Kartın kabul etmediği ayara "yazıldı" deniyordu:** yazılan ayar karttan geri okunup karşılaştırılır.
- Almancada kesim sürerken iş kartı küçük ekranlarda sağa taşıyordu.
- **"Kaldığı yerden devam" bir parçayı atlayabiliyor ya da boşa delebiliyordu:** kapalı bir konturun başı ile sonu aynı yerdir; delme sırasında durdurulunca bazen o konturun sonu öneriliyor, parça hiç kesilmeden geçiliyordu. İki parça arasında durdurulunca da biten parçanın son 5 mm'si yeniden kesiliyordu. İş günlüğü artık torcu yol boyunca izler. Durdurduktan sonra torcu oynatmak da önerilen yeri değiştirmez.
- **Küçük ekranlar:** küçük telefonda ok tuşları, kalan süre ve "Kilidi aç" kaydırmadan görünür; alçak masaüstü ekranında hız ayarı da. Yan tutulan telefonda başlatma, devam ve bağlantı pencereleri iki sütundur. Sekme değişince sekmelerin yeri oynamaz.
- **Durdurduktan sonra aynı işi anlatan üç kutu** ikiye indi: önce kilit, sonra "Yarım kalan iş".
- **SD kartta uzun listede düğmeler en altta kalıyordu:** Sil, Önizle ve Karttan kes artık seçilen dosyanın hemen altında.
- **Testler gerçek uygulamaya "yarım kalan iş" bırakıyordu:** `cargo sts test` artık kullanıcının iş günlüğüne dokunmaz.
- **Pico güncelleme paketi GCC 13'te derlenmiyordu** (`-Werror` ile `snprintf` uyarısı).
- **Karttan okunan dosyada plaka çizimi kayboluyordu:** ölçülen sac artık her zaman çizilir. Karttaki dosyaya hizalama yine ikinci kez uygulanmaz.
- **Sığan parça için "ölçülen plakaya sığmıyor" deniyordu:** parça kenarda milimetrenin binde birinden az taşmış sayılınca kesim başlamıyordu. 0,01 mm'ye kadar taşma artık kenarda sayılır. Parça gerçekten köşenin dışına taşıyorsa uyarı bunu söyler.
- **Sac hizalamada "Sil" deyince uygulama çöküyordu:** kayıtlı köşeler varken "Sil" düğmesi uygulamayı kapatıyordu.
- **Android uygulaması açılışta kapanıyordu:** sanal tezgahlı (`--bench`) APK'da C++ kütüphanesi eksikti.
- **Android'de saatin altındaki siyah boşluk** kaldırıldı.
- Yan tutulan telefonda "Kesimi başlat" ve elle hareket okları ekranın dışında kalıyordu. Pencerelerin düğmeleri artık hep altta durur, oklar iki sıraya iner.
- Açık temada küçük yazılar, uyarı sarısı ve düğme altı açıklamalar soluktu; koyulaştı.
- "Kaldığı yerden", yarım kalan iş yokken de acil stop kutusunda çıkıyordu.
- `sts --dil en bilgi …` reddediliyordu; etiketler Türkçe kalıp yalnız uyarılar çevriliyordu.
- `sts info` ve `sts convert`, kesilemeyecek dosyada (boş, hızı bozuk, delme süresi 3,5 saniyeden uzun) başarılı bitiyordu; artık hata koduyla biter ve G-code yazmaz.
- **`sts convert` uyarıları söylemiyordu:** `sts info` ile aynı uyarıları artık o da yazar (sıfırın öbür yanına taşan iş gibi). G-code ekrana yazdırılırken uyarılar ona karışmaz.
- Hızı 0, eksi ya da sonsuz olan dosya kesim öncesinde yakalanır. DXF açılınca neden kesilemediği yazar. Windows Türkçesiyle yazılmış dosyalarda ş, ğ, ı bozulmaz.
- Firmware derleme betiği grblHAL sürümü değiştirilse de önceden indirilmiş eskisini derliyordu.
- Tarayıcıdan bağlanan her cihaz listede "Tarayıcı" görünüyordu, artık "Android 3F", "iPhone 7A" gibi ayrı adları var.
- **SD karttaki başka programın dosyası önizlemedekinden farklı kesiliyordu:** kart dosyayı olduğu gibi çalıştırıyordu, örneğin AJAN dosyasında torç hiç yanmıyordu. Artık uygulamanın çevirdiği iş kesilir.
- SD karttan yarım kalan işte devam yeri, satır boyları farklı dosyalarda olması gerekenden geride çıkabiliyordu.
- "Torcu buraya götür", karttaki inçli bir dosyadan sonra ölçüyü inç sayabiliyordu.
- Pencereye bırakılan dosya son dosyalara eklenir; yarım kalırsa "Devam et" onu kendisi açar.
- İş günlüğü yazılırken elektrik giderse eski kayıt korunur.
- Kafa kartının durma nedeni bazen 200 ms erken, bazen eksik bildiriliyordu.
- Yavaş ağda tarayıcı arayüzü inerken bağlantı 10. saniyede kesiliyordu.
- Firmware dosyasındaki kart adı bazı derlemelerde tanınmıyordu.
- **İş torcun durduğu yerden başlıyordu:** dosyanın başındaki sıfıra gidiş, torç zaten oradaymış gibi atılıyordu. İlk ateşlemeden önce torç her zaman başlangıç noktasına gider.
- Sanal tezgahta torç iki kesim arasında boşta giderken çizilen kızıl çizgi yalnızca çizim hatasıydı; torcun geçişte söndüğü asıl firmware ile test edilir.
- Sanal tezgahın gölgesi düzgün çizilir (sac, ayaklar ve direkler de gölge verir), makine örgüsü yüklenirken sadeleşir, bir şey kımıldamıyorsa 3B görüntü yeniden çizilmez. Olay listesi kendi içinde kayar.
- Android'de uygulama durum çubuğunun ve gezinme düğmelerinin altına girmez. Telefonda denenmedi.
- **Ok tuşu basılı tutulunca hareket birikiyordu:** bırakınca makine uzun süre gitmeye devam ediyordu. Artık bir basış bir adımdır, basılı tutunca sürekli yürür, bırakınca durur.
- **"Sürekli" elle hareket:** ekrandaki yön düğmesi 0,8 saniyeden uzun basılınca ya da fare biraz oynayınca hareket kesiliyordu.
- Sanal tezgah: kesilen parça yere iner ve sac kalınlığında dolu görünür; sac makinenin tablasına sığar, kalın sac lamaların üstünde yükselir.
- Sanal tezgah: düşen parça bir an yarım görünüyordu; sacdaki delik arkasındaki parçayı örtüyordu. Tek lamaya denk gelen küçük parça da lamanın içinden geçmez, yanından devrilip düşer.
- Sanal tezgah firmware'i yeni glibc ve GCC 14+ ile derlenir.
- **Bekletip devam edince parça bağlı kalıyordu:** torç yavaşlarken söndüğü için birkaç mm kesilmiyor, devamda delme beklenmiyordu. Torç artık makine durunca söner ve devamda işin delme süresi kadar beklenir. Sanal tezgahta bulundu, asıl firmware ile sınandı; gerçek kartta denenmedi.
- SD karttan kesimde ilerleme erken %100 oluyordu; artık gidilen yoldan hesaplanır.
- Makine yavaşlarken (`Hold:1`) basılan "Devam" kartta yok sayılıyordu; düğme makine durana dek kapalı.
- SD karttan biten işler iş sayacına eklenmiyordu.
- İzleyen cihazda Ayarlar sayfası sürekli "Ayarlar okunuyor" yazıyordu.
- **Acil stoptan sonra "Kilidi aç" çalışmıyordu:** grblHAL, reset gelmeden kilidi açmayı reddediyor. Düğme artık önce reset atıyor, sonra kilidi açıyor. Asıl firmware ile sanal Pico'da görüldü.
- **Pencere simge durumundayken kesim duruyordu:** uygulama gizliyken karta satır gitmiyor, uzun iş yarıda kalıp torç sönüyordu. Artık pencere küçültülünce ya da arkada kalınca da sürer. Sanal Pico'da örtülü pencereyle sınandı.
- Kablo çıkınca ekranda "Torç yanıyor" kalmaz, "Torç bilinmiyor" yazar. Yarım kalan işte makinenin gerçekten bıraktığı yer gösterilir.
- **MPG yayları kesimi yarıda durduruyordu:** 0,1 mm'ye yuvarlanmış yayları grblHAL `error:33` ile reddediyor ve iş torç yanıkken kalıyordu. Yaylar artık bitiş noktaları değişmeden onarılır; onarılamayacak kadar bozuk yay, 0 hız ve uzun torç beklemesi kesimden önce kırmızı uyarı verir. Sanal Pico'da asıl grblHAL ile sınandı.
- **"Markalamayı torçla kes" açıkken torç yanmıyordu.**
- Kart bir satırı reddederse makine durunca reset atılır: torç söner, kuyruk silinir, konum korunur. Yanlış yazılan tek komuttan sonra diğer komutların da reddedilmesi giderildi.
- M3/M5 kullanan `.nc` dosyalarında torç kapalı G1 hareketleri kesim sanılıyordu. G92/G28 satırları hareket sayılmaz; dosyadaki delme beklemesi (G4) ayardakine eklenmez, onun yerine geçer.
- Arayüz donup açılınca basılı elle hareket birikmiş yolu toplu göndermez. Pencere açıkken ok tuşları makineyi oynatmaz. Hareket sürerken "Sıfır yap" kapalıdır (grblHAL kabul etmiyordu).
- Dosya adındaki Türkçe harf ve `! ? ~` karta gönderilmez (grblHAL bunları anlık komut sayabilir).
- Arka arkaya ikinci SD işinin günlüğü tutulmuyordu; hatalı SD dosyası "Bitti" görünüyordu.
- Windows'ta ve dolu tamponda seri yazma 1 ms'de hata verebiliyordu.
- Büyük dosyada çizim hızlandı (4000 delikli sacda kare hesabı 5,8 ms yerine 1,8 ms). Küçük daireler ve kesilen iz artık köşeli görünmez.
- SD karttan başlatılan iş, hemen ardından gelen eski "boşta" raporuyla bitmiş görünebiliyordu. Artık yarıda duran iş "Durdu", biten "Bitti" yazar; kartta olmayan dosya hata verir.
- SD işi alarmla durunca "Kilidi aç" gönderilmiyordu.
- Bağlantı penceresi iş sürerken açılmaz (DURDUR'un üstünü örtmez).

### Değişti (büyük: yeni mimari)
- **Kodun dili İngilizce:** adlar, yorumlar, dosya ve klasörler, kartlar arası komutlar, ayar dosyalarının anahtarları. Ekrandaki yazılar yine üç dilde. Uygulama ve kartların yazılımı aynı derlemeden olmalı: eski firmware'li kart yeni uygulamayla konuşamaz. Eski Türkçe komut ve seçenek adları (`sts bilgi`, `--delme`) kalktı.
- **Gereksiz platform ayrımları kalktı:** çekirdek her yerde aynı özelliklerle derlenir (`serial` ve `serde` seçenekleri yok). Hareket kaydı ve son açılan dosyalar artık Android'de de var.
- **Makine artık sıradan bir CNC denetleyicisi gibi çalışır:** hazır dosya yüklenir, önizlenir, kesilir. Arayüzdeki CAD/nesting yok (o iş SteelsCAM'de).
- **Firmware grblHAL'a geçti** (`firmware/`, RP2040/RP2350 sürücüsü, sınanan sürüm `649e7a3`). Pinler eski kablolamayla aynı (`firmware/pico/grblhal/my_machine_map.h`), ölçülmüş adım/mm, hız ve ivme ilk açılış varsayılanı. X'in iki motoru ganged (2. motor yönü ters). Switch'ler takılı olmadığından limit ve sıfır arama kapalı. Gerçek kartta denenmedi.
- **Acil stop girişi eklendi: GPIO10, NC buton GND'ye.** Basılınca (ya da kablo kopunca) adım ve torç anında kesilir, makine alarmda kalır. Buton takılmadan makine acil stopta bekler. Sanal Pico'da sınandı, gerçek kartta denenmedi.
- **Yeni Rust uygulaması** (`crates/`): `sts-core` (ESSI/MPG, AJAN .CAM/.NC, G-code okuma; grblHAL G-code'u; önizleme; süre; grblHAL bağlantısı; sanal makine), `sts-ui` (egui: masaüstü ve tarayıcı), `sts` (dosya, güncelleme paketi ve ağ kartı komutları).
- **Arayüz:** açık ve koyu tema; üç sayfa: Tezgah (önizleme, konum, başlat/beklet, kesim hızı %, elle hareket, DURDUR), Ayarlar (kesim tercihleri, makinenin `$` ayarlarını okuma ve yazma, gönderilecek G-code), Sistem (kart bilgisi, firmware güncelleme). Önizlemede kesikli çizgi yok.
- **Firmware güncelleme:** .uf2 dosyası denetlenir (işlemci, kart adı), kart grblHAL `$UF2` komutuyla güncelleme moduna alınır ve dosya USB'de beliren RP2350 sürücüsüne kopyalanır. Gerçek kartta denenmedi.
- **Sanal Pico testleri** (`sim/pico/`): grblHAL rp2040js içinde, PIO sanal saate bağlı çalışır; adım/mm, ikiz motor yönü, torç sırası, delme beklemesi, acil stop, feed hold ve reset sınanır.

### Kaldırıldı
- **Terminal ekranı:** makine yalnızca uygulamadan yönetilir: bilgisayarda, telefonda ya da ağ kartı üzerinden tarayıcıda. `sts` komutları (`info`, `convert`, `plate`, `ports`, `package`, `net-card`) duruyor; `sts` tek başına onları listeler. `cargo sts dev terminal` ve `cargo sts dev bench terminal` da kalktı. Terminalin ayar dosyası (`terminal.json`) artık okunmaz, silinebilir.
- Eski C ve MicroPython firmware'leri (`firmware-c/`, `firmware-python/`): çalıştıracak arayüz kalmamıştı.
- `pico2w`, `pico2w-sd`, `pico2-sd`, `sim-sd` derlemeleri: tek `pico2` dosyası iki kartta da çalışır, SD kart desteği içindedir.
- Angular/Tauri arayüzü (`src/`, `src-tauri/`, `public/`) ve onun paketleme iş akışı.

### Bilinen sınırlar
- Tarayıcıdan makineye yalnızca ağ kartıyla bağlanılır, USB ile bağlanılamaz.
- Kesim sırasında ark gerilimiyle yükseklik ayarı (THC) yok. Kafa kartı torcu yalnızca delme ve kesim yüksekliğine getirir.
- Otomatik gönye için 2. X sürücüsünün adım kablosunun GPIO18'e taşınması ve switch'ler gerekir.

## Eski arayüz ve C firmware (yayımlanmadı, artık geçerli değil)

### Eklendi
- **Parça arası geçiş hızı (`g0_hiz`):** `G0` (torç kapalı boşta hareket) artık ayrı bir ayarla gider; eskiden `maks_hiz` (5000 mm/dk) ile gidiyordu ve kesim hızı da aynı ayarla sınırlıydı. Pico derlemesinde varsayılan **3000 mm/dk** (ölçülmedi, makinede ayarla); `0` ya da `maks_hiz`'dan büyük değer = `maks_hiz` (eski davranış). Ayarlar > Hareket'te alan var, süre tahmini ve önizleme bu hızı kullanır, yedeğe girer, Demo da uyar. Firmware `0` iken `AYAR` çıktısında göstermez (Python'dan kayıtlı çıktılar bozulmasın). Sürüm dizgesi `2.0-c` kaldı: eski ve yeni derleme `surum=`'dan ayırt edilmez; eski derleme `ayar g0_hiz` için `E510` verir. **Yükleme için firmware'i yeniden derleyip yüklemek gerekir** (`firmware-c/README.md` "Hızlı başlangıç"). Gerçek makinede denenmedi.

### Değişti
- İş sayfası > Yerleşim: **otomatik yerleştirme** (tercih "Eklenen parçaları kendiliğinden yerleştir", varsayılan açık). Adet artınca, "Başka çizim ekle" ile çizim eklenince parçalar 0,6 sn sonra, **mod (Hızlı/En optimize) ya da "Parçalar dönebilsin" değişince** hemen levhaya yeniden yerleşir (ızgaradan da; eskiden mod değişimi yerleştirme düğmesine basılana dek hiçbir şey yapmıyordu). Mantık `CamService`'te (`setNestMode`, `setTurn`, `setQuantity`, `addDrawing`); iş çalışırken çalışmaz, kapatılırsa eski gibi levhanın sağında bekler. Elle taşınan konumlar yeniden yerleşimde gider (Geri al getirir). Yerleştirme seçenekleri açık bir kutuda (mod düğmesi + kısa açıklama + kutular); alttaki iki düğme eşit genişlikte yan yana: "Başka çizim ekle" ve "Yeniden yerleştir" (bekleyen parça varsa dolu). Tarayıcıda elle denenmedi.

- C firmware sürüm dizgesi `2.2-c` → `2.0-c` (yalnızca etiket; kod ve davranış aynı). Arayüz artık `2.0-c` ve yenisini kabul eder, çapraz jog'u `2.0-c` ve `2.2-c+` için açar (eski `2.1-c` derlemesinde kapalı). Demo `2.0-c-demo` bildirir.

### Düzeltildi
- İş sayfası önizlemesi: "Şuradan başla" makine orijininden başka bir noktadayken kesim yolu kaymış, ama parça kutuları, levha, şekil işaretleri ve vurgu çizimde kalıyordu (mor kutu dairenin üstüne oturmuyordu). Bu katmanlar artık programla aynı kaymayla çizilir (`core/cam/frame.ts`). Sürüklemede parça etiketi makine koordinatını gösterir. Tarayıcıda elle denenmedi.
- **Basılı tutma, Kontrol sayfasındaki hız alanını kullanmıyordu:** firmware hold'u eksen başına 5000 adım/sn'de (~1100 mm/dk) kesiyordu, 1500/3000/6000 aynı hızda gidiyordu. Pico derlemesinde tavan artık 10000 adım/sn (~2200 mm/dk; 20000'de switch'e basınca duruş ~2,6 mm öteler, bu yüzden seçilmedi); bilgisayar testleri Python kayıtları için 5000 ile derlenir (`tests/scenarios_hizli/` yeni tavanı sınar). Arayüzdeki ok tahmini ve Demo aynı tavanı kullanır. **Yükleme için firmware'i yeniden derleyip yüklemek gerekir** (sürüm dizgesi aynı); eski derlemede eski sınır sürer. Gerçek motorda 10000 adım/sn'de adım kaybı denenmedi: gerekirse hızı düşür.
- Kontrol sayfası: "bağlanın / makine meşgul" bilgi kutusu adım satırının üstüne çıkıp tuşları aşağı itiyordu; artık tuş takımının altında; ayrıca tuşla başlatılan adım/basılı tutma sırasında kısa süre "makine meşgul" yanıp ardından "hareket ediyor" çıkıyordu (kendi hareketimiz meşgul sayılıyordu), artık çıkmıyor.
- Gerçek C firmware'e iş yüklenemiyordu (`E703 neden=zaman`): firmware `PROGRAM yukle=bekliyor kapasite=N` diyor, arayüz yalnızca `PROGRAM yukle=bekliyor` bekliyordu ve satırları hiç göndermiyordu. Demo bu yüzden sorunu göstermiyordu; artık gerçek firmware gibi `kapasite=` ekliyor.

### Bilinen sınırlar
- Geçmişteki gerçek `2.0-c` derlemesi (saklanan programdan önceki, git `db5fa55`) artık güncel sanılır: o derleme yüklüyse arayüz iş başlatmaya çalışır ve firmware `program` komutlarını tanımaz. O derlemeyi kullanma.
