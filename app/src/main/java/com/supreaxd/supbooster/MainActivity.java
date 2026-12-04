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

public class MainActivity extends NativeActivity {
    private static final String TAG = "SupBoostMain";
    private static final int NOTIFICATION_PERMISSION_REQUEST = 1001;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        if (Build.VERSION.SDK_INT >= 33
                && checkSelfPermission("android.permission.POST_NOTIFICATIONS")
                != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(
                    new String[]{"android.permission.POST_NOTIFICATIONS"},
                    NOTIFICATION_PERMISSION_REQUEST);
        }

        requestBatteryOptimizationExemption();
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
}
