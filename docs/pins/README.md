# Pin listeleri

| Kart | Liste | Pinin değiştiği dosya |
|---|---|---|
| Ana Pico (motorlar, torç, acil stop) | [main-pico.md](main-pico.md) | `firmware/pico/grblhal/my_machine_map.h` |
| Kafa Pico (torcun yanındaki kart) | [head-pico.md](head-pico.md) | `firmware/head-card/src/pins.rs` |
| Ağ kartı (ESP32-C6) | [esp32.md](esp32.md) | `firmware/net-card/src/main.rs` |
| Makinedeki gerçek bağlantı | [makine/](makine/) | |

Listeler yazılımdaki pinlerle aynı mı, `cargo sts test all` denetler: pin değişince liste de değişmeli. Yüklü firmware'in pinlerini uygulama da
gösterir: Sistem > Kart > Pinler > "Pinleri karttan oku". Girişlerin yanında telin o anda GND'de mi boşta mı olduğu yazar, bağlantı oradan denenir.

## Hepsi için

- Pico ve ESP pinleri 3,3 V'tur. 5 V, 24 V ya da plazma kaynağı doğrudan bağlanmaz.
- Her soketten bir GND teli geçsin; kartların GND'leri birbirine bağlıdır.
- Uzun giden buton ve switch tellerine kartın yanında 4,7k ile 3,3 V ve 100 nF ile GND: plazmanın paraziti yanlış acil stop yaptırmasın.
- GP numarası ile kartın kenarındaki bacak numarası ayrıdır, listelerde ikisi de yazar.

## İlk ölçüm (torç ve plazma kaynağı kapalı)

1. Yalnızca ana Pico USB'ye takılır, GP10 ile GND arasına köprü konur. `sts17-pico2.uf2` yüklenir: BOOTSEL'e basılı tutup takın, dosyayı açılan sürücüye kopyalayın.
2. Uygulamada Pinler okunur, butonlara basılıp "GND'de / boşta" yazısının değiştiğine bakılır.
3. Motor sürücüleri takılır. 10 mm'lik adımla X ve Y denenir; ters giden eksen Ayarlar > `$3`'ten, birbirine ters çalışan X motorları `$8`'den düzelir.
4. Eksen en az 500 mm yürütülür, gerçek yol ölçülür. Ayarlar > Kalibrasyon'a iki sayı yazılınca adım/mm kendisi düzelir.
5. Eksen giderken acil stop butonuna basılır: motor hemen durmalı, uygulama ACİL STOP yazmalı. Bu geçmeden torç bağlanmaz.
