# SupBoost Android v1.5.9 — Compact tabs, bulk game editing, full localization

> **EN** · [TR](#türkçe) · [RU](#русский)

## English

### Highlights

- **Compact bottom navigation:** the bar now defaults to the four most-used
  tabs (Panel, Drops, Items, Accounts) plus an **All** button. Tap **All** to
  expand the full 3×3 grid and **Hide tabs** to collapse it again, so the
  content gets more room on small screens.
- **Bulk game editing:** the account game editor has **Add all games** and
  **Clear all** buttons, plus an unsaved-changes indicator. *Add all games*
  selects the whole Steam library (verified with 111 games).
- **Full localization:** service status, remote schema labels/groups and enum
  options now follow the selected language, so English no longer shows stray
  Turkish strings.
- **PC tab polish:** the desktop connection screen fits narrow phones, and a
  stale PC token is cleared automatically after an auth failure so you can
  pair again without digging through settings.
- **PC Connection client:** open the **PC** tab, probe the desktop certificate,
  pair once with the code shown on the PC, then mirror status, accounts,
  settings and logs and run the same actions.

### Notes

- The foreground service keeps boosting and the connection alive with the
  screen off and under Doze; battery-optimization exemption and a partial wake
  lock are requested on first run.
- Credentials stay encrypted at rest with an app-local ChaCha20-Poly1305 key.
- Remote control is off by default on both sides.

### Install

Download `SupBoost-Android-1.5.9.apk` and sideload it (`arm64-v8a`,
Android 8.0+). It upgrades 1.5.8 in place and keeps accounts and settings.

---

## Türkçe

### Öne çıkanlar

- **Kompakt alt gezinme:** çubuk artık varsayılan olarak en çok kullanılan dört
  sekmeyi (Panel, Drops, Items, Hesaplar) ve bir **All** düğmesini gösterir.
  **All** ile tam 3×3 ızgarayı açın, **Hide tabs** ile yeniden küçültün; küçük
  ekranlarda içeriğe daha fazla yer kalır.
- **Toplu oyun düzenleme:** hesap oyun düzenleyicisinde **Add all games** ve
  **Clear all** düğmeleri ile kaydedilmemiş değişiklik göstergesi var.
  *Add all games* tüm Steam kütüphanesini seçer (111 oyunla doğrulandı).
- **Tam yerelleştirme:** servis durumu, uzak şema etiketleri/grupları ve enum
  seçenekleri artık seçilen dili izler; İngilizce arayüzde Türkçe metin kalmaz.
- **PC sekmesi düzeni:** masaüstü bağlantı ekranı dar telefonlara sığar ve
  kimlik doğrulama hatasından sonra eski PC token'ı otomatik temizlenir; ayarları
  kurcalamadan yeniden eşleştirebilirsiniz.
- **PC Bağlantısı istemcisi:** **PC** sekmesini açın, masaüstü sertifikasını
  yoklayın, PC'deki kodla bir kez eşleştirin; ardından durum, hesaplar, ayarlar
  ve logları yansıtıp aynı aksiyonları çalıştırın.

### Notlar

- Ön plan servisi ekran kapalı ve Doze altında boosting ile bağlantıyı sürdürür;
  ilk çalıştırmada pil optimizasyonu muafiyeti ve partial wake lock istenir.
- Kimlik bilgileri uygulama anahtarıyla ChaCha20-Poly1305 ile şifreli tutulur.
- Uzaktan yönetim iki tarafta da varsayılan olarak kapalıdır.

### Kurulum

`SupBoost-Android-1.5.9.apk` dosyasını indirip yükleyin (`arm64-v8a`,
Android 8.0+). 1.5.8 üzerine kurulur, hesaplar ve ayarlar korunur.

---

## Русский

### Главное

- **Компактная нижняя навигация:** по умолчанию видны четыре самые нужные
  вкладки (Панель, Дропы, Предметы, Аккаунты) и кнопка **All**. **All**
  раскрывает сетку 3×3, **Hide tabs** снова сворачивает её — на маленьких
  экранах остаётся больше места.
- **Массовое редактирование игр:** в редакторе игр аккаунта появились кнопки
  **Add all games** и **Clear all**, а также индикатор несохранённых
  изменений. *Add all games* выбирает всю библиотеку Steam (проверено на 111
  играх).
- **Полная локализация:** статус сервиса, подписи/группы удалённой схемы и
  варианты enum следуют выбранному языку; в английском интерфейсе больше нет
  турецких строк.
- **Доработка вкладки PC:** экран подключения к ПК помещается на узких
  телефонах, а устаревший токен ПК очищается после ошибки авторизации, поэтому
  сопряжение можно повторить без правки настроек.
- **Клиент «Подключение к ПК»:** откройте вкладку **PC**, проверьте сертификат
  ПК, сопрягите по коду с ПК, затем зеркалируйте состояние, аккаунты, настройки
  и логи и выполняйте те же действия.

### Примечания

- Foreground-сервис продолжает буст и соединение при выключенном экране и в
  Doze; при первом запуске запрашивается исключение из оптимизации батареи и
  partial wake lock.
- Учётные данные хранятся зашифрованными ключом приложения
  (ChaCha20-Poly1305).
- Удалённое управление по умолчанию выключено с обеих сторон.

### Установка

Скачайте `SupBoost-Android-1.5.9.apk` и установите вручную (`arm64-v8a`,
Android 8.0+). Обновляет 1.5.8 на месте, аккаунты и настройки сохраняются.
