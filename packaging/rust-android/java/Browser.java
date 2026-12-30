package io.github.studytaskhub.rust;

import android.app.AlertDialog;
import android.app.Dialog;
import android.graphics.Bitmap;
import android.graphics.Rect;
import android.net.Uri;
import android.view.*;
import android.webkit.*;
import android.widget.*;
import androidx.webkit.ProfileStore;
import androidx.webkit.WebViewCompat;
import androidx.webkit.WebViewFeature;
import java.io.ByteArrayInputStream;
import java.util.HashMap;
import static io.github.studytaskhub.rust.HubActivity.*;

/** UI-thread owner of one visible WebView. Every new list request gets a new
 * renderer-facing WebView, with the same platform's persistent profile. */
final class Browser {
    static final int LOGIN=1, LIST=2, JSON=3, STUDY=4, CLEAR=5, INSPECT=6, EVALUATE=7, CONFIRM=8;
    final long id;
    private final HubActivity activity;
    private final String profile;
    private final String platform;
    private final boolean study;
    private Dialog panel;
    private AlertDialog question;
    private LinearLayout content;
    private WebView web;
    private TextView location;
    private long generation, ticket;
    private boolean ready, disposed, top, expanded;
    private int mode, operation;
    private String target, loading;
    private byte[] offlineHtml;
    private double timeOrigin;

