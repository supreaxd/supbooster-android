package com.supreaxd.supbooster;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.util.Log;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Local device notifications for card drops, errors and status changes.
 *
 * <p>Rust posts these through {@code BoosterService.postEvent} once the worker
 * and notification bridge are initialized. They keep appearing while the app is
 * in the background because the foreground service holds the process awake.
 *
 * <p>Every user-visible string follows the in-app language (EN/TR/RU) instead
 * of the device locale. The same helpers are used by the foreground service
 * notification and its "Stop" action so those follow a language switch too.
 */
public final class Notifications {
    private static final String TAG = "SupBoostNotify";
    public static final String CHANNEL_ID = "supboost_events";
    public static final String FOREGROUND_CHANNEL_ID = "supboost_booster";
    private static final AtomicInteger NEXT_ID = new AtomicInteger(100);

    private static volatile Context context;
    private static volatile String language = "en";

    private Notifications() {}

    public static void setContext(Context ctx) {
        if (context == null && ctx != null) {
            context = ctx.getApplicationContext();
        }
    }

    /** Normalises "English"/"Turkish"/"Russian" (or en/tr/ru) to a short code. */
    public static String normalizeLanguage(String raw) {
        if (raw == null) {
            return "en";
        }
        String value = raw.trim().toLowerCase();
        if (value.startsWith("tr") || value.startsWith("turk")) {
            return "tr";
        }
        if (value.startsWith("ru") || value.startsWith("russ")) {
            return "ru";
        }
        return "en";
    }

    public static void setLanguage(String lang) {
        language = normalizeLanguage(lang);
    }

    public static String getLanguage() {
        return language;
    }

    /**
     * Reads {@code settings.language} from the app config. Used on service
     * startup, before Rust has emitted its first status event, so the
     * foreground notification is already in the right language.
     */
    public static String readLanguage(Context ctx) {
        if (ctx == null) {
            return language;
        }
        File config = new File(new File(ctx.getFilesDir(), "config"), "booster_config.json");
        if (!config.exists()) {
            return language;
        }
        try (InputStream input = new FileInputStream(config)) {
            ByteArrayOutputStream buffer = new ByteArrayOutputStream();
            byte[] chunk = new byte[8192];
            int read;
            while ((read = input.read(chunk)) != -1) {
                buffer.write(chunk, 0, read);
            }
            JSONObject root = new JSONObject(buffer.toString("UTF-8"));
            JSONObject settings = root.optJSONObject("settings");
            if (settings != null) {
                language = normalizeLanguage(settings.optString("language", language));
            }
        } catch (Exception e) {
            Log.w(TAG, "Unable to read notification language", e);
        }
        return language;
    }

    static String pick(String lang, String en, String tr, String ru) {
        String key = normalizeLanguage(lang);
        if ("tr".equals(key)) {
            return tr;
        }
        if ("ru".equals(key)) {
            return ru;
        }
        return en;
    }

    public static String serviceTitle(String lang) {
        return pick(lang, "SupBoost is running", "SupBoost çalışıyor", "SupBoost работает");
    }

    public static String startingText(String lang) {
        return pick(lang, "Starting…", "Başlatılıyor…", "Запуск…");
    }

    public static String stopActionLabel(String lang) {
        return pick(lang, "Stop", "Durdur", "Остановить");
    }

    public static String foregroundChannelName(String lang) {
        return pick(lang, "SupBoost background service", "SupBoost arka plan servisi", "Фоновая служба SupBoost");
    }

    public static String foregroundChannelDescription(String lang) {
        return pick(lang, "Keeps Steam boosting alive while the screen is off",
                "Ekran kapalıyken Steam boost'unu sürdürür",
                "Поддерживает работу Steam-буста при выключенном экране");
    }

    public static void syncForegroundChannel(Context ctx, String lang) {
        if (Build.VERSION.SDK_INT < 26 || ctx == null) {
            return;
        }
        NotificationManager manager =
                (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        if (manager == null) {
            return;
        }
        NotificationChannel channel = new NotificationChannel(
                FOREGROUND_CHANNEL_ID,
                foregroundChannelName(lang),
                NotificationManager.IMPORTANCE_LOW);
        channel.setDescription(foregroundChannelDescription(lang));
        manager.createNotificationChannel(channel);
    }

    public static void post(String title, String body, String kind, String lang) {
        Context ctx = context;
        if (ctx == null) {
            Log.w(TAG, "No context; dropping notification");
            return;
        }
        setLanguage(lang);
        NotificationManager manager =
                (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        if (manager == null) {
            return;
        }
        ensureChannel(manager, language);
        syncForegroundChannel(ctx, language);

        Intent openIntent = new Intent(ctx, MainActivity.class);
        openIntent.setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent openPending = PendingIntent.getActivity(
                ctx, 0, openIntent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);

        Notification.Builder builder = Build.VERSION.SDK_INT >= 26
                ? new Notification.Builder(ctx, CHANNEL_ID)
                : new Notification.Builder(ctx);

        String category = Notification.CATEGORY_STATUS;
        if ("error".equals(kind)) {
            category = Notification.CATEGORY_ERROR;
        } else if ("drop".equals(kind)) {
            category = Notification.CATEGORY_RECOMMENDATION;
        }

        builder.setContentTitle(title)
                .setContentText(body)
                .setStyle(new Notification.BigTextStyle().bigText(body))
                .setSmallIcon(R.drawable.ic_notification)
                .setContentIntent(openPending)
                .setAutoCancel(true)
                .setCategory(category)
                .setShowWhen(true);

        try {
            manager.notify(NEXT_ID.incrementAndGet(), builder.build());
        } catch (SecurityException e) {
            Log.w(TAG, "POST_NOTIFICATIONS not granted", e);
        }
    }

    private static void ensureChannel(NotificationManager manager, String lang) {
        if (Build.VERSION.SDK_INT < 26) {
            return;
        }
        String name = pick(lang,
                "SupBoost alerts", "SupBoost bildirimleri", "Уведомления SupBoost");
        String description = pick(lang,
                "Card drops, errors and status changes",
                "Kart düşüşleri, hatalar ve durum değişiklikleri",
                "Выпадения карт, ошибки и изменения состояния");
        // Re-creating an existing channel updates its name/description, so the
        // channel follows an in-app language switch instead of the device locale.
        NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID,
                name,
                NotificationManager.IMPORTANCE_DEFAULT);
        channel.setDescription(description);
        channel.enableVibration(true);
        manager.createNotificationChannel(channel);
    }
}
