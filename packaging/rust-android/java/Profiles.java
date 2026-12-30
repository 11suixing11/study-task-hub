package io.github.studytaskhub.rust;

import android.content.Context;
import android.content.SharedPreferences;
import androidx.webkit.ProfileStore;
import androidx.webkit.WebViewFeature;
import java.util.HashSet;
import java.util.Set;

/** Revoke a loaded profile immediately; purge retired profiles before next use. */
final class Profiles {
    private static SharedPreferences settings(Context context) {
        return context.getSharedPreferences("webview-scopes-v1", Context.MODE_PRIVATE);
    }
    private static String scope(String platform, boolean study) {
        if (!platform.matches("[a-z]{1,32}")) throw new IllegalArgumentException();
        return (study ? "study-" : "sync-") + platform;
    }
    static String name(Context context, String platform, boolean study) {
        String scope = scope(platform, study);
        return scope + "-g" + settings(context).getLong(scope, 0);
    }
    static void clear(Context context, String platform, boolean study) {
        SharedPreferences prefs = settings(context);
        String scope = scope(platform, study);
        String retired = name(context, platform, study);
        long generation = Math.addExact(prefs.getLong(scope, 0), 1);
        Set<String> pending = new HashSet<>(prefs.getStringSet("retired", new HashSet<>()));
        pending.add(retired);
        // Publish revocation before trying WebView's asynchronous deletion.
        if (!prefs.edit().putLong(scope, generation).putStringSet("retired", pending).commit())
            throw new IllegalStateException();
        purge(context);
    }
    static void purge(Context context) {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) return;
        SharedPreferences prefs = settings(context);
        Set<String> pending = new HashSet<>(prefs.getStringSet("retired", new HashSet<>()));
        Set<String> remaining = new HashSet<>(pending);
        for (String name : pending) {
            try {
                // False also means there is no old profile left to delete.
                ProfileStore.getInstance().deleteProfile(name);
                remaining.remove(name);
            } catch (IllegalStateException loadedInThisProcess) {
                // Android forbids deleting a profile once loaded in this process.
                // Keep its tombstone; no session may select it again.
            }
        }
        if (!remaining.equals(pending)) prefs.edit().putStringSet("retired", remaining).commit();
    }
}
