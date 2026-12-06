package com.supreaxd.supbooster;

import android.app.NativeActivity;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.PowerManager;
import android.provider.Settings;
import android.util.Log;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;

public class MainActivity extends NativeActivity {
    private static final String TAG = "SupBoostMain";
    private static final int NOTIFICATION_PERMISSION_REQUEST = 1001;
    private static final int REQUEST_IMPORT_CONFIG = 2002;
    private static final int REQUEST_EXPORT_CONFIG = 2003;
    private static final int REQUEST_EXPORT_TEXT = 2004;
    private static String pendingExportText = null;
    private static String pendingExportName = null;

    static native void nativeStatusBarHeight(float dp);
    static native void nativePersistHours();

    @Override
    protected void onPause() {
        // Persist live boost hours as soon as the app leaves the foreground so
        // that killing the process cannot reset them to the last periodic save.
        try {
            nativePersistHours();
        } catch (Throwable error) {
            Log.w(TAG, "Unable to persist boost hours", error);
        }
        super.onPause();
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        // The native surface is drawn edge-to-edge, so tell Rust how much room
        // the status bar needs before the first frame is rendered.
        try {
            nativeStatusBarHeight(statusBarHeightDp(this));
        } catch (Throwable error) {
            Log.w(TAG, "Unable to publish the status bar height", error);
        }

        if (Build.VERSION.SDK_INT >= 33
                && checkSelfPermission("android.permission.POST_NOTIFICATIONS")
                != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(
                    new String[]{"android.permission.POST_NOTIFICATIONS"},
                    NOTIFICATION_PERMISSION_REQUEST);
        }

        requestBatteryOptimizationExemption();
        Notifications.setContext(this);
        startBoosterService();
    }

