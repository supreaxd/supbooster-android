# SupBoost Android v1.6.1 — Phone ⇄ phone account transfer

> **EN** · [TR](#türkçe) · [RU](#русский)

## English

### Highlights

- **Phone ⇄ phone transfer:** the phone's own remote server now implements
  `accounts.transfer`, so a paired device can pull this phone's accounts the
  same way it pulls them from the desktop. Steam **session tokens** and Guard
  secrets are exported, **passwords never are**.
- **Fixes "Unknown method 'accounts.transfer'":** importing from another phone
  failed when that phone ran an older build. Both devices must run **1.6.1** or
  newer for the transfer to work.
- Requires the `full` remote scope; every transfer is written to the device
  audit log and the receiver asks for confirmation before importing.
- Existing accounts are updated in place, new ones are added, and the sender's
  game list is copied when the receiving account has none.

### From 1.6.0

- Card-drop notifications with account, game, card name and market price.
- Login/boost error notifications and optional status notifications.
- Dedicated `supboost_events` channel, language-aware titles, bodies and channel
  name (EN/TR/RU), plus a **Send test notification** button.

## Türkçe

### Öne çıkanlar

- **Telefon ⇄ telefon aktarım:** telefonun kendi uzak sunucusu artık
  `accounts.transfer` metodunu sunuyor; eşleşmiş bir cihaz, masaüstünden
  aktarır gibi bu telefondan da hesap çekebiliyor. Steam **oturum anahtarları**
  ve Guard gizli anahtarları aktarılır, **şifreler asla aktarılmaz**.
- **"Unknown method 'accounts.transfer'" hatası giderildi:** eski sürüm çalışan
  bir telefondan içe aktarma başarısız oluyordu. Aktarım için iki cihazın da
  **1.6.1** veya daha yeni olması gerekir.
- `full` uzak kapsamı gerekir; her aktarım cihaz denetim kaydına yazılır ve
  alıcı, içe aktarmadan önce onay ister.
- Var olan hesaplar güncellenir, yenileri eklenir; alıcı hesapta oyun listesi
  yoksa gönderenin listesi kopyalanır.

### 1.6.0'dan

- Hesap, oyun, kart adı ve pazar fiyatı içeren kart düşürme bildirimleri.
- Giriş/boost hata bildirimleri ve isteğe bağlı durum bildirimleri.
- Ayrı `supboost_events` kanalı, dile göre (EN/TR/RU) başlık, gövde ve kanal
  adı; ayrıca **Test bildirimi gönder** düğmesi.

## Русский

### Главное

- **Передача между телефонами:** собственный удалённый сервер телефона теперь
  поддерживает `accounts.transfer`, поэтому сопряжённое устройство может
  забрать аккаунты так же, как с компьютера. Передаются **токены сессии**
  Steam и секреты Guard, **пароли не передаются никогда**.
- **Исправлена ошибка «Unknown method 'accounts.transfer'»:** импорт с другого
  телефона не работал, если на нём была старая сборка. Для передачи нужна
  версия **1.6.1** или новее на обоих устройствах.
- Требуется область `full`; каждая передача записывается в журнал аудита
  устройства, а получатель подтверждает импорт.
- Существующие аккаунты обновляются, новые добавляются; если у получателя нет
  списка игр, он копируется у отправителя.

### Из 1.6.0

- Уведомления о выпадении карточек с аккаунтом, игрой, картой и ценой.
- Уведомления об ошибках входа/буста и необязательные уведомления о статусе.
- Отдельный канал `supboost_events`, локализованные заголовки, текст и имя
  канала (EN/TR/RU), кнопка **Отправить тестовое уведомление**.
