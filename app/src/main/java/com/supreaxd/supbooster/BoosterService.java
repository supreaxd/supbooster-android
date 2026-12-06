package com.supreaxd.supbooster;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.graphics.drawable.Icon;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.util.Log;

public class BoosterService extends Service {
    private static final String TAG = "SupBoostService";
    private static final String CHANNEL_ID = "supboost_booster";
    private static final int NOTIFICATION_ID = 1;
    private static final String ACTION_STOP = "com.supreaxd.supbooster.STOP";

    static {
        System.loadLibrary("supbooster_android");
    }

    private static native void nativeStart(String filesDir);
    private static native void nativeStop();
    private static native String nativeStatus();
    static native void nativeReload(String filesDir);
    static native void nativeImportResult(boolean success, String message);

    private PowerManager.WakeLock wakeLock;
    private WifiManager.WifiLock wifiLock;
    private String language = "en";
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable updater = new Runnable() {
        @Override
        public void run() {
            updateNotification(nativeStatus());
            handler.postDelayed(this, 5000);
        }
    };

    @Override
    public void onCreate() {
        super.onCreate();
        Notifications.setContext(this);
        language = Notifications.readLanguage(this);
        Notifications.setLanguage(language);
        createNotificationChannel();
        startForeground(NOTIFICATION_ID, buildNotification(Notifications.startingText(language)));

        PowerManager powerManager = (PowerManager) getSystemService(POWER_SERVICE);
        if (powerManager != null) {
            wakeLock = powerManager.newWakeLock(
                    PowerManager.PARTIAL_WAKE_LOCK, "SupBoost::Booster");
            wakeLock.setReferenceCounted(false);
            wakeLock.acquire();
        }

        WifiManager wifiManager =
                (WifiManager) getApplicationContext().getSystemService(WIFI_SERVICE);
        if (wifiManager != null) {
            wifiLock = wifiManager.createWifiLock(
                    WifiManager.WIFI_MODE_FULL_HIGH_PERF, "SupBoost::Wifi");
            wifiLock.setReferenceCounted(false);
            wifiLock.acquire();
        }

        Log.i(TAG, "Starting native worker");
        // Loading the config and decrypting credentials must not block the
        // service main thread: the notification appears immediately and a large
        // config cannot trigger an ANR during startup.
        final String filesDir = getFilesDir().getAbsolutePath();
        new Thread(() -> {
            nativeStart(filesDir);
            handler.post(updater);
        }, "SupBoostWorkerStart").start();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && ACTION_STOP.equals(intent.getAction())) {
            Log.i(TAG, "Stop requested from notification");
            stopSelf();
            return START_NOT_STICKY;
        }
        return START_STICKY;
    }

    @Override
    public void onDestroy() {
        Log.i(TAG, "Stopping native worker");
        handler.removeCallbacks(updater);
        nativeStop();
        if (wakeLock != null && wakeLock.isHeld()) {
            wakeLock.release();
        }
        if (wifiLock != null && wifiLock.isHeld()) {
            wifiLock.release();
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void createNotificationChannel() {
        Notifications.syncForegroundChannel(this, language);
    }

    private Notification buildNotification(String text) {
        Intent openIntent = new Intent(this, MainActivity.class);
        openIntent.setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent openPending = PendingIntent.getActivity(
                this, 0, openIntent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);

        Intent stopIntent = new Intent(this, BoosterService.class);
        stopIntent.setAction(ACTION_STOP);
        PendingIntent stopPending = PendingIntent.getService(
                this, 1, stopIntent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);

        Notification.Action stopAction = new Notification.Action.Builder(
                Icon.createWithResource(this, android.R.drawable.ic_media_pause),
                Notifications.stopActionLabel(language),
                stopPending).build();

        Notification.Builder builder = Build.VERSION.SDK_INT >= 26
                ? new Notification.Builder(this, CHANNEL_ID)
                : new Notification.Builder(this);

        return builder
                .setContentTitle(Notifications.serviceTitle(language))
                .setContentText(text)
                .setSmallIcon(R.drawable.ic_notification)
                .setContentIntent(openPending)
                .setOngoing(true)
                .addAction(stopAction)
                .build();
    }

    private void updateNotification(String text) {
        String current = Notifications.getLanguage();
        if (!current.equals(language)) {
            language = current;
            Notifications.syncForegroundChannel(this, language);
        }
        NotificationManager manager =
                (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
        if (manager != null) {
            manager.notify(NOTIFICATION_ID, buildNotification(text));
        }
    }

    /** Called from Rust for drops, errors and status events. */
    public static void postEvent(String title, String body, String kind, String lang) {
        Notifications.post(title, body, kind, lang);
    }
}
