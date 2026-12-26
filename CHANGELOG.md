# Değişiklik günlüğü

## Yayımlanmadı

- Elle hareketten sonra SD karta yükleme artık takılıp kalmıyor.

## v0.1.0

Steels Control'un ilk sürümü: X/Y plazma kesim tezgahını bilgisayardan, telefondan ya da tarayıcıdan yönetir. Arayüz Türkçe, İngilizce ve Almanca.

> **Gerçek kartta ve makinede henüz denenmedi.** Testler sanal Pico'da ve sanal tezgahta yapıldı. İlk denemeyi torç ve plazma kaynağı kapalıyken, [ilk ölçüm adımlarıyla](https://github.com/Hakanbaban53/sts-control/blob/main/docs/pins/README.md) yapın.

### Kesim
- MPG/ESSI, AJAN .CAM/.NC ve G-code dosyaları: önizleme, süre tahmini ve iş öncesi denetim.
- İşi sıfıra yaslama, 90° döndürme, aynalama, çerçeve turu, kuru çalıştırma ve eğik duran saca plaka hizalama.
- SD kart takılıysa iş karttan kesilir; uygulama kapansa da sürer.
- Yarım kalan işe kaldığı yerden ya da çizimde seçilen noktadan devam.
- Sac kalınlığına göre hız ve delme tablosu, sayaçlar.

### Güvenlik
- Acil stop girişi (NC): basılınca ya da kablo kopunca adım ve torç kesilir.
- Bekletmede torç söner; akış durursa 4 saniyede kendiliğinden söner.
- DURDUR her ekranda; operatör PIN'i ile ayarlar kilitlenir.

### Bağlantı ve kartlar
- USB (bilgisayar ve Android). Telefon, tablet ve tarayıcı için isteğe bağlı ağ kartı (ESP32-C6): eşleştirme ve tek seferde tek cihazda kontrol.
- İsteğe bağlı kafa kartı: sacı bulur, delme ve kesim yüksekliğini ayarlar, arızada makineyi durdurur.
- Kartların yazılımı imzalı güncelleme paketiyle yenilenir.

### Uygulama
- Yeni sürümü kendisi bulur ve kurar.
- Makine olmadan denemek için sanal makine ve 3B sanal tezgah.

### Paketler
- Linux: deb, rpm, Arch, AppImage. Windows: kurulum ve MSI. x64 ve arm64.
- Android: arm64 APK (`-bench` olanda sanal tezgah da var).
- `steels-control-web`: makinenin yanındaki ekransız bilgisayar için tarayıcı sürümü.

### Bilinen sınırlar
- Ağ kartı ve kafa kartı gerçek donanımda denenmedi.
- Ark gerilimiyle yükseklik ayarı (THC) yok.
- Tarayıcıdan yalnızca ağ kartı üzerinden bağlanılır, USB ile bağlanılamaz.
- macOS paketi yok.
