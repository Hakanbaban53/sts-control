# Kafa Pico (Pico 2)

Bacak: kartın kenarındaki sıra numarası, USB yukarıdayken sol üst 1, sağ üst 40.
**Plazma kaynağına giden iki hat (GP10 ve GP11) yalıtılmadan bağlanmaz.**

**Ana Pico'ya**

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 0 | 1 | Seri TX | ana GP21 |
| 1 | 2 | Seri RX | ana GP20 |
| 2 | 4 | KES (CUT) | ana GP17; 4,7k ile GND, tel koparsa kesmez |
| 3 | 5 | HAZIR (READY) | ana GP14 |
| 4 | 6 | SAĞLAM (HEALTHY) | ana GP19 |
| GND | 3 | | |

**Torcu kaldıran motor** (5 V tampondan geçer, 74HCT245 gibi)

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 6 | 9 | Adım | sürücü PUL |
| 7 | 10 | Yön (1 = yukarı) | sürücü DIR |
| 8 | 11 | Enable (0 = açık) | sürücü ENA |
| GND | 8 | | |

**Plazma kaynağı**

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 10 | 14 | Torç tetiği (1 = yak) | optokuplör ya da röle, YALITIM ŞART; 4,7k ile GND |
| 11 | 15 | Ark tamam (GND = ark var) | optokuplör ya da kaynağın kuru kontağı, YALITIM ŞART |
| GND | 13 | | |

**Switch'ler**

| GP | Bacak | İşlev | Nereye |
|---|---|---|---|
| 5 | 7 | Acil stop | ana GP10 ile aynı NC buton |
| 12 | 16 | Sac algılama (GND = değiyor) | optokuplör |
| 13 | 17 | Torç çarpması | NC switch, öbür ucu GND; yoksa GND'ye köprü |
| 14 | 19 | Üst limit | NC switch, öbür ucu GND |
| GND | 18 | | |

İleride için ayrılan boş pinler: 16 hava, 17 fan, 18 uyarı lambası, 26 ark voltajı (yalıtılmış ve en çok 3 V'a bölünmüş).
