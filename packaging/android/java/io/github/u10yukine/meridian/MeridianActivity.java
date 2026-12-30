// Adapted from Starling (https://github.com/starling-client/starling, 5432370d5736,
// `packaging/android/java/io/github/juanluci/starling/StarlingActivity.java`), written by Vasysik
// and the Starling contributors. Copyright (c) 2026 Ludovic Marie and the Horizon contributors,
// under the same MIT license as Horizon (LICENSE at the repository root).
// SPDX-License-Identifier: MIT
package io.github.u10yukine.meridian;

import android.app.ActivityManager;
import android.app.ApplicationExitInfo;
import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Color;
import android.graphics.Rect;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.Uri;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Process;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.os.VibratorManager;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.system.ErrnoException;
import android.system.Os;
import android.util.Log;
import android.view.DisplayCutout;
import android.view.View;
import android.view.ViewTreeObserver;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.WindowInsetsController;
import android.widget.Toast;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * The game runs in libmeridian.so (NativeActivity); this only does what the NDK cannot: hides the
 * system bars, and captures the mouse. The game calls the public methods from its own thread
 * (meridian-android's activity.rs). Adapted from Starling's StarlingActivity
 * (packaging/android/java) at 5432370d5736.
 */
public class MeridianActivity extends NativeActivity {
    /** No UI-thread or account state: measure and paint the same logical Unicode span with
     * Android's script-aware text shaper. The native caller caches glyph masks in RAM. */
    public int[] shapeLauncherText(String text, String lang, int quarterPx, int face, boolean paintPixels) {
        if (text == null || text.length() > 8192 || quarterPx < 1 || quarterPx > 768) return null;
        android.text.TextPaint paint = new android.text.TextPaint(
            android.graphics.Paint.ANTI_ALIAS_FLAG | android.graphics.Paint.SUBPIXEL_TEXT_FLAG);
        paint.setColor(android.graphics.Color.WHITE);
        paint.setTextSize(quarterPx / 4f);
        String family = face == 3 ? "monospace" : face == 1 ? "sans-serif-medium" : "sans-serif";
        paint.setTypeface(android.graphics.Typeface.create(family,
                face == 2 ? android.graphics.Typeface.BOLD : android.graphics.Typeface.NORMAL));
        java.util.Locale locale = java.util.Locale.forLanguageTag(lang);
        paint.setTextLocale(locale);
        float advance = android.text.Layout.getDesiredWidth(text, paint);
        if (!(advance >= 0) || advance > 32760) return null;
        int advance64 = Math.round(64 * advance);
        if (!paintPixels) return new int[]{advance64, 0, 0, 0};
        int logicalWidth = Math.max(1, (int) Math.ceil(advance));
        if (logicalWidth + 6 > 2048) return null;
        android.text.StaticLayout layout = android.text.StaticLayout.Builder.obtain(
                text, 0, text.length(), paint, logicalWidth)
            .setMaxLines(1).setIncludePad(true)
            .setTextDirection(android.text.TextDirectionHeuristics.FIRSTSTRONG_LTR)
            .build();
        int w = logicalWidth + 6, h = layout.getHeight();
        if (h < 1 || h > 256) return null;
        android.graphics.Bitmap mask = android.graphics.Bitmap.createBitmap(w, h, android.graphics.Bitmap.Config.ARGB_8888);
        try {
            android.graphics.Canvas c = new android.graphics.Canvas(mask);
            c.translate(3, 0);
            layout.draw(c);
            int[] out = new int[4 + w * h];
            out[0] = advance64; out[1] = w; out[2] = h; out[3] = layout.getLineBaseline(0);
            mask.getPixels(out, 4, w, 0, 0, w, h);
            return out;
        } finally { mask.recycle(); }
    }

    /** Launcher-only window styling and the portrait fallback after a rejected game hand-off. */
    public void launcherOrientation() {
        runOnUiThread(() -> {
            // Only the launcher process opts into the cutout. Rust insets its controls.
            if (Build.VERSION.SDK_INT >= 28) {
                WindowManager.LayoutParams params = getWindow().getAttributes();
                params.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
                getWindow().setAttributes(params);
            }
            if (Build.VERSION.SDK_INT >= 30) {
                getWindow().setDecorFitsSystemWindows(false);
            }
            if (getRequestedOrientation() != ActivityInfo.SCREEN_ORIENTATION_PORTRAIT) {
                setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT);
            }
            inGame = false;
            applySystemBars();
            getWindow().getDecorView().requestApplyInsets();
        });
    }

    private void requestGameLandscape() {
        if (getRequestedOrientation() != ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE) {
            setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE);
        }
    }

    /** Called after native code has accepted the game hand-off. */
    public void gameOrientation() {
        runOnUiThread(() -> {
            inGame = true;
            applySystemBars();
            requestGameLandscape();
        });
    }

    /** The game hides the system bars, the launcher shows them; on the UI thread only. */
    private boolean inGame;

    /** The game holds the mouse (capturePointer); on the UI thread only. */
    private boolean pointerWanted;

    /** How far the on-screen keyboard covers the window, in pixels; 0 when it's away. */
    private volatile int imeHeight;
    private volatile int launcherLegacyImeHeight;
    private ViewTreeObserver.OnGlobalLayoutListener launcherImeListener;
    private volatile int[] safeInsets = new int[4];
    private volatile int[] launcherInsets = new int[] {0, 0, 0, 0, -1, -1};

    private static final int PICK_SKIN = 1;
    private static final int PICK_IMPORT = 2;
    private static final int SAVE_PROFILE_CARD = 3;
    private static final int SAVE_EXPORT = 4;
    /** The largest skin the launcher takes (meridian-launcher's skins::MAX_PNG); one byte more
     *  is copied, so a bigger file reads as too big rather than as a cut-off PNG. */
    private static final int MAX_SKIN = 1024 * 1024;
    private static final long MAX_PENDING_OPEN = 512L * 1024 * 1024;
    private static final String PENDING_OPEN = "pending-open.bin";
    /** The longest display name kept for a staged import (the launcher caps it the same way). */
    private static final int MAX_DISPLAY_NAME = 96;
    /** One copy at a time: two stagings would share the same .part and .name files. */
    private static final ExecutorService importCopier = Executors.newSingleThreadExecutor();
    private static final String STATE_IMPORT_DEST = "meridian.pendingImportDest";
    private static final String STATE_IMPORT_MAX_BYTES = "meridian.pendingImportMaxBytes";
    private volatile String pendingImportDest;
    private volatile long pendingImportMaxBytes;

    private String appVersionName() {
        try {
            return getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
        } catch (PackageManager.NameNotFoundException e) {
            return null;
        }
    }

    /**
     * The first start of a process picks its engine for good: a later one must reach the same
     * library, which then ends the process for a fresh one.
     */
    private static String processGame;

    /**
     * Loads the other Minecraft version's engine when the launcher's hand-off names it, and tells
     * the entry point to start it. This map is the only way from the file to a library name.
     * Returns whether the game is the main one.
     */
    private boolean chooseEngine() {
        if (processGame == null) {
            processGame = handoffGame();
            try {
                Os.unsetenv("MERIDIAN_ENGINE_LIBRARY");
                if ("26.4.1".equals(processGame)) {
                    String library = new File(getApplicationInfo().nativeLibraryDir,
                            "libmeridian_264.so").getAbsolutePath();
                    System.load(library);
                    Os.setenv("MERIDIAN_ENGINE_LIBRARY", library, true);
                }
            } catch (UnsatisfiedLinkError | ErrnoException | SecurityException e) {
                // The bundled engine starts instead, refuses the other game and says so.
                Log.w("Meridian", "Could not load the engine for " + processGame, e);
            }
        }
        return "26.3".equals(processGame);
    }

    /** The game {@code launch.json} asks for; the main one when it names none. */
    private String handoffGame() {
        try {
            byte[] handoff = Files.readAllBytes(new File(getFilesDir(), "launch.json").toPath());
            return new JSONObject(new String(handoff, StandardCharsets.UTF_8))
                    .optString("game", "26.3");
        } catch (IOException | JSONException e) {
            return "26.3";
        }
    }

    /**
     * Loads a verified custom native-mod {@code libmeridian.so} before {@code NativeActivity}
     * starts its native thread, or clears the override if loading fails. Adapted from Starling's
     * {@code StarlingActivity.loadGame} ({@code v0.9.0}).
     */
    private void loadNativeMods() {
        String stamp = NativeMods.stamp(this);
        if (stamp != null) {
            try {
                Os.setenv("MERIDIAN_APK_STAMP", stamp, true);
            } catch (ErrnoException e) {
                Log.w("Meridian", "Could not export MERIDIAN_APK_STAMP", e);
            }
        }
        boolean mainGame = chooseEngine();
        // A custom build is made for the main game's engine only.
        File customLib = mainGame ? NativeMods.choose(this, appVersionName()) : null;
        if (customLib == null) {
            try {
                Os.unsetenv("MERIDIAN_GAME_LIBRARY");
            } catch (ErrnoException ignored) {
            }
            return;
        }
        try {
            Os.setenv("MERIDIAN_GAME_LIBRARY", customLib.getAbsolutePath(), true);
            System.load(customLib.getAbsolutePath());
        } catch (UnsatisfiedLinkError | ErrnoException | SecurityException e) {
            Log.w("Meridian", "Could not load custom native library", e);
            try {
                Os.unsetenv("MERIDIAN_GAME_LIBRARY");
            } catch (ErrnoException ignored) {
            }
            String reason = e.getMessage();
            NativeMods.setAside(
                    new File(getFilesDir(), "native"),
                    "The custom native-mod build could not be loaded"
                            + (reason == null || reason.isEmpty() ? "." : ": " + reason));
        }
    }

    /** Keeps the insets the native side asks for. API 28 and later. */
    private void readInsets(WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= 30) {
            imeHeight = insets.getInsets(WindowInsets.Type.ime()).bottom;
        }
        DisplayCutout cutout = insets.getDisplayCutout();
        int left = cutout == null ? 0 : cutout.getSafeInsetLeft();
        int top = cutout == null ? 0 : cutout.getSafeInsetTop();
        int right = cutout == null ? 0 : cutout.getSafeInsetRight();
        int bottom = cutout == null ? 0 : cutout.getSafeInsetBottom();
        safeInsets = new int[] {left, top, right, bottom};
        int dockBottom = -1; // Unknown until typed insets are available.
        int chromeTop = -1;
        if (Build.VERSION.SDK_INT >= 30) {
            android.graphics.Insets bars = insets.getInsetsIgnoringVisibility(
                    WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            // Back-swipe regions accept taps. Only mandatory gestures reserve layout space.
            android.graphics.Insets gestures = insets.getInsets(WindowInsets.Type.mandatorySystemGestures());
            left = Math.max(left, Math.max(bars.left, gestures.left));
            // Keep portrait headers below the status band even while immersive:
            // a transient swipe overlay must not cover controls or move them.
            // The larger mandatory pull-down band is still available separately.
            chromeTop = Math.max(top,
                    insets.getInsetsIgnoringVisibility(WindowInsets.Type.statusBars()).top);
            top = Math.max(chromeTop, Math.max(bars.top, gestures.top));
            right = Math.max(right, Math.max(bars.right, gestures.right));
            // A hidden navigation bar's *stable* size is not an occupied edge. Keep the
            // real cutout, visible bar and mandatory gesture region. The tabs carry 8 dp
            // of their own below the labels, which the visible bar replaces.
            int navBottom = insets.getInsets(WindowInsets.Type.navigationBars()).bottom;
            int tabsGap = Math.round(8 * getResources().getDisplayMetrics().density);
            dockBottom = Math.max(bottom, navBottom - tabsGap);
            bottom = Math.max(dockBottom, gestures.bottom);
        } else {
            left = Math.max(left, insets.getStableInsetLeft());
            chromeTop = Math.max(top, insets.getStableInsetTop());
            top = chromeTop;
            right = Math.max(right, insets.getStableInsetRight());
            // On 28-29 the live system inset may include the IME: cap it at
            // the stable navigation-bar depth; keyboard routes handle the IME separately.
            bottom = Math.max(bottom, Math.min(insets.getSystemWindowInsetBottom(),
                    insets.getStableInsetBottom()));
            if (Build.VERSION.SDK_INT >= 29) {
                android.graphics.Insets gestures = insets.getMandatorySystemGestureInsets();
                left = Math.max(left, gestures.left);
                top = Math.max(top, gestures.top);
                right = Math.max(right, gestures.right);
                bottom = Math.max(bottom, gestures.bottom);
            }
        }
        launcherInsets = new int[] {left, top, right, bottom, dockBottom, chromeTop};
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // App-private launch.json is only an early orientation hint. Native still consumes and
        // validates the hand-off. Do not let an exported launch Intent opt into landscape.
        // Request it before the native surface starts, including for older custom game libraries.
        inGame = new File(getFilesDir(), "launch.json").isFile();
        if (inGame) {
            requestGameLandscape();
        }
        loadNativeMods();
        // The launcher follows the phone's font size, and "Remove animations" until its own
        // switch is used.
        try {
            Os.setenv("MERIDIAN_FONT_SCALE",
                    Float.toString(getResources().getConfiguration().fontScale), true);
            if (Settings.Global.getFloat(getContentResolver(),
                    Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f) {
                Os.setenv("MERIDIAN_REDUCE_MOTION", "1", true);
            }
        } catch (ErrnoException ignored) {
            // The launcher looks and moves as it does by default.
        }
        if (!inGame && Build.VERSION.SDK_INT >= 30) {
            // The native side starts drawing before the first insets arrive: without these the tabs
            // jump up by the bar's height after the first frame.
            readInsets(getWindowManager().getCurrentWindowMetrics().getWindowInsets());
        }
        super.onCreate(savedInstanceState);
        if (savedInstanceState != null) {
            pendingImportDest = savedInstanceState.getString(STATE_IMPORT_DEST);
            pendingImportMaxBytes = savedInstanceState.getLong(STATE_IMPORT_MAX_BYTES, 0L);
        }
        applySystemBars();
        if (Build.VERSION.SDK_INT < 30) {
            View decor = getWindow().getDecorView();
            launcherImeListener = () -> {
                Rect visible = new Rect();
                int[] location = new int[2];
                decor.getWindowVisibleDisplayFrame(visible);
                decor.getLocationOnScreen(location);
                int threshold = (int) (100 * getResources().getDisplayMetrics().density);
                // ponytail: old Android exposes no typed IME inset; this visible-frame heuristic
                // can miss keyboards on fullscreen implementations. Use typed IME insets on 30+.
                launcherLegacyImeHeight = LauncherIme.overlap(
                        location[1], decor.getHeight(), visible.bottom, threshold);
            };
            decor.getViewTreeObserver().addOnGlobalLayoutListener(launcherImeListener);
        }
        if (Build.VERSION.SDK_INT >= 28) {
            getWindow().getDecorView().setOnApplyWindowInsetsListener((view, insets) -> {
                readInsets(insets);
                return view.onApplyWindowInsets(insets);
            });
        }
        // Not on a re-creation (Android re-delivers the VIEW intent after the process died):
        // that would stage the same file again.
        if (savedInstanceState == null) {
            handleIncomingIntent(getIntent());
        }
    }

    @Override
    protected void onDestroy() {
        if (launcherImeListener != null) {
            ViewTreeObserver observer = getWindow().getDecorView().getViewTreeObserver();
            if (observer.isAlive()) {
                observer.removeOnGlobalLayoutListener(launcherImeListener);
            }
            launcherImeListener = null;
            launcherLegacyImeHeight = 0;
        }
        super.onDestroy();
    }

    @Override
    protected void onSaveInstanceState(Bundle outState) {
        super.onSaveInstanceState(outState);
        if (pendingImportDest != null) {
            outState.putString(STATE_IMPORT_DEST, pendingImportDest);
            outState.putLong(STATE_IMPORT_MAX_BYTES, pendingImportMaxBytes);
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleIncomingIntent(intent);
    }

    @SuppressWarnings("deprecation")
    private void handleIncomingIntent(Intent intent) {
        if (intent == null) {
            return;
        }
        String action = intent.getAction();
        Uri uri = null;
        if (Intent.ACTION_VIEW.equals(action)) {
            uri = intent.getData();
            // Never treat a web URL as an imported file or try to fetch it.
            if (uri != null && ("https".equalsIgnoreCase(uri.getScheme())
                    || "http".equalsIgnoreCase(uri.getScheme()))) {
                String incoming = uri.toString();
                if (ProfileLinkPolicy.validUrl(incoming)) pendingProfileLink.set(incoming);
                intent.setAction(null);
                intent.setData(null);
                return;
            }
        } else if (Intent.ACTION_SEND.equals(action)) {
            uri = Build.VERSION.SDK_INT >= 33
                    ? intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri.class)
                    : intent.getParcelableExtra(Intent.EXTRA_STREAM);
            if (uri == null && intent.getClipData() != null && intent.getClipData().getItemCount() > 0) {
                uri = intent.getClipData().getItemAt(0).getUri();
            }
        }
        if (uri == null) {
            return;
        }
        intent.setAction(null);
        intent.setData(null);
        final boolean gameRunning = new File(getFilesDir(), "launch-running").exists();
        copyUriToFiles(uri, PENDING_OPEN, MAX_PENDING_OPEN, false, name -> {
            if (gameRunning) {
                runOnUiThread(() -> Toast.makeText(
                        this,
                        "Staged '" + name + "' — return to the Meridian launcher to confirm import",
                        Toast.LENGTH_LONG).show());
            }
        });
    }

    private interface StagedCallback {
        void onStaged(String displayName);
    }

    private void writeImportErrorNow(final String dest, final String message) {
        File errFile = new File(getFilesDir(), dest + ".error");
        File errPart = new File(getFilesDir(), dest + ".error.part");
        try (OutputStream out = new FileOutputStream(errPart)) {
            out.write(message.getBytes(StandardCharsets.UTF_8));
        } catch (Exception e) {
            Log.w("Meridian", "Could not write import error", e);
            errPart.delete();
            try {
                new File(getFilesDir(), dest + ".cancelled").createNewFile();
            } catch (Exception ignored) {
            }
            return;
        }
        if (!errPart.renameTo(errFile)) {
            errPart.delete();
            try {
                new File(getFilesDir(), dest + ".cancelled").createNewFile();
            } catch (Exception ignored) {
            }
        }
    }

    private void writeImportError(final String dest, final String message) {
        runCopy(dest, () -> writeImportErrorNow(dest, message));
    }

    private void copyUriToFiles(
            final Uri uri,
            final String dest,
            final long maxBytes,
            final boolean writeCancelMarker,
            final StagedCallback onDone) {
        // Only content:// is read: a file:// URI would let another app make this one copy its own
        // private files.
        if (!"content".equals(uri.getScheme())) {
            Log.w("Meridian", "Ignoring a non-content import URI");
            if (writeCancelMarker) {
                writeImportError(
                        dest,
                        "File manager returned an unsupported URI. Try Android's built-in Files app.");
            }
            return;
        }
        runCopy(dest, () -> {
            String displayName = uri.getLastPathSegment();
            if (displayName == null || displayName.isEmpty()) {
                displayName = dest;
            }
            try (Cursor cursor = getContentResolver().query(
                    uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
                if (cursor != null && cursor.moveToFirst()) {
                    String name = cursor.getString(0);
                    if (name != null && !name.isEmpty()) {
                        displayName = name;
                    }
                }
            } catch (Exception e) {
                Log.w("Meridian", "Could not query display name", e);
            }
            if (displayName.codePointCount(0, displayName.length()) > MAX_DISPLAY_NAME) {
                displayName = displayName.substring(0, displayName.offsetByCodePoints(0, MAX_DISPLAY_NAME));
            }
            File target = new File(getFilesDir(), dest);
            File part = new File(getFilesDir(), dest + ".part");
            File nameFile = new File(getFilesDir(), dest + ".name");
            try (InputStream in = getContentResolver().openInputStream(uri);
                 OutputStream out = new FileOutputStream(part)) {
                if (in == null) {
                    part.delete();
                    writeImportErrorNow(dest, "Could not open the selected file.");
                    return;
                }
                byte[] buffer = new byte[64 * 1024];
                long total = 0;
                for (int n; total <= maxBytes && (n = in.read(buffer)) != -1; ) {
                    if (n == 0) {
                        continue;
                    }
                    int chunk = (int) Math.min(n, maxBytes + 1 - total);
                    out.write(buffer, 0, chunk);
                    total += chunk;
                }
            } catch (Exception e) {
                Log.w("Meridian", "Could not copy chosen import", e);
                part.delete();
                String reason = e.getMessage();
                if (reason == null || reason.isEmpty()) {
                    reason = e.getClass().getSimpleName();
                }
                writeImportErrorNow(dest, "Could not read the selected file: " + reason);
                return;
            }
            try (OutputStream out = new FileOutputStream(nameFile)) {
                out.write(displayName.getBytes(StandardCharsets.UTF_8));
            } catch (Exception e) {
                Log.w("Meridian", "Could not write import display name", e);
            }
            if (!part.renameTo(target)) {
                part.delete();
                writeImportErrorNow(dest, "Could not save the selected file.");
                return;
            }
            if (onDone != null) {
                onDone.onStaged(displayName);
            }
        });
    }

    /**
     * VIEW/SEND stagings share one set of pending-open files, so they run one at a time. Picker
     * imports have their own dest names and get their own thread: a stalled content provider
     * must not block them.
     */
    private void runCopy(String dest, Runnable copy) {
        if (PENDING_OPEN.equals(dest)) {
            importCopier.execute(copy);
        } else {
            new Thread(copy, "import-copy").start();
        }
    }

    /** Active link DNS servers, for _minecraft._tcp SRV resolution (Android lacks /etc/resolv.conf). */
    public String[] dnsServers() {
        ConnectivityManager cm = (ConnectivityManager) getSystemService(Context.CONNECTIVITY_SERVICE);
        if (cm == null) {
            return new String[0];
        }
        Network active = cm.getActiveNetwork();
        if (active == null) {
            return new String[0];
        }
        LinkProperties link = cm.getLinkProperties(active);
        if (link == null) {
            return new String[0];
        }
        List<InetAddress> addrs = link.getDnsServers();
        if (addrs == null || addrs.isEmpty()) {
            return new String[0];
        }
        ArrayList<String> out = new ArrayList<>(addrs.size());
        for (InetAddress addr : addrs) {
            if (addr == null) {
                continue;
            }
            String host = addr.getHostAddress();
            if (host != null && !host.isEmpty()) {
                out.add(host);
            }
        }
        return out.toArray(new String[0]);
    }

    /** Display cutout insets in window pixels, ordered left, top, right, bottom. */
    public int[] safeInsets() {
        return safeInsets;
    }

    public int[] launcherInsets() {
        return launcherInsets;
    }

    /** The keyboard's height in window pixels (0 when it's away), for the game to lift its text
     *  fields above it: the fullscreen window doesn't shrink for it. */
    public int imeHeight() {
        return imeHeight;
    }

    /** Launcher overlap; do not change the game's existing IME measurement. */
    public int launcherImeHeight() {
        return Build.VERSION.SDK_INT >= 30 ? imeHeight : launcherLegacyImeHeight;
    }

    /**
     * In the game the status and navigation bars hide; a swipe from the edge shows them for a
     * moment, so a stray swipe or press can't leave the game (immersive mode). The launcher
     * shows them over its own background; its layout keeps clear of them (launcherInsets).
     */
    @SuppressWarnings("deprecation")
    private void applySystemBars() {
        Window window = getWindow();
        if (inGame) {
            window.addFlags(WindowManager.LayoutParams.FLAG_FULLSCREEN);
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_FULLSCREEN);
            window.setStatusBarColor(Color.TRANSPARENT);
            window.setNavigationBarColor(Color.TRANSPARENT);
            if (Build.VERSION.SDK_INT >= 29) {
                window.setNavigationBarContrastEnforced(false);
            }
        }
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController controller = window.getInsetsController();
            if (controller == null) return;
            if (inGame) {
                controller.hide(WindowInsets.Type.systemBars());
                controller.setSystemBarsBehavior(
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
            } else {
                controller.show(WindowInsets.Type.systemBars());
                // White icons: the launcher is dark in the phone's light theme too.
                controller.setSystemBarsAppearance(0,
                        WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                                | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);
            }
        } else {
            int layout = View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                    | View.SYSTEM_UI_FLAG_LAYOUT_STABLE;
            int hidden = View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                    | View.SYSTEM_UI_FLAG_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION;
            window.getDecorView().setSystemUiVisibility(inGame ? layout | hidden : layout);
        }
    }

    /**
     * Capture the mouse for the game's mouse look, or let it go: captured, its pointer hides and
     * its moves come to the game as relative motion, through NativeActivity's input queue like
     * every other event. Fingers are not affected.
     */
    public void capturePointer(final boolean capture) {
        runOnUiThread(() -> {
            pointerWanted = capture;
            if (capture) {
                getWindow().getDecorView().requestPointerCapture();
            } else {
                getWindow().getDecorView().releasePointerCapture();
            }
        });
    }

    /**
     * Start the app again in a fresh process once this one ends (RestartActivity): the launcher
     * and the game each run in their own. The game ends this process right after asking.
     */
    public void restart() throws InterruptedException {
        // RestartActivity ends this process after three seconds.
        finishExport();
        // Android destroyed the activity (swiped away): don't open the launcher by itself.
        if (isDestroyed()) return;
        startActivity(new Intent(this, RestartActivity.class)
                .putExtra(RestartActivity.AFTER, Process.myPid())
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        runOnUiThread(() -> {
            // Nothing left on screen for Android to bring back when the process ends.
            finish();
            overridePendingTransition(0, 0);
        });
    }

    /** The browser on an https:// page (the Microsoft sign-in); false where none can. */
    public boolean openLink(String url) {
        if (!url.startsWith("https://")) {
            return false;
        }
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            return true;
        } catch (ActivityNotFoundException | SecurityException e) {
            return false;
        }
    }

    /** Puts `text` on the clipboard (the launcher's Copy on its game log). */
    public void copyText(String text) {
        runOnUiThread(() -> {
            ClipboardManager clipboard = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
            if (clipboard != null) {
                clipboard.setPrimaryClip(ClipData.newPlainText("Meridian game log", text));
            }
        });
    }

    /**
     * Why this app's earlier processes ended (Android 11 and newer; empty before), one per line:
     * the OS's own record, for a diagnostic report. Reason, status, importance, time and the
     * system's description only: no traces.
     */
    public String exitReasons() {
        if (Build.VERSION.SDK_INT < 30) {
            return "";
        }
        ActivityManager manager = (ActivityManager) getSystemService(ACTIVITY_SERVICE);
        if (manager == null) {
            return "";
        }
        StringBuilder text = new StringBuilder();
        for (ApplicationExitInfo info : manager.getHistoricalProcessExitReasons(getPackageName(), 0, 10)) {
            text.append("time=").append(info.getTimestamp())
                    .append(" reason=").append(info.getReason())
                    .append(" status=").append(info.getStatus())
                    .append(" importance=").append(info.getImportance())
                    .append(" description=").append(info.getDescription())
                    .append('\n');
        }
        return text.toString();
    }

    /**
     * Offers the diagnostic ZIP at {@code path} to the system's share sheet, through
     * {@link DiagnosticsProvider}. An exported world goes to the system's save screen instead:
     * not every phone's share sheet can save to the phone. False where the file isn't one it
     * serves.
     */
    public boolean shareFile(final String path) {
        File file = new File(path);
        Uri uri = DiagnosticsProvider.uriFor(this, file);
        if (uri == null) {
            return false;
        }
        Intent send = new Intent(Intent.ACTION_SEND)
                .setType("application/zip")
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        // setClipData returns nothing, so it can't sit in the chain above.
        send.setClipData(ClipData.newRawUri(file.getName(), uri));
        // This is the system picker: let Android supply its localized action title.
        final Intent chooser = Intent.createChooser(send, null)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        final boolean export = "exports".equals(file.getParentFile().getName());
        runOnUiThread(() -> {
            if (export) {
                // Kept outside the process: Android may end it while the save screen is open.
                getPreferences(MODE_PRIVATE).edit().putString("export", path).commit();
                try {
                    startActivityForResult(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                            .addCategory(Intent.CATEGORY_OPENABLE).setType("application/zip")
                            .putExtra(Intent.EXTRA_TITLE, file.getName()), SAVE_EXPORT);
                    return;
                } catch (ActivityNotFoundException | SecurityException e) {
                    Log.w("Meridian", "No save screen, sharing instead", e);
                }
            }
            try {
                startActivity(chooser);
            } catch (ActivityNotFoundException | SecurityException e) {
                Log.w("Meridian", "No share target opened", e);
            }
        });
        return true;
    }

    /** The copy of an exported world that is running, or the last one. */
    private volatile Thread exportSave;

    /** Waits for that copy: the process must not end on half a ZIP. */
    public void finishExport() throws InterruptedException {
        Thread save = exportSave;
        if (save != null) save.join();
    }

    /** Copies the exported world to the document the player made for it. */
    private void saveExport(final Uri target) {
        final String path = getPreferences(MODE_PRIVATE).getString("export", null);
        Thread save = new Thread(() -> {
            String said;
            try (InputStream in = new FileInputStream(String.valueOf(path));
                 OutputStream out = getContentResolver().openOutputStream(target, "wt")) {
                if (out == null) throw new java.io.IOException("No output stream");
                byte[] buffer = new byte[64 * 1024];
                for (int n; (n = in.read(buffer)) > 0; ) out.write(buffer, 0, n);
                said = "World saved";
            } catch (java.io.IOException | RuntimeException e) {
                Log.w("Meridian", "Could not save the exported world", e);
                // Half a ZIP must not pass for a backup.
                try {
                    android.provider.DocumentsContract.deleteDocument(getContentResolver(), target);
                } catch (java.io.IOException | RuntimeException ignored) {
                    Log.w("Meridian", "Could not remove the unfinished file", ignored);
                }
                said = "Couldn't save the world. Check the free space and try again.";
            }
            final String text = said;
            runOnUiThread(() -> android.widget.Toast.makeText(this, text,
                    android.widget.Toast.LENGTH_LONG).show());
        }, "export-save");
        exportSave = save;
        save.start();
    }

    private final java.util.concurrent.atomic.AtomicReference<String> pendingProfileLink =
            new java.util.concurrent.atomic.AtomicReference<>();

    /** Drained only by the verified-links launcher; never launches or changes a profile. */
    public String takeProfileLink() {
        return pendingProfileLink.getAndSet(null);
    }

    public boolean shareProfileLink(final String url, final String caption,
            final int destination, final long ticket) {
        if (ticket <= 0 || destination < 0 || destination > 3 || !ProfileLinkPolicy.validOutgoingUrl(url)
                || caption == null || caption.length() > 256 || isFinishing() || isDestroyed()) return false;
        final long generation = focusGeneration.get();
        synchronized (shareCardLock) {
            if (cardResult == 0) return false;
            cardTicket = ticket;
            cardResult = 0;
        }
        runOnUiThread(() -> {
            synchronized (shareCardLock) {
                if (cardTicket != ticket || cardResult != 0) return;
                if (isFinishing() || isDestroyed() || !hasWindowFocus()
                        || generation != focusGeneration.get()) {
                    cardResult = 3;
                    return;
                }
                try {
                    final String text = ProfileLinkPolicy.payload(url, caption, destination);
                    if (destination == 2) {
                        ClipboardManager manager = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
                        if (manager == null) throw new IllegalStateException("No clipboard");
                        manager.setPrimaryClip(ClipData.newPlainText("Meridian profile link", text));
                        cardResult = 7;
                        return;
                    }
                    Intent send = new Intent(Intent.ACTION_SEND).setType("text/plain")
                            .putExtra(Intent.EXTRA_TEXT, text);
                    String preferred = destination == 1 ? "com.discord"
                            : (destination == 3 ? "com.facebook.katana" : null);
                    if (preferred != null) {
                        try {
                            startActivity(new Intent(send).setPackage(preferred));
                            cardResult = 1;
                            return;  // Opens an editor/share target only. Never sends on the user's behalf.
                        } catch (ActivityNotFoundException | SecurityException unavailable) {
                            // Keep the same link payload in the chooser; don't enumerate apps.
                        }
                    }
                    startActivity(Intent.createChooser(send, null));
                    cardResult = 1;
                } catch (RuntimeException unavailable) {
                    cardResult = destination == 2 ? 8 : 5;
                }
            }
        });
        return true;
    }

    // Ticket/result pairs are scoped to a single explicit tap. All accesses under this lock.
    // 0 pending, 1 composer opened, 2 copied, 3 interrupted, 4 PNG failed,
    // 5 no share handler, 6 clipboard failed; -1 stale/rejected/cancelled.
    private final Object shareCardLock = new Object();
    private long cardTicket;
    // One bounded, explicitly requested Files export at a time (UI thread only).
    private byte[] pendingSavedCard;
    private long pendingSavedCardTicket;
    private int cardResult = -1;
    private final java.util.concurrent.atomic.AtomicLong focusGeneration =
            new java.util.concurrent.atomic.AtomicLong();

    public int profileCardStatus(long ticket, boolean cancel) {
        synchronized (shareCardLock) {
            if (cardTicket != ticket) return -1;
            if (cancel && cardResult == 0) cardResult = -1;
            return cardResult;
        }
    }

    private void failCard(long ticket, int reason) {
        synchronized (shareCardLock) {
            if (cardTicket == ticket && cardResult == 0) cardResult = reason;
        }
    }

    /** 0 chooser, 1 Discord, 2 image clipboard, 3 Facebook, 4 save to Files, 5 Messenger. */
    public boolean shareProfileCard(final byte[] png, final String url, final String caption,
            final int destination, final long ticket) {
        if (ticket <= 0 || destination < 0 || destination > 5 || !ShareCardStore.accepts(png)
                || url == null || caption == null || caption.length() > 256
                || (url.isEmpty() ? !caption.isEmpty() || destination == 3
                        : !ProfileLinkPolicy.validOutgoingUrl(url) || destination == 2 || destination == 4)
                || isFinishing() || isDestroyed()) return false;
        final String text = url.isEmpty() ? null : ProfileLinkPolicy.artworkPayload(url, caption, destination);
        final long generation = focusGeneration.get();
        synchronized (shareCardLock) {
            if (cardResult == 0) return false;
            cardTicket = ticket;
            cardResult = 0;
        }
        if (destination == 4) {
            runOnUiThread(() -> {
                synchronized (shareCardLock) {
                    if (cardTicket != ticket || cardResult != 0) return;
                    if (isFinishing() || isDestroyed() || !hasWindowFocus()
                            || generation != focusGeneration.get()) {
                        cardResult = 3;
                        return;
                    }
                    if (pendingSavedCard != null) { cardResult = 10; return; }
                    pendingSavedCard = png;
                    pendingSavedCardTicket = ticket;
                    try {
                        Intent save = new Intent(Intent.ACTION_CREATE_DOCUMENT)
                                .addCategory(Intent.CATEGORY_OPENABLE).setType("image/png")
                                .putExtra(Intent.EXTRA_TITLE, "Meridian profile.png");
                        startActivityForResult(save, SAVE_PROFILE_CARD);
                    } catch (RuntimeException unavailable) {
                        pendingSavedCard = null;
                        cardResult = 10;
                    }
                }
            });
            return true;
        }
        try {
            new Thread(() -> {
                try {
                    final boolean clipboard = destination == 2;
                    File poster = ShareCardStore.save(getCacheDir(), png, clipboard);
                    Uri uri = ProfileCardProvider.uri(this, poster, clipboard);
                    runOnUiThread(() -> {
                        synchronized (shareCardLock) {
                            if (cardTicket != ticket || cardResult != 0) { poster.delete(); return; }
                            if (isFinishing() || isDestroyed() || !hasWindowFocus()
                                    || generation != focusGeneration.get()) {
                                poster.delete();
                                cardResult = 3;
                                return; // Never dispatch later on focus regain; require another tap.
                            }
                            try {
                                if (clipboard) {
                                    ClipboardManager manager = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
                                    if (manager == null) throw new IllegalStateException("No clipboard");
                                    // Android's clipboard service grants the paste receiver access
                                    // to this exact private URI. No recipient enumeration or broad grant.
                                    manager.setPrimaryClip(ClipData.newUri(getContentResolver(), "Meridian", uri));
                                    cardResult = 2;
                                } else {
                                    openProfileCardShare(uri, destination, text);
                                    cardResult = 1;
                                }
                            } catch (RuntimeException e) {
                                poster.delete();
                                cardResult = clipboard ? 6 : 5;
                            }
                        }
                    });
                } catch (java.io.IOException | RuntimeException e) {
                    failCard(ticket, 4);
                }
            }, "Meridian profile image").start();
        } catch (RuntimeException e) { failCard(ticket, 4); return false; }
        return true; // Submission only; result and retry are shown inside the originating sheet.
    }

    private void openProfileCardShare(Uri uri, int destination, String text) {
        ClipData clip = ClipData.newRawUri("Meridian profile", uri);
        Intent send = new Intent(Intent.ACTION_SEND).setType("image/png")
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        send.setClipData(clip);
        if (text != null) send.putExtra(Intent.EXTRA_TEXT, text);
        String preferred = destination == 1 ? "com.discord"
                : (destination == 3 ? "com.facebook.katana"
                : (destination == 5 ? "com.facebook.orca" : null));
        if (preferred != null) {
            try {
                // Same PNG and URL in both the targeted and unscoped fallback intents.
                startActivity(new Intent(send).setPackage(preferred));
                return;
            } catch (ActivityNotFoundException | SecurityException unavailable) {
                // Keep the same payload and let the user choose an available app.
                if (destination == 5) {
                    android.widget.Toast.makeText(this, "Messenger unavailable. Choose another app.",
                            android.widget.Toast.LENGTH_SHORT).show();
                }
            }
        }
        Intent chooser = Intent.createChooser(send, null);
        chooser.setClipData(clip);
        chooser.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        startActivity(chooser);
    }

    /** The system's file picker for a PNG skin; the chosen file lands in files/picked-skin.png,
     *  where the launcher reads it. False where no picker can open. */
    public boolean pickSkin() {
        Intent pick = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("image/png");
        if (pick.resolveActivity(getPackageManager()) == null) {
            return false;
        }
        runOnUiThread(() -> {
            try {
                startActivityForResult(pick, PICK_SKIN);
            } catch (ActivityNotFoundException | SecurityException e) {
                Log.w("Meridian", "No file picker opened", e);
            }
        });
        return true;
    }

    /** The system's file picker for an importable file; the chosen file lands in files/<destName>,
     *  its display name in files/<destName>.name, or files/<destName>.cancelled on cancel. */
    public boolean pickImport(String mime, String destName, long maxBytes) {
        if (destName == null || destName.isEmpty() || destName.contains("/")
                || destName.contains("\\") || destName.contains("..") || maxBytes <= 0) {
            return false;
        }
        Intent pick = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType(mime);
        if (pick.resolveActivity(getPackageManager()) == null) {
            return false;
        }
        pendingImportDest = destName;
        pendingImportMaxBytes = maxBytes;
        runOnUiThread(() -> {
            try {
                startActivityForResult(pick, PICK_IMPORT);
            } catch (ActivityNotFoundException | SecurityException e) {
                Log.w("Meridian", "No file picker opened", e);
                writeImportError(destName, "No file picker could be opened on this device.");
            }
        });
        return true;
    }

    /** Copies a saved PNG screenshot into Android's Pictures/Meridian gallery (API 29+). */
    public boolean saveScreenshot(final String path) {
        if (Build.VERSION.SDK_INT < 29 || path == null || path.isEmpty()) {
            return false;
        }
        final File src = new File(path);
        if (!src.isFile()) {
            return false;
        }
        new Thread(() -> {
            ContentValues values = new ContentValues();
            values.put(MediaStore.Images.Media.DISPLAY_NAME, src.getName());
            values.put(MediaStore.Images.Media.MIME_TYPE, "image/png");
            values.put(MediaStore.Images.Media.RELATIVE_PATH,
                    Environment.DIRECTORY_PICTURES + "/Meridian");
            values.put(MediaStore.Images.Media.IS_PENDING, 1);
            Uri uri = null;
            try {
                uri = getContentResolver().insert(
                        MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values);
                if (uri == null) {
                    return;
                }
                try (InputStream in = new FileInputStream(src);
                     OutputStream out = getContentResolver().openOutputStream(uri)) {
                    if (out == null) {
                        getContentResolver().delete(uri, null, null);
                        return;
                    }
                    byte[] buffer = new byte[64 * 1024];
                    for (int n; (n = in.read(buffer)) > 0; ) {
                        out.write(buffer, 0, n);
                    }
                }
                ContentValues done = new ContentValues();
                done.put(MediaStore.Images.Media.IS_PENDING, 0);
                getContentResolver().update(uri, done, null, null);
            } catch (Exception e) {
                Log.w("Meridian", "Could not save screenshot to gallery", e);
                if (uri != null) {
                    try {
                        getContentResolver().delete(uri, null, null);
                    } catch (Exception ignored) {
                    }
                }
            }
        }, "screenshot-gallery").start();
        return true;
    }

    /**
     * Buzzes the phone through steps of {@code timings} (milliseconds) at {@code amplitudes}
     * (1 to 255), as a game event feels: a block broken, a hit taken. A phone without a motor
     * stays still. Adapted from Starling's vibrate, which plays one step.
     */
    @SuppressWarnings("deprecation")
    public void vibrate(long[] timings, int[] amplitudes) {
        try {
            Vibrator motor = motor();
            Log.d("MeridianHaptics", "vibrate steps=" + timings.length);
            if (motor == null || !motor.hasVibrator() || timings.length == 0) {
                return;
            }
            if (motor.hasAmplitudeControl()) {
                motor.vibrate(VibrationEffect.createWaveform(timings, amplitudes, -1));
            } else {
                // A timings-only waveform alternates off and on: off for nothing, then on for as
                // long as the steps last in all.
                long total = 0;
                for (long millis : timings) {
                    total += millis;
                }
                motor.vibrate(VibrationEffect.createWaveform(new long[] {0, total}, -1));
            }
        } catch (RuntimeException e) {
            Log.w("Meridian", "Could not vibrate", e);
        }
    }

    /** The phone's default vibration motor; null where there is none. */
    @SuppressWarnings("deprecation")
    private Vibrator motor() {
        if (Build.VERSION.SDK_INT >= 31) {
            VibratorManager motors =
                    (VibratorManager) getSystemService(Context.VIBRATOR_MANAGER_SERVICE);
            return motors == null ? null : motors.getDefaultVibrator();
        }
        return (Vibrator) getSystemService(Context.VIBRATOR_SERVICE);
    }

    /** A short tick for a touch control pressed, unless the phone's own touch feedback is off.
     *  The view's VIRTUAL_KEY haptic would follow that setting by itself, but some phones map
     *  no vibration to it (Samsung's: "vibration absent for constant 1"), so the tick is played
     *  directly. */
    public void tick() {
        try {
            if (Settings.System.getInt(getContentResolver(),
                    Settings.System.HAPTIC_FEEDBACK_ENABLED, 1) == 0) {
                return;
            }
            Vibrator motor = motor();
            Log.d("MeridianHaptics", "tick");
            if (motor == null || !motor.hasVibrator()) {
                return;
            }
            motor.vibrate(Build.VERSION.SDK_INT >= 29
                    ? VibrationEffect.createPredefined(VibrationEffect.EFFECT_TICK)
                    : VibrationEffect.createOneShot(15, VibrationEffect.DEFAULT_AMPLITUDE));
        } catch (RuntimeException e) {
            Log.w("Meridian", "Could not tick", e);
        }
    }

    /** Held while the LAN world list listens; Wi-Fi drops incoming multicast without it. */
    private WifiManager.MulticastLock multicastLock;

    /** Takes (on) or gives back the Wi-Fi multicast lock. Counted, so overlapping listeners
     *  each pair one call of each. */
    public synchronized void multicast(boolean on) {
        try {
            if (multicastLock == null) {
                WifiManager wifi = (WifiManager) getApplicationContext()
                        .getSystemService(Context.WIFI_SERVICE);
                if (wifi == null) {
                    return;
                }
                multicastLock = wifi.createMulticastLock("meridian-lan");
            }
            if (on) {
                multicastLock.acquire();
            } else if (multicastLock.isHeld()) {
                multicastLock.release();
            }
        } catch (RuntimeException e) {
            Log.w("Meridian", "Could not change the multicast lock", e);
        }
    }

    /** The sensors, for the gyroscope the touch controls can aim with. */
    private SensorManager sensors;
    /** What the gyroscope turned since the game last took it: radians about the device's own x
     *  and y (those of its natural portrait). */
    private final float[] gyroTurned = new float[2];
    /** The last gyroscope event's time (ns), 0 before the first one since it started. */
    private long gyroLast;
    private final SensorEventListener gyroListener = new SensorEventListener() {
        @Override
        public void onSensorChanged(SensorEvent event) {
            long last = gyroLast;
            gyroLast = event.timestamp;
            float seconds = (event.timestamp - last) * 1e-9f;
            // The first event, or one after a gap: nothing to integrate over.
            if (last == 0 || seconds <= 0 || seconds > 0.1f) {
                return;
            }
            synchronized (gyroTurned) {
                gyroTurned[0] += event.values[0] * seconds;
                gyroTurned[1] += event.values[1] * seconds;
            }
        }

        @Override
        public void onAccuracyChanged(Sensor sensor, int accuracy) {
        }
    };

    /** Start or stop listening to the gyroscope; false when the phone has none. Adapted from
     *  Starling's gyroscope. */
    public boolean gyroscope(boolean on) {
        if (sensors == null) {
            sensors = (SensorManager) getSystemService(Context.SENSOR_SERVICE);
        }
        Sensor gyro = sensors == null ? null : sensors.getDefaultSensor(Sensor.TYPE_GYROSCOPE);
        if (gyro == null) {
            return false;
        }
        Log.d("MeridianHaptics", "gyroscope " + (on ? "on" : "off"));
        if (on) {
            gyroLast = 0;
            // Every 5 ms (200 Hz, the most an app gets without asking for more): a frame at
            // 120 fps still has a turn to take.
            sensors.registerListener(gyroListener, gyro, 5000);
        } else {
            sensors.unregisterListener(gyroListener);
        }
        synchronized (gyroTurned) {
            gyroTurned[0] = 0;
            gyroTurned[1] = 0;
        }
        return true;
    }

    /** What the gyroscope turned since the last call (radians about the device's x and y) and
     *  the display's rotation (Surface.ROTATION_*); it counts again from there. */
    @SuppressWarnings("deprecation")
    public float[] takeGyro() {
        int rotation = Build.VERSION.SDK_INT >= 30
                ? getDisplay().getRotation()
                : getWindowManager().getDefaultDisplay().getRotation();
        synchronized (gyroTurned) {
            float[] taken = {gyroTurned[0], gyroTurned[1], rotation};
            gyroTurned[0] = 0;
            gyroTurned[1] = 0;
            return taken;
        }
    }

    /**
     * The display's fastest supported refresh rate (Hz), or 60 when Android does not say.
     * Adapted from Starling's StarlingActivity.maxRefreshRate (`v0.9.0`).
     */
    @SuppressWarnings("deprecation")
    public float maxRefreshRate() {
        android.view.Display display = Build.VERSION.SDK_INT >= 30
                ? getDisplay()
                : getWindowManager().getDefaultDisplay();
        float best = 0;
        if (display != null) {
            for (android.view.Display.Mode mode : display.getSupportedModes()) {
                best = Math.max(best, mode.getRefreshRate());
            }
        }
        return best > 0 ? best : 60.0f;
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == SAVE_PROFILE_CARD) {
            final byte[] png = pendingSavedCard;
            final long ticket = pendingSavedCardTicket;
            pendingSavedCard = null;
            if (png == null) return;
            final Uri target = data != null ? data.getData() : null;
            if (result != RESULT_OK || target == null) { failCard(ticket, 11); return; }
            if (!"content".equals(target.getScheme())) { failCard(ticket, 10); return; }
            try {
                new Thread(() -> {
                    synchronized (shareCardLock) {
                        if (cardTicket != ticket || cardResult != 0) return;
                    }
                    // The user explicitly chose this document. No persistent permission,
                    // media permission, cache-file exposure, or automatic social posting.
                    try (OutputStream out = getContentResolver().openOutputStream(target, "w")) {
                        if (out == null) throw new java.io.IOException("No output stream");
                        out.write(png);
                    } catch (java.io.IOException | RuntimeException unavailable) {
                        failCard(ticket, 10);
                        return;
                    }
                    failCard(ticket, 9);
                }, "Meridian save profile image").start();
            } catch (RuntimeException unavailable) { failCard(ticket, 10); }
            return;
        }
        if (request == SAVE_EXPORT) {
            if (result == RESULT_OK && data != null && data.getData() != null) saveExport(data.getData());
            return;
        }
        if (request == PICK_IMPORT) {
            final String dest = pendingImportDest;
            final long maxBytes = pendingImportMaxBytes;
            if (dest == null) {
                return;
            }
            if (result != RESULT_OK || data == null || data.getData() == null) {
                new Thread(() -> {
                    try {
                        new File(getFilesDir(), dest + ".cancelled").createNewFile();
                    } catch (Exception e) {
                        Log.w("Meridian", "Could not mark import cancelled", e);
                    }
                }, "import-cancel").start();
                return;
            }
            copyUriToFiles(data.getData(), dest, maxBytes, true, null);
            return;
        }
        if (request != PICK_SKIN || result != RESULT_OK || data == null || data.getData() == null) {
            return;
        }
        Uri uri = data.getData();
        // Off the UI thread; written beside the target and renamed, so the launcher never reads
        // half a file.
        new Thread(() -> {
            File target = new File(getFilesDir(), "picked-skin.png");
            File part = new File(getFilesDir(), "picked-skin.png.part");
            try (InputStream in = getContentResolver().openInputStream(uri);
                 OutputStream out = new FileOutputStream(part)) {
                byte[] buffer = new byte[64 * 1024];
                int total = 0;
                for (int n; total <= MAX_SKIN && (n = in.read(buffer)) > 0; total += n) {
                    out.write(buffer, 0, Math.min(n, MAX_SKIN + 1 - total));
                }
            } catch (Exception e) {
                Log.w("Meridian", "Could not copy the chosen skin", e);
                part.delete();
                return;
            }
            if (!part.renameTo(target)) {
                part.delete();
            }
        }, "skin-copy").start();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (!hasFocus) focusGeneration.incrementAndGet();
        if (hasFocus) {
            applySystemBars();
        }
        // Android drops the capture with the focus, and the game still holds the mouse.
        // ponytail: a capture Android takes back while focused (a system shortcut) stays lost
        // until the next focus change; add Starling's onPointerCaptureLost if players hit it.
        if (hasFocus && pointerWanted) {
            getWindow().getDecorView().requestPointerCapture();
        }
    }
}
