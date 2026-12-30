// SPDX-License-Identifier: MIT
package io.github.u10yukine.meridian;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.Arrays;
import java.util.Comparator;
import java.util.UUID;
import java.util.regex.Pattern;

/** Private cache of rendered share posters; no profile/account names in paths or URIs. */
final class ShareCardStore {
    static final int MAX_BYTES = 8 * 1024 * 1024;
    static final int MAX_DIM = 2048;
    static final long TTL_MS = 24L * 60 * 60 * 1000;
    private static final int MAX_FILES = 12;
    private static final long MAX_TOTAL = 32L * 1024 * 1024;
    private static final Pattern NAME = Pattern.compile("[a-f0-9]{32}\\.png");
    private static final byte[] HEADER = {(byte)137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82};

    private ShareCardStore() {}
    private static int number(byte[] b, int i) {
        return ((b[i] & 255) << 24) | ((b[i+1] & 255) << 16) | ((b[i+2] & 255) << 8) | (b[i+3] & 255);
    }
    static boolean accepts(byte[] png) {
        if (png == null || png.length < 45 || png.length > MAX_BYTES) return false;
        for (int i=0; i<HEADER.length; ++i) if (png[i] != HEADER[i]) return false;
        int w = number(png,16), h = number(png,20);
        return w > 0 && w <= MAX_DIM && h > 0 && h <= MAX_DIM;
    }
    private static File folder(File cache, boolean clipboard) throws IOException {
        File parent = cache.getCanonicalFile();
        File raw = new File(parent, clipboard ? "meridian-clipboard-cards" : "meridian-share-cards");
        if (!raw.equals(raw.getCanonicalFile())) throw new IOException("Invalid card cache");
        return raw;
    }
    private static boolean fresh(File f, long now) {
        return f.isFile() && f.lastModified() > now - TTL_MS && f.length() > 0 && f.length() <= MAX_BYTES;
    }
    static File resolve(File cache, String name) { return resolve(cache, name, false); }
    static synchronized File resolve(File cache, String name, boolean clipboard) {
        if (name == null || !NAME.matcher(name).matches()) return null;
        try {
            File f = new File(folder(cache, clipboard), name);
            return f.equals(f.getCanonicalFile()) && fresh(f, System.currentTimeMillis()) ? f : null;
        } catch (IOException | SecurityException e) { return null; }
    }
    static File save(File cache, byte[] png) throws IOException { return save(cache, png, false); }

    // Clipboard images have an independent bounded cache: repeated Share > More must not
    // evict the current clipboard while the user switches apps to paste it.
    static synchronized File save(File cache, byte[] png, boolean clipboard) throws IOException {
        if (!accepts(png)) throw new IOException("Unsupported poster");
        File dir = folder(cache, clipboard);
        if (!dir.isDirectory() && !dir.mkdir()) throw new IOException("Cannot create card cache");
        File[] prior = dir.listFiles((unused, name) -> NAME.matcher(name).matches());
        if (prior == null) throw new IOException("Cannot inspect card cache");
        Arrays.sort(prior, Comparator.comparingLong(File::lastModified));
        long now = System.currentTimeMillis(), bytes = 0;
        int count = 0;
        for (File f : prior) {
            if (!f.equals(f.getCanonicalFile()) || !fresh(f, now)) {
                if (!f.delete()) throw new IOException("Cannot prune card cache");
            } else { bytes += f.length(); count++; }
        }
        for (File f : prior) {
            // While replacing a copied image, preserve the last valid clip even if the
            // new clipboard request fails. Clipboard bytes never count against share quota.
            int maxFiles = clipboard ? 2 : MAX_FILES;
            long maxBytes = clipboard ? 2L * MAX_BYTES : MAX_TOTAL;
            if (count < maxFiles && bytes + png.length <= maxBytes) break;
            if (!f.exists()) continue;
            long size = f.length();
            if (!f.delete()) throw new IOException("Card cache full");
            bytes -= size; count--;
        }
        File f = new File(dir, UUID.randomUUID().toString().replace("-", "") + ".png");
        if (!f.createNewFile()) throw new IOException("Cannot create card");
        try (FileOutputStream out = new FileOutputStream(f)) {
            out.write(png);
        } catch (IOException e) { f.delete(); throw e; }
        return f;
    }
}
