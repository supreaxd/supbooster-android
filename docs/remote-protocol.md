# SupBoost Remote Protocol v1

PC (SupBoost) ile telefon (SupBoost Android) arasındaki uzaktan yönetim protokolü.

- Taşıyıcı: TCP (Wi-Fi, USB tethering, ADB forward, Tailscale/WAN). BLE ileride aynı
  çerçeveyle eklenecek.
- Şifreleme: TLS 1.2+ (rustls). Sunucu kendinden imzalı sertifika üretir; istemci
  sertifikanın SHA-256 parmak izini eşleştirme sırasında kaydeder ve her bağlantıda
  doğrular (pinning).
- Parmak izi biçimi: **sertifika DER'inin SHA-256'sı, küçük harf hex** (64 karakter,
  ayraçsız). PC karşılaştırırken büyük/küçük harf ve `:` ayraçlarını tolere eder.
- Varsayılan port: `8765`.
- Sunucu yalnızca telefonda **Ayarlar → Mobil Bağlantı → Uzaktan yönetimi aç**
  işaretlendiğinde dinler; varsayılan kapalıdır.

## İki yön

Aynı protokol iki yönde de kullanılır:

- **PC → telefon (Mobile Connection):** telefon sunucu, PC istemci.
- **Telefon → PC (PC Connection):** PC sunucu, telefon istemci. PC'de
  **Ayarlar → PC Bağlantısı** bölümünden açılır; telefon uygulamasında **PC**
  sekmesinden bağlanılır. PC sunucusu `platform: "windows"` ve `pc-` önekli
  `server_id` döndürür; yöntem listesi aynıdır.

