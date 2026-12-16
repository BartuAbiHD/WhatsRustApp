# WhatsRustApp

[English](README.md)

WhatsApp için Rust ile yazılan, resmi olmayan bir Windows masaüstü istemcisi. 0.1.0 sürümünün (`whatsapp-rs-desktop`) verileri ilk açılışta taşınır.

**Durum: erken aşama (0.2.0).** Planlanan tüm fazlar tamamlandı. Ayrıntılar: [plan.md](plan.md).

> WhatsApp veya Meta ile bağlantılı değildir. Resmi olmayan istemciler WhatsApp Hizmet Koşulları'na aykırıdır, hesabınız kapatılabilir. Ayrı bir test numarası kullanın.

## Özellikler
- QR kodu veya telefonla eşleştirme koduyla bağlanma
- Sohbet listesi, konuşmalar, metin gönderme
- İletildi/okundu işaretleri, okunmamış sayısı, açık sohbet için okundu bilgisi
- Bağlanırken geçmiş senkronizasyonu
- Fotoğraf ve çıkartmalar sohbette görünür; sesli mesaj ve ses dosyaları sohbetin içinde çalınır (oynat, duraklat, ileri sar); video ve belgeler tıklayınca iner ve varsayılan programda açılır
- Süresi dolan ekler tıklanınca telefondan yeniden istenebilir
- Eklerin yanında fareyle üzerine gelince hızlı ilet düğmesi çıkar; kayıtlı olmayan kişilerin adının başında `~` bulunur
- Fotoğraf, video, ses ve belge gönderme (en fazla 100 MB): **Attach**, sürükle-bırak veya görsel için Ctrl+V
- Alıntılı yanıt, tepki, düzenleme (15 dakika), herkesten veya kendinizden silme, iletme
- Emoji seçici (emojiler tek renk çizilir)
- Grup bilgisi; yöneticiler adı değiştirebilir, üye ekleyip çıkarabilir, rol değiştirebilir; gruptan ayrılma; `@` ile üyeden bahsetme
- Yazıyor ve çevrimiçi / son görülme
- Sabitleme, arşivleme, sessize alma (sohbete sağ tık); sohbet ve mesaj metni arama
- Okunmamış noktalı bildirim alanı simgesi ve Windows bildirimleri (mesaj metni tepsi menüsünden gizlenebilir)
- Ayarlar: açık, koyu veya sistem teması, Türkçe veya İngilizce, yazı boyutu, bildirim metnini gizleme, indirilen medyayı temizleme
- Ekran okuyucular için adlandırılmış denetimler (bir ekran okuyucuyla denenmedi)

Kısayollar: **Ctrl+F** arama, **Ctrl+Tab** / **Ctrl+Shift+Tab** sonraki veya önceki sohbet, **Ctrl+I** grup bilgisi, **Esc** vazgeç veya kapat, **Ctrl+Q** çık. Pencereyi kapatınca uygulama bildirim alanında çalışmaya devam eder.

Pencere odaktayken kişileriniz sizi çevrimiçi görür ve yazdığınızda bunu fark eder.

Desteklenmeyenler: sesli mesaj kaydetme, çıkartma gönderme, hareketli çıkartmalar.

Arayüz şimdilik İngilizcedir.

## Çalıştırma

Rust 1.95 veya üstü gerekir.

```powershell
cargo run --release
```

Hesap ve ağ kullanmadan örnek veriyle:

```powershell
cargo run --release -- --demo
```

Telefonda: WhatsApp > Bağlı cihazlar > Cihaz bağla. **Enter** gönderir, **Shift+Enter** yeni satır açar, mesaja (veya eke) sağ tıklayınca işlemler açılır. Açık olan sohbet için okundu bilgisi gönderilir.

## Kurulum ve paketleme

```powershell
pwsh -File packaging\build.ps1
```

Komut `dist\` klasörüne taşınabilir bir zip ve [Inno Setup 6](https://jrsoftware.org/isinfo.php) kuruluysa kullanıcıya özel bir kurulum dosyası yazar. Dosyalar kod imzalı değildir, bu yüzden Windows SmartScreen uyarır. Kaldırma işlemi veri klasörünü silmez; bağlantıyı kesip silmek için önce **Çıkış yap** kullanın.

## Verileriniz

Uygulama, Windows bildirim gösterebilsin diye tek bir kayıt defteri değeri yazar: `HKCU\\Software\\Classes\\AppUserModelId\\WhatsRustApp`.

Dosyalar `%LOCALAPPDATA%\WhatsRustApp` klasöründedir.

- `messages.db`: adlar ve mesaj metinleri şifrelidir; anahtar (`messages.key`) Windows DPAPI ile kullanıcınıza bağlı korunur. Sohbet kimlikleri (telefon numarası içerir), zamanlar ve sayılar şifreli değildir.
- `media\\`: indirilen ve gönderilen ekler; başka programlar açabilsin diye **şifreli değildir**.
- `session.db`: hesap anahtarları, **şifreli değildir**. Okuyabilen biri bağlı cihazınız gibi davranabilir.

`settings.txt` tercihlerinizi tutar.

**Çıkış yap** cihazın bağlantısını kaldırır, geçmişi ve indirilen medyayı siler. Cihazı telefondan kaldırırsanız da aynısı olur.

## Diğer

[Katkı](CONTRIBUTING.md) · [Güvenlik](SECURITY.md) · [Değişiklikler](CHANGELOG.md) · [Üçüncü taraf bildirimleri](THIRD_PARTY_NOTICES.md) · [Geliştirici notları](.ai/README.md) · [Lisans](LICENSE) (MIT)
