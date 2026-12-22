package io.slatepad.panel;

import android.app.Activity;
import android.content.*;
import android.graphics.Color;
import android.os.Bundle;
import android.net.wifi.WifiManager;
import android.view.*;

// Small framework adapter. Brightness applies only to this window.
public final class Panel extends Activity {
    private static final class UnplugReceiver extends BroadcastReceiver {
        private final Panel panel;
        UnplugReceiver(Panel panel) { this.panel = panel; }
        public void onReceive(Context context, Intent intent) {
            if (Intent.ACTION_POWER_DISCONNECTED.equals(intent.getAction())) {
                panel.finish();
            } else if ("io.slatepad.panel.HAPTIC".equals(intent.getAction())
                       && panel.getWindow().getDecorView().isShown()) {
                panel.getWindow().getDecorView().performHapticFeedback(
                    HapticFeedbackConstants.LONG_PRESS, HapticFeedbackConstants.FLAG_IGNORE_VIEW_SETTING);
            }
        }
    }
    private final BroadcastReceiver unplug = new UnplugReceiver(this);
    private WifiManager.WifiLock wifiLock;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        setShowWhenLocked(true);
        setTurnScreenOn(true);
        Window w = getWindow();
        WindowManager.LayoutParams p = w.getAttributes();
        p.screenBrightness = 0.01f;
        p.flags |= WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
        w.setAttributes(p);
        View black = new View(this);
        black.setBackgroundColor(Color.BLACK);
        setContentView(black);
        if (getIntent().getBooleanExtra("wireless", false)) {
            WifiManager wifi = getApplicationContext().getSystemService(WifiManager.class);
            if (wifi != null) {
                int mode = android.os.Build.VERSION.SDK_INT >= 29
                    ? WifiManager.WIFI_MODE_FULL_LOW_LATENCY : WifiManager.WIFI_MODE_FULL_HIGH_PERF;
                wifiLock = wifi.createWifiLock(mode, "SlatePad");
                wifiLock.acquire();
            }
        }
        registerReceiver(unplug, new IntentFilter(Intent.ACTION_POWER_DISCONNECTED));
        IntentFilter haptic = new IntentFilter("io.slatepad.panel.HAPTIC");
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            registerReceiver(unplug, haptic, "android.permission.DUMP", null, Context.RECEIVER_EXPORTED);
        } else {
            registerReceiver(unplug, haptic, "android.permission.DUMP", null);
        }
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) getWindow().getDecorView().setSystemUiVisibility(
            View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY | View.SYSTEM_UI_FLAG_FULLSCREEN |
            View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN |
            View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_STABLE);
    }

    @Override public void onDestroy() {
        if (wifiLock != null && wifiLock.isHeld()) wifiLock.release();
        unregisterReceiver(unplug);
        super.onDestroy();
    }
}
