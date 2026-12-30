package io.github.studytaskhub.rust;

import android.Manifest;
import android.app.*;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;

import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** Only framework operations. No JavascriptInterface, cookie transfer, or intent-supplied URLs. */
public final class HubActivity extends NativeActivity {
    static { System.loadLibrary("study_task_android"); }

    private static native void lifecycle(int state);
    static native void closed(long session);
    static native boolean current(long session, long ticket);
    static native boolean permitted(long session, String source);
    static native void deliver(long session, long ticket, int code, long generation, String source, String result);

    private volatile boolean resumed;
    private Browser browser;
    private boolean asked;
    private static final String CHANNEL = "due-v1";

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        try { Profiles.purge(this); } catch (RuntimeException | LinkageError unavailable) {
            // Tasks remain usable when the optional system WebView is unavailable.
        }
    }

    @Override protected void onResume() {
        super.onResume();
        resumed = true;
        lifecycle(1);
    }

    @Override protected void onPause() {
        resumed = false;
        lifecycle(0);
        if (browser != null) browser.dispose();
        browser = null;
        super.onPause();
    }

    @Override protected void onDestroy() {
        lifecycle(-1);
        super.onDestroy(); // NativeActivity joins android_main here.
        // winit 0.30 permits a single EventLoop per process. This process is
        // dedicated to this one Activity, with no services or other components.
        System.exit(0);
    }

    private void request(long session, long ticket, int action, long generation,
                         String platform, String source, String body) {
        runOnUiThread(() -> {
            if (!resumed || !current(session, ticket)) return;
            try {
                if (browser == null || browser.id != session) {
                    if (browser != null) browser.dispose();
                    browser = new Browser(this, session, platform, action);
                }
                browser.dispatch(ticket, action, generation, source, body);
            } catch (RuntimeException | LinkageError e) {
                android.util.Log.w("StudyBridge", "request_" + action + "_" + e.getClass().getSimpleName());
                deliver(session, ticket, -4, 0, "", "");
                closeBrowser(session);
            }
        });
    }

    private void closeBrowser(long session) {
        runOnUiThread(() -> {
            if (browser != null && browser.id == session) {
                browser.dispose();
                browser = null;
            }
        });
    }

    private static final String ALIAS = "study-task-rust.aes.v1";

    // The Keystore generates the IV. Never replace an existing or missing key
    // on the decrypt path. Authenticate the envelope type as well as its data.
    private synchronized byte[] protect(int purpose, boolean seal, byte[] input) throws Exception {
        if (purpose != 1 && purpose != 2) throw new GeneralSecurityException();
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        SecretKey key = (SecretKey)store.getKey(ALIAS, null);
        if (key == null) {
            if (!seal || store.containsAlias(ALIAS)) throw new GeneralSecurityException();
            KeyGenerator keys = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
            keys.init(new KeyGenParameterSpec.Builder(ALIAS,
                    KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                    .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setRandomizedEncryptionRequired(true).build());
            key = keys.generateKey();
        }
        byte[] header = {1, (byte)purpose};
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        if (seal) {
            cipher.init(Cipher.ENCRYPT_MODE, key);
            cipher.updateAAD(header);
            byte[] iv = cipher.getIV();
            if (iv.length != 12) throw new GeneralSecurityException();
            byte[] result = Arrays.copyOf(header, input.length + 30);
            System.arraycopy(iv, 0, result, 2, 12);
            if (cipher.doFinal(input, 0, input.length, result, 14) != input.length + 16)
                throw new GeneralSecurityException();
            return result;
        }
        if (input.length <= 30 || input[0] != header[0] || input[1] != header[1])
            throw new GeneralSecurityException();
        cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(128, input, 2, 12));
        cipher.updateAAD(header);
        return cipher.doFinal(input, 14, input.length - 14);
    }

    private boolean notifyDue(String title, String message) {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED) {
            runOnUiThread(() -> {
                if (!asked && resumed && browser == null) {
                    asked = true;
                    requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 1);
                }
            });
            return false;
        }
        NotificationManager nm = getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel(CHANNEL, "任务提醒", NotificationManager.IMPORTANCE_DEFAULT));
        if (!nm.areNotificationsEnabled() || nm.getNotificationChannel(CHANNEL).getImportance() == 0)
            return false;
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, HubActivity.class),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        nm.notify(1, new Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_dialog_info).setVisibility(Notification.VISIBILITY_PRIVATE)
                .setContentTitle(title).setContentText(message).setContentIntent(open).setAutoCancel(true).build());
        return true;
    }
}
