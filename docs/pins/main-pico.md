# Ana Pico (Pico 2)

Sıra, soketlere ayrılacak gibidir. Bacak: kartın kenarındaki sıra numarası, USB yukarıdayken sol üst 1, sağ üst 40.

**X motoru 1**

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 0 | 1 | X yön | sürücü DIR |
| 1 | 2 | X adım | sürücü PUL |
| 2 | 4 | X enable (0 = açık) | sürücü ENA |
| GND | 3 | | |

**X motoru 2** (köprünün öbür ucu, 1. motorun tersine döner)

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 16 | 21 | X2 yön | sürücü DIR |
| 18 | 24 | X2 adım | sürücü PUL |
| 3 | 5 | X2 enable (0 = açık) | sürücü ENA |
| GND | 23 | | |

Eski kablolamada bu sürücünün PUL teli GP1'dedir ve öyle de çalışır, iki pin aynı adımı verir. Teller yenilenirken **GP18'e takılsın**: köprünün
kendini hizalaması ileride yalnızca böyle açılabilir.

**Y motoru**

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 4 | 6 | Y yön | sürücü DIR |
| 5 | 7 | Y adım | sürücü PUL |
| 8 | 11 | Y enable (0 = açık) | sürücü ENA |
| GND | 8 | | |

**Torç**

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 17 | 22 | Torç (1 = yak) | röle ya da optokuplör. Kafa kartı takılınca kafa GP2 |
| GND | 23 | | |

GP17 ile GND arasına 4,7k: kart açılırken torç yanmasın. Röle modülü 1'de çeken türden olmalı; 0'da çeken modül açılışta torcu yakar.

**Acil stop ve butonlar**

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 10 | 14 | Acil stop | NC buton, öbür ucu GND. Basınca ya da tel kopunca makine durur |
| 11 | 15 | Beklet butonu | NO buton, öbür ucu GND (isteğe bağlı) |
| 15 | 20 | Başlat butonu | NO buton, öbür ucu GND (isteğe bağlı) |
| GND | 13, 18 | | |

**Limit switch'ler** (henüz takılı değil, `$21` ve `$22` kapalı)

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 7 | 10 | X limit | NC switch, öbür ucu GND |
| 9 | 12 | X2 limit | NC switch, öbür ucu GND. Köprü hizalaması açılınca kullanılır |
| 6 | 9 | Y limit | NC switch, öbür ucu GND |

**Kafa kartı** (takılınca `$450=1`)

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 14 | 19 | HAZIR (READY) | kafa GP3; 4,7k ile GND |
| 19 | 25 | SAĞLAM (HEALTHY) | kafa GP4; 4,7k ile GND |
| 20 | 26 | Seri TX | kafa GP1 |
| 21 | 27 | Seri RX | kafa GP0 |
| GND | 28 | | |

**Ağ kartı**

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 12 | 16 | Seri TX | ESP32 GPIO22 |
| 13 | 17 | Seri RX | ESP32 GPIO21 |
| RUN | 30 | Yeniden başlatma (isteğe bağlı) | ESP32 GPIO0 |
| GND | 18 | | |

**SD kart** (3,3 V'luk modül)

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 22 | 29 | CS | SD CS |
| 26 | 31 | SCK | SD SCK |
| 27 | 32 | MOSI | SD MOSI |
| 28 | 34 | MISO | SD MISO |
| 3V3 | 36 | besleme | SD 3V3 |
| GND | 38 | | |

GP23, 24, 25 ve 29 kartın içindedir, dışarı çıkmaz.
