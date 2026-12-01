package io.github.alexgorbatchev.syswatch;

import android.net.wifi.WifiManager;
import android.os.Bundle;

import dev.gpui.mobile.GpuiInputActivity;

/** The app's only screen. */
public class SyswatchActivity extends GpuiInputActivity {
    private static final int URL = 4;

    private WifiManager.MulticastLock multicast;

    @Override protected void onCreate(Bundle state) {
        WifiManager wifi = (WifiManager) getApplicationContext().getSystemService(WIFI_SERVICE);
        if (wifi != null) {
            multicast = wifi.createMulticastLock("syswatch");
            multicast.setReferenceCounted(false);
        }
        super.onCreate(state);
        // The bars, what the screen has cut out and the keyboard.
        getWindow().getDecorView().setOnApplyWindowInsetsListener((view, insets) -> {
            nativeInsets(insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                    insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
            return view.onApplyWindowInsets(insets);
        });
    }

    private static native void nativeInsets(int left, int top, int right, int bottom);

    // Names and addresses are not for a keyboard to correct.
    @Override public void gpuiShowKeyboard(int type, long session) {
        super.gpuiShowKeyboard(type == 0 ? URL : type, session);
    }

    // Without it, Android drops what computers announce.
    @Override protected void onResume() {
        if (multicast != null) multicast.acquire();
        super.onResume();
    }

    @Override protected void onPause() {
        if (multicast != null) multicast.release();
        super.onPause();
    }
}
