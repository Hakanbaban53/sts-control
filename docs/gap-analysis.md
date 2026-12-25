# Eksik analizi: Steel's Plazma ST-S arayüzü ve firmware'i

Tarih: 22 Aralık 2026.

Bu belge, uygulamayı diğer CNC/plazma programlarıyla karşılaştırır, nelerin eksik olduğunu sıralar ve bu turda nelerin eklendiğini yazar. Tablo ve metin 24 Aralık 2026'da koda göre düzeltildi. Hiçbir şey gerçek makinede denenmedi; "çalışıyor" denen her şey sanal Pico'da (rp2040js) ya da uygulamanın sanal makinesinde denendi.

## Neye bakıldı

- **AJAN DOS programları**: PLAZMA, BEVELCUT, FIVEAXIS, HP130, lazer (FIB210/2000/3000), freze ve erozyon. Hiçbir program çalıştırılmadı. Yalnızca metin dosyaları (BENI_OKU, INI, BAT) ve `MESSAGE.MSG` içindeki menü yazıları okundu. Menülerden çıkan özellikler: kaldığı yerden devam (`F1: kaldığı yerden`, `F9: geriye`), kuru çalıştırma (`DryRun`, `DryCut`), satır aralığı çalıştırma (`Start/End block`), tek satır (`F11`), kesim tabloları (malzeme, akım, kalınlık), kerf, köşede THC, X açısı (sac açısı), kenar bulma (`Kenar Bul`), kesim süresi ve gaz sayacı, torç çarpma uyarısı, en düşük hız, DXF/ESSI içe alma, 4 dil.
- **Açık kaynak göndericiler**: CNCjs, UGS, bCNC, gSender, ioSender (grblHAL).
- **Plazma odaklı**: LinuxCNC AXIS + QtPlasmaC (cut recovery, run from line), Langmuir FireControl (kuru çalıştırma, buradan çalıştır), MASSO (plazma kesim devamı: yolu torç kapalı izleyip yeniden yakma).

## Karşılaştırma

İşaretler: ✅ var · 🟡 kısmen · ❌ yok · ➖ bu makineye uymaz

| Özellik | AJAN | gSender / CNCjs / UGS | QtPlasmaC / FireControl | Bizde (bu tur sonrası) |
|---|---|---|---|---|
| Önizleme, ilerleme, kesilen iz | ✅ | ✅ | ✅ | ✅ |
| Kaldığı yerden devam (kesim yolunda geri/ileri al) | ✅ | 🟡 satırdan | ✅ cut recovery | ✅ yeni |
| Yolu torç kapalı izleyerek devam noktasına gitme | ❓ | ❌ | ✅ (MASSO) | ✅ yeni |
| Bağlantı/uygulama kopunca kaldığı yeri hatırlama | ➖ (DOS, dosya makinede) | 🟡 son satır | ✅ (dosya kontrolcüde) | ✅ yeni: iş günlüğü diske |
| Dosyayı kontrolcüde çalıştırma | ✅ | ❌ | ✅ | ✅ yeni: SD kart (isteğe bağlı donanım) |
| Karttaki dosyaları listeleme, seçme, silme | ❓ bakılmadı | ❓ bakılmadı | ❓ bakılmadı | ✅ yeni: SD sekmesi |
| Kuru çalıştırma (torçsuz) | ✅ | ❌ | ✅ | ✅ yeni |
| Çerçeve dolaşma | ❌ | ✅ outline | ✅ | ✅ yeni, eğik plakada eğik dolaşır |
| Plaka/sac açısı hizalama | ✅ X açısı | ❌ | 🟡 | ✅ yeni: 2 nokta ya da 4 köşe |
| Kenar bulma (sensörle) | ✅ | 🟡 prob | ✅ | ❌ sensör yok |
| Kesim öncesi denetim (sığma, hız, sınırlar) | 🟡 | ✅ file insights | ✅ | ✅ yeni |
| Ayna, döndürme, sıfıra yaslama | ✅ (çizim modülü) | ❌ | 🟡 | ✅ yeni |
| Kesim tablosu (malzeme/kalınlık) | ✅ | ❌ | ✅ | ✅ yeni (değerleri kullanıcı girer) |
| Sarf malzeme sayaçları | ✅ süre/gaz | 🟡 iş istatistiği | ✅ | ✅ yeni: delme, ark süresi, yol |
| Basılı tutarak elle hareket | ✅ el kumandası | ✅ | ✅ | ✅ yeni, güvenli parça parça |
| Önizlemede noktaya git | ❌ | 🟡 | ✅ | ✅ yeni (sağ tık / uzun basış) |
| G-code listesi, çalışan satır vurgusu | ✅ editör | ✅ | ✅ | ✅ yeni |
| Bekletmede torcu söndürme | ✅ | ➖ freze | ✅ | ✅ yeni (firmware) |
| Akış durunca torcu söndürme | ➖ | ❌ | ✅ | ✅ yeni (firmware) |
| THC (ark gerilimiyle yükseklik) | ✅ | ➖ | ✅ | ❌ kafa kartı yalnızca delme ve kesim yüksekliğine getirir; GP26 ark voltajına ayrıldı |
| Ark OK girişi (delme doğrulama) | ✅ | ➖ | ✅ | ✅ kafa kartında (GP11), kart ve kaynak bağlanınca |
| Telefon/tablet düzeni | ❌ | 🟡 gSender uzak mod | ❌ | ✅ yeni |
| Android | ❌ | 🟡 tarayıcı | ❌ | ✅ bir telefonda sanal makineyle denendi, makineye bağlanarak denenmedi |
| Açık/koyu tema | ❌ | ✅ | 🟡 | ✅ |
| Firmware güncelleme | ❌ | ✅ gSender | ❌ | ✅ (masaüstü) |
| Makro düğmeleri | ✅ alt program | ✅ | ✅ | ❌ sonraya |
| Çok dil | ✅ 4 dil | ✅ | ✅ | ✅ İngilizce, Türkçe, Almanca |
| Çizim/nesting | ✅ | ❌ | ❌ | ➖ SteelsCAM'in işi |