Her iki yönde de TLS + SHA-256 parmak izi pinleme, 6 haneli tek kullanımlık
eşleştirme kodu, cihaz başına token ve kapsam denetimi geçerlidir. Token'lar PC
tarafında Windows DPAPI (`dpapi:` öneki) ile, telefonda uygulama anahtarıyla
şifrelenir. İki yön aynı anda açık olabilir; portların farklı olması gerekir
(ikisi de varsayılan 8765'i kullanıyorsa birini değiştirin).

PC sunucusu telefonla aynı ağdaysa LAN adresinden (`192.168.x.x:8765`) bağlanılır;
Windows Güvenlik Duvarı'nda gelen TCP 8765 için SupBoost'a izin verilmelidir.
USB üzerinden test için `adb reverse tcp:18765 tcp:8765` kullanılıp telefondan
`127.0.0.1:18765` adresine bağlanılabilir.

## Çerçeveleme

Her mesaj:

```
u32 big-endian uzunluk | JSON (UTF-8)
```

Maksimum gövde: 8 MiB. Daha büyük çerçeve → bağlantı kapatılır.

## Zarflar

İstek:

```json
{"id": 1, "type": "request", "method": "status.get", "params": {}}
```

Yanıt:

```json
{"id": 1, "type": "response", "ok": true, "result": {}}
{"id": 1, "type": "response", "ok": false, "error": {"code": "auth", "message": "..."}}
```

Olay (sunucudan istemciye, id'siz):

```json
{"type": "event", "event": "status.changed", "data": {}}
```

## El sıkışma

İlk istek **zorunlu** `hello`:

```json
{"id": 0, "type": "request", "method": "hello", "params": {
  "proto": 1,
  "client": "SupBoost PC",
  "client_version": "1.5.2",
  "device_id": "pc-<uuid>",
  "token": "<cihaz tokenı>"
}}
```

Eşleşmemiş istemci token yerine `pair_code` ve `client_name` gönderir:

```json
{"id": 0, "type": "request", "method": "hello", "params": {
  "proto": 1,
  "client": "SupBoost PC",
  "client_version": "1.5.2",
  "device_id": "pc-<uuid>",
  "client_name": "Acar-PC",
  "pair_code": "123456"
}}
```

Başarılı yanıt:

```json
{"server": {"name": "SupBoost Android", "version": "1.5.7", "platform": "android",
            "device_id": "android-<uuid>"},
 "client": {"device_id": "pc-<uuid>", "name": "Acar-PC", "trusted": false},
 "token": "<yeni token, yalnızca eşleşmede>",
 "scopes": ["read", "settings", "accounts", "full"],
 "settings_rev": 12,
 "cert_fingerprint": "<sha256 der, küçük harf hex>"}
```

Hata kodları: `proto`, `auth`, `pairing_required`, `bad_code`, `pairing_locked`,
`rate_limited`, `conflict`, `denied`, `not_found`, `invalid`, `internal`.

- Eşleşme kodu 6 haneli, 10 dakika geçerli, tek kullanım. Sunucu açılınca otomatik
  üretilir; telefonda "Yeni eşleştirme kodu" ile yenilenebilir.
- 5 hatalı denemede 5 dakika kilit.
- Token 32 bayt rastgele; telefonda `server.key` ile şifrelenmiş saklanır
  (`config/remote/devices.json`).
- Telefonun kimliği (`android-...`) ve sertifikası `config/remote/` altında kalıcıdır.
- Kapsamlar: `read`, `settings`, `accounts`, `full`. `full` diğerlerini kapsar.

## Metotlar

### `status.get`

```json
{"running": true, "status_text": "3/3 boosting",
 "boosting": 3, "total": 3, "connecting": 0, "guard": 0,
 "reconnecting": 0, "paused": 0, "errors": 0,
 "settings_rev": 12, "uptime_secs": 3600,
 "accounts": [ ... ]}
```

### `accounts.list`

```json
{"accounts": [{
  "id": 1, "username": "soulfly9997", "steam_id": 7656119...,
  "status": "boosting", "hours_boosted": 92.1,
  "items": {"total": 56, "cards": 18, "cs2": 32, "tf2": 6},
  "persona_name": "...", "avatar_url": "...",
  "vac_banned": false, "trade_banned": false, "limited": false,
  "has_2fa": true, "has_identity_secret": false
}]}
```

### `accounts.action`

```json
{"id": 1, "action": "start"}   // start | stop | restart
```

### `accounts.add`

```json
{"merge": "skip", "accounts": [{
  "username": "user", "password": "pass",
  "shared_secret": null, "custom_title": null,
  "proxy": null, "backup_proxy": null,
  "preset_enabled": false, "preset_games": [],
  "preset_start_hour": 22, "preset_end_hour": 6,
  "games": [{"app_id": 730, "name": "CS2"}]
}]}
```

Yanıt: `{"added": 1, "skipped": 0, "errors": [{"username": "...", "error": "..."}]}`

### `accounts.detail`

```json
{"id": 1}
```

`accounts.detail`, `accounts.list` ve `accounts.drops` şifre/secret döndürmez.

### `accounts.transfer` (masaüstü ve telefon sunucusu)

```json
{"id": 1}
```

`id` opsiyoneldir; verilmezse tüm hesaplar döner. Yanıt:
`{"accounts": [...], "transferable": 2, "skipped": 1}`. Her hesap `username`,
`refresh_token`, `shared_secret`, `identity_secret`, profil alanları ve oyun
listesini içerir; **şifre asla döndürülmez**. `full` scope ister (telefon sunucusu da v1.6.1'den itibaren bu metodu sunar). Telefon bu
yanıtı **PC → Accounts → Import from PC** ile içe aktarır ve QR girişi gibi
kayıtlı oturum anahtarıyla bağlanır.

### `accounts.update`

```json
{"id": 1, "custom_title": "...", "persona_state": "Online",
 "games": [{"app_id": 730, "name": "CS2"}],
 "proxy": "", "backup_proxy": "", "preset_enabled": false,
 "preset_games": [], "preset_start_hour": 22, "preset_end_hour": 6}
```

Tüm alanlar opsiyoneldir; verilmeyenler mevcut değeri korur.
`persona_state`: `Online` | `Invisible` | `Away` | `Busy`.

### `accounts.guard`

```json
{"id": 1, "code": "ABCDE"}
```

### `accounts.drops` / `accounts.inventory`

```json
{"steam_id": 7656119...}
```

Önbellekteki drop oyunlarını / detaylı envanteri döndürür.

### `accounts.delete`

```json
{"id": 1, "confirm": true}
```

`confirm: true` olmadan `denied` döner. Telefon ayarlarında
`remote_confirm_destructive` açıksa PC arayüzü işlemden önce kullanıcıya onay
sorar; cihaz "güvenilir" işaretliyse bu onay atlanabilir. Telefon üzerinde ikinci
bir onay dialogu v1.1 için planlanmıştır.

### `accounts.health` / `accounts.refresh_games` / `accounts.refresh_inventory`

```json
{"id": 1}
```

Sırasıyla VAC/trade ban kontrolü, Steam kütüphanesi ve envanter yenilemeyi
tetikler. Yanıt: `{"ok": true}`.

### `inventory.sell_duplicates` / `inventory.smart_auto_sell`

```json
{"id": 1, "confirm": true}
```

`confirm` yalnızca `sell_duplicates` için zorunludur. Yanıt:
`{"sold": 12}` veya `{"ok": true}`.

### `market.load` / `market.listings` / `market.cancel`

```json
{"id": 1}
{"id": 1, "listing_id": "...", "confirm": true}
```

`market.load` arka planda listeleri çeker; `market.listings` önbelleği döndürür:
`{"listings": [{"listing_id": "...", "name": "...", "price": 1.23, "lowest": 1.10}],
"message": null, "busy": false}`. `market.cancel` `confirm: true` ister.

### `trade.request_url` / `trade.url_result` / `trade.results` / `trade.accept_gifts`

```json
{"id": 1}
```

`trade.request_url` Steam trade URL'sini arka planda üretir; `trade.url_result`
`{"ready": true, "ok": true, "message": "https://steamcommunity.com/tradeoffer/..."}`
veya `{"ready": false}` döndürür. `trade.results` son takas denemelerini listeler.
`trade.accept_gifts` gelen hediyeleri kabul eder.

### `free_games.claim` / `discovery.complete`

```json
{"id": 1}
```

Ücretsiz oyunları talep eder / keşif kuyruğunu tamamlar.

### `settings.schema`

```json
{"groups": [{
  "id": "appearance", "title": {"en": "Appearance", "tr": "Görünüm", "ru": "..."},
  "fields": [{
    "key": "theme_mode", "kind": "enum",
    "label": {"en": "Theme", "tr": "Tema", "ru": "..."},
    "options": [{"value": "Dark", "label": {"en": "Dark", "tr": "Koyu", "ru": "..."}}],
    "secret": false, "multiline": false, "help": null
  }]
}]}
```

`kind`: `bool` | `int` | `float` | `text` | `enum` | `string_list` | `color` | `object`.

### `settings.get`

```json
{"rev": 12, "values": { /* AppSettings JSON; secret alanlar "********" */ }}
```

Gizli alanlar (`telegram_bot_token`, `discord_webhook_url`, `steam_web_api_key`,
`auto_send_main_trade_url`) `********` olarak döner. `settings.put` içinde
`********` gönderilen gizli alan değiştirilmez. `settings.schema`, `settings.get`
ve `settings.put` `settings` kapsamı ister.

### `settings.put`

```json
{"rev": 12, "values": { /* yalnızca değişen alanlar; secret için "********" = değiştirme */ }}
```

Yanıt: `{"rev": 13}`. `rev` uyuşmazsa `conflict` döner; istemci `settings.get` ile
yeniler.

### `logs.tail`

```json
{"limit": 200}
```

Yanıt: `{"lines": [{"level": "INFO", "message": "2026-12-05 12:00:00 ..."}]}`

### `system.restart`

```json
{}
```

### `system.info`

```json
{"version": "1.5.7", "remote_version": 1, "uptime_secs": 120, "platform": "android",
 "server_id": "android-...", "port": 8765, "running": true,
 "cert_fingerprint": "<sha256 der>"}
```

### `system.pair_code`

Yeni bir eşleştirme kodu üretir (telefon UI'sındaki "Yeni eşleştirme kodu" ile aynı).
Yanıt: `{"pair_code": "123456"}`.

### `system.revoke` / `system.trust`

```json
{"id": "pc-<uuid>"}
{"id": "pc-<uuid>", "trusted": true}
```

### `drops.scan` / `inventory.refresh`

Aktif drop taramasını / envanter yenilemeyi tetikler. Yanıt: `{"ok": true}`.

### `ping`

Yanıt: `{"pong": true, "time": 1760000000}`.

## Olaylar (opsiyonel, v1'de yok)

İleride: `status.changed`, `log.line`, `settings.changed`, `pair.request`.

## Taşıyıcılar

| Taşıyıcı | Adres |
| --- | --- |
| Wi-Fi (LAN) | telefonun LAN IP'si, port 8765 |
| USB tethering | telefon `192.168.42.129`, port 8765 |
| ADB forward | `adb forward tcp:8765 tcp:8765`, `127.0.0.1:8765` |
| Tailscale (WAN) | telefonun `100.x.y.z` adresi, port 8765 |

USB tethering ve ADB için TLS yine zorunlu; sertifika pinning aynı.

## Kurulum

1. Telefonda **Ayarlar → Mobil bağlantı** kartını aç, "PC'den uzaktan yönetimi aç"
   işaretle ve portu kontrol et (varsayılan 8765).
2. Kartta görünen **eşleştirme kodunu** ve adreslerden birini not al.
3. PC'de **Mobile Connection** sekmesinde adresi gir (veya USB/ADB düğmesini kullan),
   kodu yaz ve parmak izini onayla.
4. PC artık cihazı hatırlar; sonraki açılışlarda token ile otomatik bağlanır.

USB tethering'de telefonun adresi genellikle `192.168.42.129`'dur. ADB için
`adb forward tcp:8765 tcp:8765` çalıştırılır ve `127.0.0.1:8765` kullanılır.

### İnternet üzerinden (WAN)

Telefon ve PC'ye **Tailscale** kurulur, ikisi aynı tailnet'e girer. Telefonun
`100.x.y.z` adresi Mobile Connection kartında "(Tailscale)" etiketiyle görünür.
TLS + parmak izi sabitleme + eşleştirme kodu WAN'da da aynen geçerlidir. Port
yönlendirme/DDNS gerekmez ve CGNAT arkasında da çalışır.

## Test durumu

Sürüm 1.5.7 ile SM-A245F üzerinde doğrulandı:

- Kendinden imzalı TLS el sıkışması ve parmak izi üretimi.
- 6 haneli kodla eşleştirme, token ile yeniden bağlanma.
- `status.get`, `accounts.list`, `settings.schema` (8 grup / 90 alan),
  `settings.get` / `settings.put` (secret maskeleme + rev çakışması),
  `logs.tail`, `accounts.action` (stop/start), `system.info`.
- Geçersiz kod `pairing_required`, eski `rev` `conflict` döndürüyor.
- Sunucu kapalıyken port dinlenmiyor; açıkken yalnızca TLS kabul ediyor.

## Güvenlik notları

- Hesap şifreleri yalnızca yazılabilir; `accounts.list` asla şifre döndürmez.
- Yıkıcı işlemler (`accounts.delete`, toplu satış, takas) `confirm: true` ister;
  PC arayüzü ayrıca kullanıcıya onay sorar. Telefon tarafında ikinci onay dialogu
  sonraki sürümde eklenecek.
- Telefon tarafında her uzak işlem SupBoost loglarına denetim kaydı olarak yazılır.
- Sunucu yalnızca ayarlardan etkinleştirildiğinde dinler; varsayılan kapalı.
- Sertifika özel anahtarı ve cihaz token'ları uygulama özel dizininde, 0600 izniyle
  ve `secret.key` ile şifrelenmiş olarak tutulur.
