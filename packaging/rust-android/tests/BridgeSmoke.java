package io.github.studytaskhub.rust.tests;

import android.app.Instrumentation;
import android.os.Bundle;
import android.webkit.CookieManager;
import android.webkit.WebView;
import java.lang.reflect.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.Arrays;

/** Separate, local-test-signed instrumentation APK; never included in the app. */
public final class BridgeSmoke extends Instrumentation {
    private String phase;
    private int checks;
    @Override public void onCreate(Bundle args) {
        super.onCreate(args);
        phase = args.getString("phase", "write");
        start();
    }
    private void check(boolean value) {
        if (!value) throw new AssertionError("check " + checks);
        checks++;
    }
    private Class<?> type(String name) throws Exception {
        return Class.forName(name, true, getTargetContext().getClassLoader());
    }
    private byte[] crypt(Object activity, int purpose, boolean seal, byte[] input) throws Exception {
        Method method = activity.getClass().getDeclaredMethod("protect", int.class, boolean.class, byte[].class);
        method.setAccessible(true);
        return (byte[])method.invoke(activity, purpose, seal, input);
    }
    private CookieManager cookies(WebView web) throws Exception {
        Class<?> compat = type("androidx.webkit.WebViewCompat");
        Object profile = compat.getMethod("getProfile", WebView.class).invoke(null, web);
        return (CookieManager)type("androidx.webkit.Profile").getMethod("getCookieManager").invoke(profile);
    }
    private void profile(WebView web, String name) throws Exception {
        type("androidx.webkit.WebViewCompat").getMethod("setProfile", WebView.class, String.class).invoke(null, web, name);
    }
    private void tests() throws Exception {
        Class<?> scopes = type("io.github.studytaskhub.rust.Profiles");
        Method name = scopes.getDeclaredMethod("name", android.content.Context.class, String.class, boolean.class);
        Method clear = scopes.getDeclaredMethod("clear", android.content.Context.class, String.class, boolean.class);
        Method purge = scopes.getDeclaredMethod("purge", android.content.Context.class);
        name.setAccessible(true); clear.setAccessible(true); purge.setAccessible(true);
        String study = (String)name.invoke(null, getTargetContext(), "smoke", true);
        String sync = (String)name.invoke(null, getTargetContext(), "smoke", false);
        check(study.startsWith("study-smoke-g"));
        check(sync.startsWith("sync-smoke-g"));
        check(!study.equals(sync));
        if (phase.equals("purge")) {
            String old = getTargetContext().getSharedPreferences("smoke-expected", 0).getString("old", "");
            purge.invoke(null, getTargetContext());
            Class<?> store = type("androidx.webkit.ProfileStore");
            Object instance = store.getMethod("getInstance").invoke(null);
            check(!((java.util.List<?>)store.getMethod("getAllProfileNames").invoke(instance)).contains(old));
            return;
        }
        Class<?> activityType = type("io.github.studytaskhub.rust.HubActivity");
        Object activity = activityType.getDeclaredConstructor().newInstance();
        byte[] plain = "synthetic local fixture".getBytes(StandardCharsets.UTF_8);
        Path saved = getTargetContext().getFilesDir().toPath().resolve("bridge-smoke.bin");
        if (phase.equals("write")) Files.write(saved, crypt(activity, 2, true, plain));
        byte[] sealed = Files.readAllBytes(saved);
        check(Arrays.equals(plain, crypt(activity, 2, false, sealed)));
        try { crypt(activity, 1, false, sealed); throw new AssertionError("purpose"); }
        catch (InvocationTargetException expected) { checks++; }
        byte[] altered = sealed.clone(); altered[altered.length - 1] ^= 1;
        try { crypt(activity, 2, false, altered); throw new AssertionError("integrity"); }
        catch (InvocationTargetException expected) { checks++; }

        WebView first = new WebView(getTargetContext());
        WebView other = new WebView(getTargetContext());
        try {
            profile(first, study); profile(other, sync);
            if (phase.equals("write")) {
                cookies(first).setCookie("https://example.invalid/", "smoke=one; Secure; SameSite=Strict");
                cookies(first).flush();
            }
            check("smoke=one".equals(cookies(first).getCookie("https://example.invalid/")));
            check(cookies(other).getCookie("https://example.invalid/") == null);
        } finally { first.destroy(); other.destroy(); }
        if (!phase.equals("write")) {
            getTargetContext().getSharedPreferences("smoke-expected", 0).edit().putString("old", study).commit();
            clear.invoke(null, getTargetContext(), "smoke", true);
            String fresh = (String)name.invoke(null, getTargetContext(), "smoke", true);
            check(!fresh.equals(study));
            WebView cleared = new WebView(getTargetContext());
            try { profile(cleared, fresh); check(cookies(cleared).getCookie("https://example.invalid/") == null); }
            finally { cleared.destroy(); }
            Files.delete(saved);
        }
    }
    @Override public void onStart() {
        Bundle result = new Bundle();
        final Throwable[] failure = {null};
        runOnMainSync(() -> { try { tests(); } catch (Throwable error) { failure[0] = error; } });
        if (failure[0] == null) {
            result.putString("stream", "Bridge smoke " + phase + ": " + checks + " passed");
            finish(-1, result);
        } else {
            // Only class and check number; no values, credentials, or answer content.
            result.putString("stream", "Bridge smoke failed after " + checks + ": " + failure[0].getClass().getSimpleName());
            finish(1, result);
        }
    }
}
