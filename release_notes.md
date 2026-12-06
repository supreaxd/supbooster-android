# SupBoost Android v1.6.2 - UI polish, fast launch, drop values

> **EN** | [TR](#türkçe) | [RU](#русский)

## English

### Highlights

- **Fast, reliable cold start:** the app no longer waits on a JNI call while
  building its first frame. The status bar height is published by
  `MainActivity` before the native surface is created, so the dashboard opens
  immediately (measured ~200 ms in `am start -W`) instead of timing out on a
  black screen.
- **Clock and battery are visible again:** the top bar reserves the status bar
  inset, so the time/battery icons no longer overlap the SupBoost header.
- **Floating dock redesign:** the navigation is now a rounded card that hovers
  above the content, with 48 dp touch targets. Expanding it shows a clean 3x3
  grid (Panel, Drops, Items, Trade, Accounts, Logs, Bot, PC, Settings) without
  squeezing the labels; **Hide tabs** collapses it again.
- **Boost hours that persist:** accounts now show `N min` instead of `0 hours`
  while they are actively boosting. `hours_boosted` and each game's
  `boosted_hours` are written to the config every 5 minutes and when the
  service stops, so restarting the app no longer resets the counters.
- **Localized notifications:** the notification channel, title, "starting"
  text and the **Stop/Durdur/Стоп** action follow the in-app language
  (English/Turkish/Russian). Service start no longer blocks the notification.
- **Card-drop values:** the badge scan now uses the account's Steam web session
  (previously it silently found 0 games) and parses game names correctly. Every
  drop row shows an estimated value (e.g. `FOR HONOR - 6 cards - ≈ $0.33`) and
  the section header shows the total, based on cached Steam Market card prices.
- **Export to PC:** next to **Import from PC** there is now **Export to PC**.
  It sends this phone's accounts (Steam session tokens, Guard secrets and games)
  to a paired PC running 1.5.5 or newer. **Passwords are never sent.**

### Upgrading

Install over 1.6.1. Accounts, tokens, settings and cached inventory are kept.
The PC must run SupBoost 1.5.5 (Windows/Linux) to accept **Export to PC**;
phone-to-phone transfer still needs both phones on 1.6.1+.

## Türkçe

### Öne çıkanlar

- **Hızlı ve güvenilir soğuk açılış:** uygulama ilk kareyi oluştururken JNI
  çağrısı beklemiyor. Durum çubuğu yüksekliği `MainActivity` tarafından yerel
  yüzey oluşmadan önce bildiriliyor; dashboard siyah ekranda takılmak yerine
  hemen açılıyor (`am start -W` ile ~200 ms ölçüldü).
- **Saat ve pil yeniden görünür:** üst panel durum çubuğu kadar boşluk
  bırakıyor; saat/pil artık SupBoost başlığıyla çakışmıyor.
- **Yüzen dock yenilendi:** navigasyon, içeriğin üzerinde duran yuvarlatılmış
  bir kart oldu ve 48 dp dokunma hedefleri kullanıyor. Genişletilince
  (Panel, Drops, Items, Trade, Accounts, Logs, Bot, PC, Settings) 3x3 ızgara
  etiketleri sıkıştırmadan görünüyor; **Hide tabs** ile tekrar daralıyor.
- **Kalıcı kasma saatleri:** aktif hesaplar `0 hours` yerine `N min` gösteriyor.
  `hours_boosted` ve her oyunun `boosted_hours` değeri 5 dakikada bir ve servis
  dururken config'e yazılıyor; uygulama yeniden başlayınca sayaçlar sıfırlanmıyor.
- **Dile duyarlı bildirimler:** kanal adı, başlık, başlangıç metni ve
  **Stop/Durdur/Стоп** aksiyonu uygulama diline (EN/TR/RU) uyuyor. Servis
  başlarken bildirim artık ana thread'i beklemiyor.
- **Düşen kart değerleri:** rozet taraması artık hesabın Steam web oturumunu
  kullanıyor (önceden sessizce 0 oyun buluyordu) ve oyun adlarını doğru
  çözümlüyor. Her satırda önbellekteki Steam Market kart fiyatlarına dayalı
  tahmini değer (örn. `FOR HONOR - 6 kart - ≈ $0.33`), başlıkta toplam gösteriliyor.
- **PC'ye aktar:** **Import from PC** yanına **Export to PC** eklendi. Bu
  telefondaki hesapları (Steam oturum anahtarları, Guard gizli anahtarları ve
  oyunlar) 1.5.5 veya daha yeni sürümü çalıştıran eşleşmiş PC'ye gönderir.
  **Şifreler asla gönderilmez.**

### Güncelleme

1.6.1 üzerine kurun. Hesaplar, anahtarlar, ayarlar ve önbellek korunur.
**Export to PC** için PC'de SupBoost 1.5.5 (Windows/Linux) gerekir;
telefon-telefon aktarımı için iki telefon da 1.6.1+ olmalıdır.

## Русский

### Главное

- **Быстрый и надёжный холодный старт:** приложение больше не ждёт JNI-вызов
  при построении первого кадра. Высота строки состояния передаётся из
  `MainActivity` до создания нативной поверхности, поэтому панель открывается
  сразу (~200 мс в `am start -W`) вместо зависания на чёрном экране.
- **Часы и батарея снова видны:** верхняя панель учитывает отступ строки
  состояния, иконки времени/батареи больше не перекрывают заголовок SupBoost.
- **Обновлён плавающий док:** навигация стала скруглённой карточкой над
  контентом с зонами нажатия 48 dp. В развёрнутом виде — аккуратная сетка 3x3
  (Panel, Drops, Items, Trade, Accounts, Logs, Bot, PC, Settings) без сжатия
  подписей; **Hide tabs** сворачивает её обратно.
- **Часы буста сохраняются:** активные аккаунты показывают `N min` вместо
  `0 hours`. `hours_boosted` и `boosted_hours` каждой игры записываются в
  конфиг каждые 5 минут и при остановке сервиса, поэтому перезапуск больше
  не сбрасывает счётчики.
- **Локализованные уведомления:** канал, заголовок, текст запуска и действие
  **Stop/Durdur/Стоп** следуют языку приложения (EN/TR/RU). Запуск сервиса
  больше не задерживает появление уведомления.
- **Стоимость дропов:** сканирование бейджей теперь использует веб-сессию
  аккаунта (раньше молча находило 0 игр) и правильно разбирает названия.
  В каждой строке показывается оценка (например, `FOR HONOR - 6 карт -
  ≈ $0.33`), в заголовке — сумма, на основе кэшированных цен Steam Market.
- **Экспорт на ПК:** рядом с **Import from PC** появилась кнопка
  **Export to PC**. Она отправляет аккаунты телефона (токены сессии Steam,
  секреты Guard и игры) на сопряжённый ПК с версией 1.5.5 или новее.
  **Пароли никогда не отправляются.**

### Обновление

Устанавливается поверх 1.6.1. Аккаунты, токены, настройки и кэш сохраняются.
Для **Export to PC** на ПК нужен SupBoost 1.5.5 (Windows/Linux);
для передачи телефон-телефон оба устройства должны быть на 1.6.1+.