## Bu turda bulunan güvenlik açıkları ve kapatılması

1. **Bekletmede torç yanık kalıyordu.** grblHAL feed hold'da iş milini (bizde torç) açık bırakır. Plazmada bu, makine dururken sacı delmek demek. Firmware'e küçük bir eklenti (`firmware/pico/grblhal/my_plugin.c`) yazıldı: bekletmede makine durur durmaz torç söner, devamda grblHAL torcu yeniden yakar ve işin delme süresi kadar beklenir. Kart üstündeki bekletme butonu da aynı yolu kullanır, arayüzden bağımsızdır. Sanal Pico testi: torç söner, devamda yanar, adım kaybı yok.
2. **Bağlantı kopunca torç aynı yerde yanmaya devam ediyordu.** grblHAL'da iş, arayüzün satırları göndermesiyle yürür; arayüz koparsa makine tampondakileri bitirip durur ama M3 açık kalır. Eklentiye koruma eklendi: makine hareketsizken torç 4 sn'den uzun yanarsa söner ve reset yapılır. Bu yüzden delme beklemesine en çok 3,5 sn izin verilir. Sanal Pico testi: tek başına `M3` → 4 sn sonra söner; `G4 P2.5` delme beklemesi bozulmaz.
3. **Torç göstergesi gerçek kartta yanılabilirdi.** grblHAL durum raporundaki `A:` alanını yalnızca değişince yazar; eski kod alan yoksa "torç kapalı" sanıyordu. Artık son bilinen durum tutulur.

## Android yolu

Seçim: **eframe'in yerel Android desteği** (Tauri değil). Aynı Rust arayüz kodu telefonda doğrudan çalışır; tarayıcı yerine gerçek uygulama olur. `crates/sts-android` paketi `android_main`'i içerir.

- Telefon makineye USB (OTG) kablosuyla ya da makinenin **ağ kartıyla** bağlanır (`remote-control-plan.md`). Pico'larda Wi-Fi ve Bluetooth kullanılmaz; önceki `pico2w-wifi` derlemesi kaldırıldı.
- Android'de sistem dosya seçicisine eframe'den ulaşılamıyor; uygulama içi dosya listesi eklendi (varsayılan İndirilenler). Android 11 ve sonrası başka uygulamaların dosyalarını ancak "tüm dosyalara erişim" izniyle gösterir; liste bunu söyler ve ayar sayfasını açar.
- APK'yı CI da derler, bilgisayarda da derlenir: [building.md](building.md#android). 24 Aralık 2026'da bir telefonda (Galaxy S23 FE) sanal makine ve sanal tezgahla denendi; USB kablosuyla karta bağlanma denenmedi.
- Telefon yazılım klavyesi egui'de kendiliğinden açılmayabilir (bilinen kısıt); elle komut alanı bu yüzden telefonda sınırlı.

## SD kart

grblHAL'ın SD eklentisi RP2040/RP2350 sürücüsünde SPI ile çalışıyor. Pinleri [docs/pins/main-pico.md](pins/main-pico.md)'de.

- Derleme: `cargo sts firmware` (SD kart desteği ve YMODEM ile dosya yükleme içinde). Uygulama dosyayı karta YMODEM ile yükler, `$F=` ile kartta çalıştırır ve `SD:` durum alanından yüzdeyi izler.
- grblHAL kaynağına göre: SD'den keserken akıştan herhangi bir satır gelirse iş durdurulur. Uygulama bu yüzden yeniden bağlanınca, kart SD'den kesiyorsa iş bitene dek hiçbir satır göndermez (yalnızca `?` durum sorgusu).
- grblHAL kaynağına göre: USB kablosu takılı kaldıkça uygulama kapansa da iş sürer. Bu gerçek kartta denenmeli.
- Sanal Pico SD kartı taklit etmediği için orada yalnızca SD destekli firmware'in açıldığı, hareketin ve acil stopun bozulmadığı ve kart yokken `$F`'in düzgün hata verdiği denetlendi. Yükleme ve karttan kesim, uygulamanın sanal makinesinde test edildi.

## Kalanlar (önerilen sıra)

1. **Gerçek kartlarda deneme**: ana kart, kafa kartı ve ağ kartı; önce torç bağlı olmadan, sonra kesim.
2. **İmza anahtarları**: `packaging/update/keys.txt` boş. Anahtarlar üretilmeden güncelleme paketi kurulamaz.
3. **Alan sensörü, siren ve uyarı ışığı**: arayüzde sensörün yeri var, firmware'de yok. Satılacak makinede gerekir.
4. **Android için kalıcı imza anahtarı**: APK her derlemede yeni deneme imzası alıyor, eskisinin üstüne kurulmaz.
5. **THC**: kesim sırasında ark gerilimiyle yükseklik ayarı.
