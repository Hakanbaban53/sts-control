# Ağ kartı (ESP32-C6, 16 MB)

| GPIO | İşlev | Nereye |
|---|---|---|
| 21 | Seri TX | ana Pico GP13 |
| 22 | Seri RX | ana Pico GP12 |
| 6 | SCLK | W5500 |
| 7 | MOSI | W5500 |
| 2 | MISO | W5500 |
| 18 | CS | W5500 |
| 19 | INT | W5500 |
| 20 | RST | W5500 |
| 9 | Eşleştir düğmesi | buton, öbür ucu GND. Kart açılırken basılı olmamalı |
| 3 | Durum ışığı | direnç üzerinden LED |
| 0 | Ana Pico'yu yeniden başlatma (isteğe bağlı) | ana Pico RUN (bacak 30) |
| 1 | Kafa Pico'yu yeniden başlatma (isteğe bağlı) | kafa Pico RUN (bacak 30) |

W5500 3,3 V ile beslenir. GND'ler ortaktır.
