// Adapted from Starling (https://github.com/starling-client/starling, 5432370d5736,
// `packaging/android/java/io/github/juanluci/starling/NativeMods.java`), written by Vasysik
// and the Starling contributors. Copyright (c) 2026 Ludovic Marie and the Horizon contributors,
// under the same MIT license as Horizon (LICENSE at the repository root).
// SPDX-License-Identifier: MIT
package io.github.u10yukine.meridian;

import android.content.Context;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.os.Build;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.HashSet;
import java.util.Set;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Crash-guarded loader for a locally or LAN-compiled `libmeridian.so` installed under
 * {@code files/native/<key>/} and selected by {@code files/native/current}. A build is tied to
 * the app {@code version} and APK install {@code stamp}; if startup fails {@value #TRIES} times
 * before the first game frame is presented, it is set aside with a notice so the APK's bundled library
 * launches safely.
 */
final class NativeMods {
    private NativeMods() {}

    static final String LIBRARY = "libmeridian.so";
    static final int TRIES = 2;

    private static final String APK = "apk";
    private static final String FOR = "for";
    private static final String TRIES_FILE = "tries";
    private static final String NOTICE_FILE = "notice";

    private static File nativeDir(Context context) {
        return new File(context.getFilesDir(), "native");
    }

    private static boolean validKey(String key) {
        if (key == null || key.isEmpty() || ".".equals(key) || "..".equals(key)) {
            return false;
        }
        for (int i = 0; i < key.length(); i++) {
            char c = key.charAt(i);
            boolean ok = (c >= 'a' && c <= 'z')
                    || (c >= 'A' && c <= 'Z')
                    || (c >= '0' && c <= '9')
                    || c == '.'
                    || c == '_'
                    || c == '-';
            if (!ok) {
                return false;
            }
        }
        return true;
    }

    /**
     * Returns the validated custom {@code libmeridian.so} for {@code version}, or {@code null} to
     * boot the APK's bundled library. Increments the crash-guard counter before loading.
     */
    static File choose(Context context, String version) {
        File dir = nativeDir(context);
        String key = read(new File(dir, "current"));
        if (!validKey(key)) {
            return null;
        }
        File buildDir = new File(dir, key);
        String buildProfile = read(new File(buildDir, "profile"));
        String launch = read(new File(context.getFilesDir(), "launch.json"));
        if (buildProfile == null || buildProfile.isEmpty() || launch == null) {
            return null;
        }
        try {
            JSONObject handoff = new JSONObject(launch);
            Object profile = handoff.opt("profile");
            Object session = handoff.opt("session");
            Object name = handoff.opt("name");
            Object vanillaOnly = handoff.opt("vanilla_only");
            // Named Vanilla is deliberately booted from the shipped APK, even if an
            // obsolete external build record happens to refer to its now-reused id.
            if (Boolean.TRUE.equals(vanillaOnly)
                    || (vanillaOnly != null && !(vanillaOnly instanceof Boolean))) {
                return null;
            }
            if (!(profile instanceof String) || !buildProfile.equals(profile)
                    || !buildProfile.matches("[a-z0-9-]{1,64}")
                    || !(session instanceof Boolean)
                    || (name != null && name != JSONObject.NULL
                        && (!(name instanceof String)
                            || !((String) name).matches("[A-Za-z0-9_]{1,16}")))) {
                return null;
            }
        } catch (JSONException e) {
            return null;
        }
        File library = new File(buildDir, LIBRARY);
        try {
            File canonicalDir = buildDir.getCanonicalFile();
            File canonicalRoot = dir.getCanonicalFile();
            File canonicalLib = library.getCanonicalFile();
            if (!canonicalRoot.equals(canonicalDir.getParentFile())
                    || !canonicalDir.equals(canonicalLib.getParentFile())) {
                return null;
            }
            if (!Files.isRegularFile(canonicalLib.toPath())) {
                return null;
            }
            library = canonicalLib;
        } catch (IOException e) {
            return null;
        }

        if (version == null || !version.equals(read(new File(buildDir, FOR)))) {
            return null;
        }
        String apkStamp = stamp(context);
        if (apkStamp == null || !apkStamp.equals(read(new File(buildDir, APK)))) {
            return null;
        }
        if (!profileAllowsBuild(context.getFilesDir(), buildDir, buildProfile)) {
            return null;
        }

        File triesFile = new File(buildDir, TRIES_FILE);
        int count = 0;
        String rawTries = read(triesFile);
        if (rawTries != null && !rawTries.isEmpty()) {
            try {
                count = Integer.parseInt(rawTries);
            } catch (NumberFormatException ignored) {
                count = TRIES;
            }
        }
        if (count >= TRIES) {
            setAside(dir, "The custom native-mod build closed twice during startup, so Meridian "
                    + "started without it.");
            return null;
        }
        write(triesFile, Integer.toString(count + 1));
        return library;
    }

    // Mixins are compiled into the library, so a disabled mod requires the bundled game.
    private static boolean profileAllowsBuild(File files, File buildDir, String profile) {
        File home = "vanilla".equals(profile) ? files : new File(new File(files, "profiles"), profile);
        Set<String> disabled = new HashSet<>();
        String settings = read(new File(home, "horizon-mods.txt"));
        if (settings != null) {
            for (String line : settings.split("\\r?\\n")) {
                int colon = line.indexOf(':');
                if (colon < 0 || !"false".equals(line.substring(colon + 1).trim())) {
                    continue;
                }
                String key = line.substring(0, colon).trim();
                if (key.startsWith("mod.")) {
                    disabled.add(key.substring(4));
                }
            }
        }
        String manifest = read(new File(buildDir, "manifest.json"));
        if (manifest == null) {
            return false;
        }
        try {
            JSONArray mods = new JSONObject(manifest).getJSONArray("mods");
            for (int i = 0; i < mods.length(); i++) {
                if (disabled.contains(mods.getJSONObject(i).getString("id"))) {
                    return false;
                }
            }
            return mods.length() > 0;
        } catch (JSONException e) {
            return false;
        }
    }

    /**
     * Fingerprint of this APK installation (lastUpdateTime and versionCode), written beside custom
     * builds so any APK update disables stale native libraries until rebuilt.
     */
    @SuppressWarnings("deprecation")
    static String stamp(Context context) {
        try {
            PackageInfo info = context.getPackageManager()
                    .getPackageInfo(context.getPackageName(), 0);
            long versionCode = Build.VERSION.SDK_INT >= 28
                    ? info.getLongVersionCode()
                    : info.versionCode;
            return Long.toString(info.lastUpdateTime) + ":" + Long.toString(versionCode);
        } catch (PackageManager.NameNotFoundException e) {
            return null;
        }
    }

    /** Disables the active custom build and records why it was skipped. */
    static void setAside(File dir, String reason) {
        File current = new File(dir, "current");
        String key = read(current);
        current.delete();
        if (validKey(key)) {
            File buildDir = new File(dir, key);
            new File(buildDir, TRIES_FILE).delete();
            if (reason != null && !reason.isEmpty()) {
                write(new File(buildDir, NOTICE_FILE), reason);
            }
        }
        if (reason != null && !reason.isEmpty()) {
            write(new File(dir, NOTICE_FILE), reason);
        }
    }

    /** Returns any recorded fallback notice for why a custom native build was disabled. */
    static String notice(Context context) {
        File dir = nativeDir(context);
        String topNotice = read(new File(dir, NOTICE_FILE));
        if (topNotice != null && !topNotice.isEmpty()) {
            return topNotice;
        }
        String key = read(new File(dir, "current"));
        if (validKey(key)) {
            String keyNotice = read(new File(new File(dir, key), NOTICE_FILE));
            if (keyNotice != null && !keyNotice.isEmpty()) {
                return keyNotice;
            }
        }
        return null;
    }

    private static String read(File file) {
        try {
            return new String(Files.readAllBytes(file.toPath()), StandardCharsets.UTF_8).trim();
        } catch (IOException e) {
            return null;
        }
    }

    private static void write(File file, String text) {
        try {
            File parent = file.getParentFile();
            if (parent != null) {
                parent.mkdirs();
            }
            Files.write(file.toPath(), text.getBytes(StandardCharsets.UTF_8));
        } catch (IOException ignored) {
            // Best effort: startup must continue even if storage is unavailable.
        }
    }
}
