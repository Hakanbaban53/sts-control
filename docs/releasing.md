# Sürüm yayımlama ve anahtarlar

Uygulama kendini GitHub'daki sürümlerden günceller. Bir sürüm üç adımdır: `Cargo.toml`'da sürümü yükselt, GitHub'da **Release** işini
çalıştır, çıkan taslağı yayımla. Bir kereye mahsus iki anahtar, ikisi için tek parola ve üç gizli değer gerekir; hepsi bu sayfada.

## Bir kez: iki anahtar

Anahtarları kendi bilgisayarınızda üretin. **`.pem` ve `.p12` dosyaları ile parolaları depoya, sohbete ya da e-postaya konmaz.** İkisinin de bir
yedeğini bilgisayardan ayrı bir yerde (USB bellek, parola yöneticisi) saklayın; GitHub'a konan gizli değer oradan geri okunamaz.

İkisinin **parolası aynı** olsun (en az 8 karakter): GitHub'a tek parola konur. Anahtarların kendisi aynı olamaz: Android, uygulamanın listesini
imzalayan anahtar türünü (Ed25519) kabul etmez.

### 1. Uygulama anahtarı

Güncelleyici yalnızca bununla imzalanmış listeyi kabul eder.

```sh
cargo run -p sts-cli -- package key app
```

Parolayı iki kez sorar, `app.pem` dosyasını yazar ve ekrana `app` ile başlayan bir satır basar. O satır gizli değildir: `packaging/update/keys.txt`
içindeki `app -` satırının yerine konur ve commit edilir. Bu satır konana kadar güncelleyici kapalıdır: uygulama internete hiç bağlanmaz, Sistem
sayfasında "Yeni sürümler" bölümü görünmez.

Kartların paketlerini imzalayan `release` ve `backup` anahtarları ayrıdır ve GitHub'a **konmaz** ([İmzalar](remote-control-plan.md)). Bu yüzden GitHub
hesabını ele geçiren biri uygulamaya sahte güncelleme gönderebilir ama kartlara gönderemez. Hesapta iki adımlı doğrulama açık olsun.

### 2. Android anahtarı

Android bir uygulamayı ancak aynı anahtarla imzalanmış yenisiyle günceller.

```sh
keytool -genkeypair -keystore android.p12 -storetype PKCS12 -alias sts -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Steels Control"
base64 -w0 android.p12 > android.p12.txt        # macOS: base64 -i android.p12 -o android.p12.txt
```

Telefonda şu an deneme imzalı bir APK varsa ilk gerçek sürüm onun üstüne kurulmaz: uygulama bir kez kaldırılır, ayarları da silinir.

### 3. GitHub'a koyma

Depoda **Settings > Environments > New environment**, adı `release`. (Ücretsiz hesapta bu bölüm yalnızca herkese açık depoda vardır.)

- **Deployment branches and tags:** "Selected branches and tags", yalnızca `main`.
- **Required reviewers:** isteğe bağlı. Kendinizi seçerseniz imzalamadan önce GitHub size sorar.
- **Environment secrets:** aşağıdaki üçü.

| Ad | İçine ne konur |
|---|---|
| `STS_APP_KEY` | `app.pem` dosyasının bütün metni, `-----BEGIN` ve `-----END` satırlarıyla |
| `ANDROID_KEYSTORE_BASE64` | `android.p12.txt` dosyasının içindeki tek satır |
| `SIGNING_PASSWORD` | iki anahtarı üretirken yazılan ortak parola |

Bunları **Settings > Secrets and variables > Actions** altına (depo geneline) koymayın: oradakileri her dalın çalışması okuyabilir. Sonra
`android.p12.txt` dosyasını silin.

## Her sürümde

1. `Cargo.toml` içinde `[workspace.package]` altındaki `version` yükseltilir. Deneme sürümü için `0.3.0-beta.1` gibi yazılır; onu yalnızca
   "Deneme sürümleri de" seçeneğini açanlar görür.
