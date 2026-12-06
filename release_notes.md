# SupBoost Android v1.6.3 - Soft dock animation, persistent hours

> **EN** | [TR](#türkçe) | [RU](#русский)

## English

### Highlights

- **Soft dock animation:** opening and closing the floating dock now takes
  0.3 s. The compact row fades while the panel grows upward into the 3x3 grid,
  and closing reverses the same motion. The outgoing layout stops responding to
  taps, so a fast tap cannot hit an invisible row.
- **Boost hours are saved when you leave:** `hours_boosted` for every account
  and each game's `boosted_hours` are flushed to the config as soon as the app
  goes to the background, plus every 2 minutes while boosting. Leaving and
  reopening the app (even force-stopping the process) keeps the per-account
  totals instead of resetting them.
- **More room under the clock:** the top bar reserves 6 dp more space below the
  status bar, so the clock and battery no longer touch the SupBoost header on
  phones with taller status bars.

### Upgrading

Install over 1.6.2. Accounts, tokens, settings and the saved hours are kept.

## Türkçe

### Öne çıkanlar

- **Yumuşak dock animasyonu:** yüzen dock artık 0.3 saniyede açılıp kapanıyor.
  Kompakt satır sönerken panel yukarı doğru 3x3 ızgaraya açılıyor; kapanırken
  aynı hareket geri sarıyor. Kapanan düzen dokunmaya cevap vermiyor, böylece
  hızlı bir dokunuş görünmeyen bir satıra denk gelmiyor.
- **Saatler uygulamadan çıkarken kaydediliyor:** her hesabın `hours_boosted`
  değeri ve oyun bazlı `boosted_hours` değeri uygulama arka plana geçer geçmez
  config'e yazılıyor; ayrıca kasma sırasında 2 dakikada bir kaydediliyor.
  Çıkıp girince (süreç zorla kapatılsa bile) hesap toplamları sıfırlanmıyor.
- **Saat ile menü arasına boşluk:** üst panel durum çubuğunun altına 6 dp daha
  boşluk bırakıyor; saat ve pil, uzun durum çubuğu olan telefonlarda SupBoost
  başlığına değmiyor.

### Güncelleme

1.6.2 üzerine kurun. Hesaplar, anahtarlar, ayarlar ve kayıtlı saatler korunur.

## Русский

### Главное

- **Мягкая анимация дока:** открытие и закрытие плавающего дока теперь занимает
  0,3 с. Компактная строка плавно исчезает, а панель раскрывается вверх в сетку
  3x3; закрытие повторяет движение в обратном порядке. Уходящий слой не
  реагирует на нажатия, поэтому быстрый тап не попадёт в невидимую строку.
- **Часы сохраняются при выходе:** `hours_boosted` каждого аккаунта и
  `boosted_hours` каждой игры записываются в конфиг сразу при уходе приложения
  в фон и каждые 2 минуты во время буста. Выход и повторный вход (даже
  принудительное завершение процесса) больше не сбрасывают суммы по аккаунтам.
- **Больше места под часами:** верхняя панель резервирует на 6 dp больше под
  строкой состояния, поэтому время и батарея не касаются заголовка SupBoost
  на телефонах с высокой строкой состояния.

### Обновление

Устанавливается поверх 1.6.2. Аккаунты, токены, настройки и сохранённые часы
остаются на месте.