    private void requestBatteryOptimizationExemption() {
        PowerManager powerManager = (PowerManager) getSystemService(POWER_SERVICE);
        if (powerManager == null
                || powerManager.isIgnoringBatteryOptimizations(getPackageName())) {
            return;
        }

        try {
            Intent intent = new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS);
            intent.setData(Uri.parse("package:" + getPackageName()));
            startActivity(intent);
        } catch (Exception e) {
            Log.w(TAG, "Battery optimization request is unavailable", e);
        }
    }

    private void startBoosterService() {
        startBooster(this);
    }

    /** Called from the Rust dashboard through JNI. */
    public static void startBooster(Context context) {
        Intent service = new Intent(context, BoosterService.class);
        try {
            if (Build.VERSION.SDK_INT >= 26) {
                context.startForegroundService(service);
            } else {
                context.startService(service);
            }
        } catch (Exception e) {
            Log.e(TAG, "Unable to start BoosterService", e);
        }
    }

    /** Called from the Rust dashboard through JNI. */
    public static void stopBooster(Context context) {
        try {
            context.stopService(new Intent(context, BoosterService.class));
        } catch (Exception e) {
            Log.e(TAG, "Unable to stop BoosterService", e);
        }
    }

    /** Called from the Rust dashboard through JNI. */
    public static void openBatterySettings(Context context) {
        try {
            Intent intent = new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS);
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            context.startActivity(intent);
        } catch (Exception e) {
            Log.e(TAG, "Unable to open battery settings", e);
        }
    }

    /** Returns the status bar height in dp; 0 when unknown. */
    public static float statusBarHeightDp(Context context) {
        try {
            int id = context.getResources()
                    .getIdentifier("status_bar_height", "dimen", "android");
            if (id > 0) {
                float density = context.getResources().getDisplayMetrics().density;
                if (density > 0.0f) {
                    int px = context.getResources().getDimensionPixelSize(id);
                    return px / density;
                }
            }
        } catch (Exception e) {
            Log.w(TAG, "Unable to read the status bar height", e);
        }
        return 0.0f;
    }

    /** Returns true when Android still restricts the app in the background. */
    public static boolean isBatteryOptimized(Context context) {
        PowerManager powerManager = (PowerManager) context.getSystemService(POWER_SERVICE);
        return powerManager != null
                && !powerManager.isIgnoringBatteryOptimizations(context.getPackageName());
    }

    /** Called from the Rust dashboard through JNI. Opens the SAF picker. */
    public static void importConfig(Context context) {
        if (!(context instanceof android.app.Activity)) {
            Log.e(TAG, "importConfig requires an Activity context");
            return;
        }

        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("*/*");
        intent.putExtra(Intent.EXTRA_MIME_TYPES, new String[]{
                "application/json", "text/plain", "application/octet-stream"});
        try {
            ((android.app.Activity) context)
                    .startActivityForResult(intent, REQUEST_IMPORT_CONFIG);
        } catch (Exception e) {
            Log.e(TAG, "Unable to open the config picker", e);
            BoosterService.nativeImportResult(
                    false, "Dosya seçici açılamadı: " + e.getMessage());
        }
    }

    /** Called from the Rust dashboard through JNI. Writes the config through SAF. */
    public static void exportConfig(Context context) {
        if (!(context instanceof android.app.Activity)) {
            Log.e(TAG, "exportConfig requires an Activity context");
            return;
        }
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("application/json");
        intent.putExtra(Intent.EXTRA_TITLE, "supboost-config.json");
        try {
            ((android.app.Activity) context)
                    .startActivityForResult(intent, REQUEST_EXPORT_CONFIG);
        } catch (Exception e) {
            Log.e(TAG, "Unable to open the export picker", e);
            BoosterService.nativeImportResult(
                    false, "Kaydetme penceresi açılamadı: " + e.getMessage());
        }
    }

    /** Called from the Rust dashboard through JNI. Writes generated text through SAF. */
    public static void exportText(Context context, String filename, String content) {
        if (!(context instanceof android.app.Activity)) {
            Log.e(TAG, "exportText requires an Activity context");
            return;
        }
        pendingExportText = content;
        pendingExportName = filename;
        String lowerName = filename == null ? "" : filename.toLowerCase();
        String mime = "text/plain";
        if (lowerName.endsWith(".csv")) {
            mime = "text/csv";
        } else if (lowerName.endsWith(".json")) {
            mime = "application/json";
        }
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType(mime);
        intent.putExtra(Intent.EXTRA_TITLE, filename);
        try {
            ((android.app.Activity) context)
                    .startActivityForResult(intent, REQUEST_EXPORT_TEXT);
        } catch (Exception e) {
            Log.e(TAG, "Unable to open the text export picker", e);
            BoosterService.nativeImportResult(
                    false, "Kaydetme penceresi açılamadı: " + e.getMessage());
        }
    }

    private void handleTextExport(int resultCode, Intent data) {
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            pendingExportText = null;
            pendingExportName = null;
            BoosterService.nativeImportResult(false, "Dışa aktarma iptal edildi.");
            return;
        }
        String content = pendingExportText == null ? "" : pendingExportText;
        pendingExportText = null;
        try (java.io.OutputStream output =
                     getContentResolver().openOutputStream(data.getData())) {
            if (output == null) {
                throw new IOException("Hedef dosya açılamadı");
            }
            output.write(content.getBytes(StandardCharsets.UTF_8));
            output.flush();
            BoosterService.nativeImportResult(
                    true, "Dışa aktarıldı: " + (pendingExportName == null ? "dosya" : pendingExportName));
        } catch (Exception e) {
            Log.e(TAG, "Text export failed", e);
            BoosterService.nativeImportResult(
                    false, "Dışa aktarma hatası: " + e.getMessage());
        } finally {
            pendingExportName = null;
        }
    }

    private void handleConfigExport(int resultCode, Intent data) {
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            BoosterService.nativeImportResult(false, "Dışa aktarma iptal edildi.");
            return;
        }
        File configFile = new File(new File(getFilesDir(), "config"), "booster_config.json");
        if (!configFile.exists()) {
            BoosterService.nativeImportResult(false, "Yapılandırma dosyası bulunamadı.");
            return;
        }
        try (InputStream input = new java.io.FileInputStream(configFile);
             java.io.OutputStream output =
                     getContentResolver().openOutputStream(data.getData())) {
            if (output == null) {
                throw new IOException("Hedef dosya açılamadı");
            }
            byte[] chunk = new byte[8192];
            int read;
            while ((read = input.read(chunk)) != -1) {
                output.write(chunk, 0, read);
            }
            output.flush();
            BoosterService.nativeImportResult(true, "Yapılandırma dışa aktarıldı.");
        } catch (Exception e) {
            Log.e(TAG, "Config export failed", e);
            BoosterService.nativeImportResult(
                    false, "Dışa aktarma hatası: " + e.getMessage());
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQUEST_EXPORT_CONFIG) {
            handleConfigExport(resultCode, data);
            return;
        }
        if (requestCode == REQUEST_EXPORT_TEXT) {
            handleTextExport(resultCode, data);
            return;
        }
        if (requestCode != REQUEST_IMPORT_CONFIG) {
            return;
        }
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            BoosterService.nativeImportResult(false, "Dosya seçilmedi.");
            return;
        }

        Uri uri = data.getData();
        try (InputStream input = getContentResolver().openInputStream(uri)) {
            if (input == null) {
                throw new IOException("Dosya açılamadı");
            }

            ByteArrayOutputStream buffer = new ByteArrayOutputStream();
            byte[] chunk = new byte[8192];
            int read;
            while ((read = input.read(chunk)) != -1) {
                buffer.write(chunk, 0, read);
            }
            String text = buffer.toString("UTF-8");

            // Reject malformed files before touching the live config.
            new JSONObject(text);

            File configDir = new File(getFilesDir(), "config");
            if (!configDir.exists() && !configDir.mkdirs()) {
                throw new IOException("Yapılandırma klasörü oluşturulamadı");
            }
            File configFile = new File(configDir, "booster_config.json");
            try (FileOutputStream output = new FileOutputStream(configFile)) {
                output.write(text.getBytes(StandardCharsets.UTF_8));
            }

            BoosterService.nativeReload(getFilesDir().getAbsolutePath());
            BoosterService.nativeImportResult(true, "Yapılandırma içe aktarıldı.");
        } catch (Exception e) {
            Log.e(TAG, "Config import failed", e);
            BoosterService.nativeImportResult(
                    false, "İçe aktarma hatası: " + e.getMessage());
        }
    }
}