    Browser(HubActivity activity, long id, String platform, int action) {
        this.id = id;
        this.activity = activity;
        this.platform = platform;
        this.study = action == STUDY;
        this.profile = Profiles.name(activity, platform, study);
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE))
            throw new UnsupportedOperationException();
    }

    private boolean visible() {
        return !disposed && panel != null && panel.isShowing() && web != null && web.isShown()
                && web.getWindowVisibility() == View.VISIBLE && web.getGlobalVisibleRect(new Rect());
    }

    private void removeWeb() {
        WebView old = web;
        web = null;
        if (old != null) {
            content.removeView(old);
            old.stopLoading();
            old.destroy();
        }
    }

    void dispose() {
        if (disposed) return;
        disposed = true;
        if (question != null) question.dismiss();
        removeWeb();
        if (panel != null) panel.dismiss();
    }

    private void cancel() {
        closed(id);
        dispose();
    }

    private void fail(int code) {
        android.util.Log.w("StudyBridge", "webview_" + code);
        if (disposed) return;
        if (current(id, ticket)) deliver(id, ticket, code, 0, "", "");
        else closed(id);
        dispose();
    }

    private boolean same(String source, long expected) {
        return ready && visible() && generation == expected && source != null
                && source.equals(web.getUrl()) && permitted(id, source);
    }

    private void reply(long key, String source, long expected, String body) {
        if (disposed || !current(id, key)) return;
        if (!same(source, expected)) { fail(-2); return; }
        if (body == null || body.length() > (mode == STUDY ? 524288 : 4194304)) {
            fail(-5);
            return;
        }
        deliver(id, key, 0, generation, source, body);
    }

    private void size() {
        Window window = panel.getWindow();
        window.setGravity(top ? Gravity.TOP : Gravity.BOTTOM);
        int height = activity.getWindow().getDecorView().getHeight();
        window.setLayout(-1, expanded || height == 0 ? -1 : height / 2);
    }

    private void button(LinearLayout row, String caption, View.OnClickListener action) {
        Button button = new Button(activity);
        button.setText(caption);
        button.setTextSize(13);
        button.setOnClickListener(action);
        row.addView(button, new LinearLayout.LayoutParams(0, -2, 1));
    }

    private void show() {
        if (panel != null) return;
        // A separate non-modal window gives the WebView Java touch/IME
        // delivery. Outside touches still reach the native egui input queue.
        panel = new Dialog(activity, activity.getApplicationInfo().theme);
        Window w = panel.getWindow();
        w.addFlags(WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL);
        if (!platform.equals("demo")) w.addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        w.clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
        panel.setCanceledOnTouchOutside(false);
        panel.setOnCancelListener(d -> cancel());
        content = new LinearLayout(activity);
        content.setOrientation(LinearLayout.VERTICAL);
        LinearLayout row = new LinearLayout(activity);
        content.addView(row, new LinearLayout.LayoutParams(-1, -2));
        location = new TextView(activity);
        location.setTextSize(12);
        location.setGravity(Gravity.CENTER);
        location.setSingleLine();
        content.addView(location, new LinearLayout.LayoutParams(-1, -2));
        if (mode == LOGIN) {
            button(row, "登录完成", v -> {
                if (!ready || !visible()) return;
                WebViewCompat.getProfile(web).getCookieManager().flush();
                reply(ticket, web.getUrl(), generation, "");
            });
        }
        if (mode == STUDY) {
            button(row, "上 / 下", v -> { top = !top; expanded = false; size(); });
            button(row, "全 / 半屏", v -> { expanded = !expanded; size(); });
        }
        button(row, mode == LOGIN ? "取消" : "关闭", v -> cancel());
        panel.setContentView(content);
        panel.show();
        expanded = mode != STUDY;
        size();
    }

    void dispatch(long key, int action, long expected, String source, String body) {
        if (disposed || !current(id, key)) return;
        ticket = key;
        operation = action;
        switch (action) {
            case CLEAR:
                Profiles.clear(activity, platform, study);
                deliver(id, ticket, 0, 0, "", "");
                break;
            case LOGIN: case LIST: case JSON: case STUDY:
                if (!permitted(id, source)) { fail(-3); return; }
                mode = action;
                show();
                load(source, body);
                break;
            case INSPECT:
                if (!visible()) { fail(-1); return; }
                if (ready) reply(key, web.getUrl(), generation, "");
                // Otherwise onPageFinished will complete this bounded request.
                break;
            case CONFIRM:
                if (!same(source, expected)) { fail(-2); return; }
                question = new AlertDialog.Builder(activity)
                        .setTitle("确认本次提交")
                        .setMessage("已复核当前页面的作答，向官网提交一次？")
                        .setNegativeButton("取消", (d, which) -> fail(-1))
                        .setPositiveButton("提交一次", (d, which) -> reply(key, source, expected, ""))
                        .setOnCancelListener(d -> fail(-1)).create();
                question.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
                question.show();
                break;
            case EVALUATE:
                if (!same(source, expected)) { fail(-2); return; }
                // The renderer may have replaced the document at the same URL
                // before onPageStarted reaches the UI thread.
                String script = "performance.timeOrigin===" + Double.toString(timeOrigin)
                        + " ? (" + body + ") : null";
                if (current(id, key)) web.evaluateJavascript(script,
                        result -> reply(key, source, expected, result));
                break;
            default: fail(-3);
        }
    }

    private boolean readOnly() { return mode == LIST || mode == JSON; }

    private void load(String url, String html) {
        removeWeb();
        ready = false;
        loading = null;
        target = url;
        offlineHtml = html.isEmpty() ? null : html.getBytes(java.nio.charset.StandardCharsets.UTF_8);
        generation++;
        web = new WebView(activity);
        WebViewCompat.setProfile(web, profile);
        if (!profile.equals(WebViewCompat.getProfile(web).getName())) { fail(-4); return; }
        WebSettings settings = web.getSettings();
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        settings.setJavaScriptCanOpenWindowsAutomatically(false);
        settings.setSupportMultipleWindows(true); // no WebChromeClient accepts popups
        settings.setDomStorageEnabled(mode != JSON);
        settings.setJavaScriptEnabled(mode != JSON);
        settings.setGeolocationEnabled(false);
        // Study playback is controlled from the visible native assistant.
        // Its explicit play button is not a renderer user-activation event.
        settings.setMediaPlaybackRequiresUserGesture(mode != STUDY);
        web.setWebChromeClient(new WebChromeClient() {
            @Override public boolean onConsoleMessage(ConsoleMessage ignored) { return true; }
        });
        settings.setSafeBrowsingEnabled(true);
        settings.setCacheMode(WebSettings.LOAD_NO_CACHE);
        if (readOnly()) {
            web.setFocusable(false);
            web.setOnTouchListener((v,e) -> true);
            web.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        }
        web.setDownloadListener((u,agent,disposition,type,length) -> {});
        web.setWebViewClient(new Client());
        content.addView(web, new LinearLayout.LayoutParams(-1, 0, 1));
        if (!html.isEmpty()) {
            settings.setBlockNetworkLoads(true);
            web.loadUrl(url);
        } else if (mode == JSON) {
            HashMap<String,String> headers = new HashMap<>();
            headers.put("Accept", "application/json");
            headers.put("Cache-Control", "no-cache");
            web.loadUrl(url, headers);
        } else web.loadUrl(url);
    }

    private final class Client extends WebViewClient {
        private final boolean offline = platform.equals("demo");
        private final boolean metadata = readOnly();
        private final java.util.concurrent.atomic.AtomicBoolean demoDocument = new java.util.concurrent.atomic.AtomicBoolean(true);
        @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest req) {
            if (view != web) return true;
            if (offline) return true;
            if (!req.isForMainFrame()) return !"https".equals(req.getUrl().getScheme());
            generation++;
            if (readOnly() || !permitted(id, req.getUrl().toString())) {
                fail(readOnly() ? 401 : -3);
                return true;
            }
            return false;
        }

        // Called on the WebView IO thread. Never use WebView methods here.
        @Override public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest req) {
            // Serve only the bundled main document at this exact virtual URL.
            // All other requests stay blocked; no teaching site or network is used.
            if (offline && req.isForMainFrame() && target.equals(req.getUrl().toString())
                    && demoDocument.compareAndSet(true, false) && offlineHtml != null)
                return new WebResourceResponse("text/html", "UTF-8", 200, "OK", null,
                        new ByteArrayInputStream(offlineHtml));
            if (offline || !"https".equals(req.getUrl().getScheme()) ||
                    (metadata && req.isForMainFrame() && !"GET".equals(req.getMethod())) ||
                    (req.isForMainFrame() && !permitted(id, req.getUrl().toString()))) {
                return new WebResourceResponse("text/plain", "UTF-8", 403, "Blocked", null,
                        new ByteArrayInputStream(new byte[0]));
            }
            return null;
        }

        @Override public void onPageStarted(WebView view, String url, Bitmap icon) {
            if (view != web) return;
            generation++;
            ready = false;
            if (url == null || !permitted(id, url) || (readOnly() && loading != null)) {
                fail(readOnly() ? 401 : -3);
                return;
            }
            loading = url;
            location.setText(offline ? "离线示例" : Uri.parse(url).getHost());
        }

        @Override public void doUpdateVisitedHistory(WebView view, String url, boolean reload) {
            if (view != web) return;
            generation++; // Includes hash changes and same-document History API transitions.
            if (url == null || !permitted(id, url) || (ready && readOnly())) fail(-2);
        }

        @Override public void onPageFinished(WebView view, String url) {
            if (view != web || ready || loading == null || url == null || !url.equals(view.getUrl())) return;
            if (!permitted(id, url) || (readOnly() && !target.equals(url))) { fail(-2); return; }
            if (mode == JSON) view.getSettings().setJavaScriptEnabled(true);
            final long epoch = generation;
            view.evaluateJavascript("document.readyState==='complete' ? performance.timeOrigin : null", raw -> {
                if (view != web || epoch != generation || ready || !url.equals(view.getUrl())) return;
                try {
                    if (raw == null || raw.length() > 32) { fail(-2); return; }
                    timeOrigin = Double.parseDouble(raw);
                    if (!Double.isFinite(timeOrigin) || timeOrigin <= 0) { fail(-2); return; }
                } catch (NumberFormatException e) { fail(-2); return; }
                ready = true;
                if (operation == LIST || operation == JSON || operation == STUDY || operation == INSPECT)
                    reply(ticket, url, epoch, "");
            });
        }

        @Override public void onReceivedHttpError(WebView view, WebResourceRequest req, WebResourceResponse error) {
            if (view == web && req.isForMainFrame()) fail(error.getStatusCode());
        }

        @Override public void onReceivedError(WebView view, WebResourceRequest req, WebResourceError error) {
            if (view == web && req.isForMainFrame()) fail(500);
        }

        @Override public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
            if (view == web) fail(500);
            return true;
        }
    }
}
