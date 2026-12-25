# Başkalarının eserleri

Bu depodaki kod GPL-3.0-or-later'dır ([LICENSE](LICENSE)). İçindeki şu dosyalar başkalarınındır ve kendi lisansları geçerlidir:

| Dosya | Kaynak | Lisans |
|---|---|---|
| `crates/sts-ui/assets/Inter-*.otf` | [Inter](https://github.com/rsms/inter), The Inter Project Authors. Yalnızca gereken harfler bırakıldı | SIL Open Font License 1.1, [LICENSE-Inter.txt](crates/sts-ui/assets/LICENSE-Inter.txt) |
| `sim/pico/vendor/bootrom-b1.mjs` | RP2040 B1 bootrom, Raspberry Pi; [rp2040js](https://github.com/wokwi/rp2040js) deposundan. Yalnızca sanal Pico testlerinde kullanılır | BSD-3-Clause, aşağıda |

Derlemede indirilenler depoda durmaz: [grblHAL](https://github.com/grblHAL) (GPL-3.0; ana kartın firmware'i bu yüzden GPL olmak zorundadır),
Pico SDK (BSD-3-Clause) ve `Cargo.lock` ile `package-lock.json`'daki kütüphaneler.

SteelsCAM, AJANCAM ve AJAN adları, okunan dosya biçimlerini anlatmak için geçer. Bu projenin AJAN ile bir bağı yoktur.

## RP2040 bootrom

```
Copyright (c) 2020 Raspberry Pi (Trading) Ltd.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the
following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following
   disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following
   disclaimer in the documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products
   derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES,
INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY,
WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```