2. `CHANGELOG.md` içinde "Yayımlanmadı" başlığı `## v0.3.0` olur. O bölüm sürümün notu olarak GitHub'a gider ve uygulamada "Yenilikler" altında çıkar.
3. İkisi `main`'e girince **Actions > Release > Run workflow**, "draft" kutusu işaretli gelir. Testler geçer, bütün paketler derlenir, imzalanır, bir taslak çıkar.
   Kutunun işaretini kaldırırsanız yalnızca paketler derlenir; çalışmanın altından indirilip denenir, anahtar gerekmez.
4. **Releases** altındaki taslağa bakın, bir paketi kurup deneyin, **Publish release**'e basın. Uygulamalar günde bir baktığı için bir gün içinde görür.

Yayımlanan sürümün dosyaları sonradan değiştirilmez: imzalı liste onları tanımaz. Hatalı çıkan sürüm GitHub'da silinir ya da yeniden taslağa çevrilir,
düzeltilmişi yeni numarayla çıkar. Uygulama kendiliğinden eski sürüme dönmez.

## Paketler

| Dosya | Kime | Kendini nasıl günceller |
|---|---|---|
| `…-linux-x64.AppImage`, `arm64` | her Linux; kurulmaz, çalıştırılır | dosyayı yenisiyle değiştirir |
| `….deb`, `….rpm`, `….pkg.tar.zst` | Debian/Ubuntu, Fedora/openSUSE, Arch/CachyOS | parolayı sistem sorar, paketi sistemin kendi yöneticisi kurar |
| `…-windows-x64-setup.exe`, `arm64` | Windows, tek kullanıcı, yönetici izni istemez | sormadan kurar, yeniden açar |
| `….msi` | Windows, bilgisayardaki herkes | Windows yönetici izni ister |
| `…-android-arm64.apk` | telefon ve tablet; `-bench` olanda sanal tezgah da var | Android sorar |
| `steels-control-web-…` | makinenin yanında ekransız duran bilgisayar; arayüz ağdaki tarayıcılarda açılır | kendini güncellemez, yeni paket elle kurulur |

`steels-control.sig` imzalı listedir, kurulmaz; silinirse uygulamalar o sürümü görmez.

Windows'un "bilgisayarınızı korudu" uyarısı çıkar: Windows'un tanıdığı imza sertifikası ücretlidir ve yoktur. "Ek bilgi > Yine de çalıştır" ile geçilir.

## Anahtar kaybolursa ya da çalınırsa

- **Uygulama anahtarını değiştirme:** `keys.txt` içinde birden çok `app` satırı olabilir. Yeni anahtarın satırı eskisinin altına eklenir, eskisiyle
  imzalanmış bir sürüm çıkarılır. Herkes onu kurduktan sonra GitHub'daki değerler yenisiyle değiştirilir ve eski satır silinir.
- **Kaybolduysa:** eski anahtar olmadan kurulu uygulamalar yenisini kabul etmez, herkes yeni paketi bir kez elle kurar.
- **Çalındıysa:** GitHub'daki üç değer silinir, bilinmeyen sürüm varsa kaldırılır, yeni anahtarlı paket elle dağıtılır.
- **Android anahtarı** değişirse uygulama kaldırılıp yeniden kurulur.

## Yayımlamadan deneme

Güncelleyici yalnızca deneme derlemelerinde başka bir adrese bakar. İki değer derlerken verilir ve her iki sürümde de aynı olmalıdır:

```sh
export STS_KEYS="app <deneme anahtarının satırı>" STS_UPDATE_URL="http://127.0.0.1:8099/releases"
cargo sts package                       # eski sürüm; kurup açın
# Cargo.toml'da sürümü yükseltin, yeniden `cargo sts package`; yeni paketleri boş bir klasöre koyun
cargo run -p sts-cli -- package list <klasör> --key app.pem
python3 -m http.server 8099 -d <klasör>
```

`<klasör>/releases` dosyası GitHub'ın yanıtı gibi yazılır:

```json
[{"tag_name": "v0.2.0", "draft": false, "prerelease": false, "html_url": "http://127.0.0.1:8099/", "body": "Notlar", "assets": [
  {"name": "steels-control.sig", "browser_download_url": "http://127.0.0.1:8099/steels-control.sig"},
  {"name": "steels-control-0.2.0-linux-x64.AppImage", "browser_download_url": "http://127.0.0.1:8099/steels-control-0.2.0-linux-x64.AppImage"}]}]
```
