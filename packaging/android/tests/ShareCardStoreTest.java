// SPDX-License-Identifier: MIT
package io.github.u10yukine.meridian;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.Base64;
import java.util.Comparator;

/** Plain JVM exercises for the actual app store, no backend/account/device required. */
public final class ShareCardStoreTest {
    private static int checks;
    private static void check(boolean ok, String name) {
        if (!ok) throw new AssertionError(name);
        ++checks;
    }
    public static void main(String[] argv) throws Exception {
        File root = Files.createTempDirectory("meridian-share-card-test").toFile();
        try {
            byte[] png = Base64.getDecoder().decode(
                    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+iH5sAAAAASUVORK5CYII=");
            check(ShareCardStore.accepts(png), "1x1 PNG");
            check(!ShareCardStore.accepts(null) && !ShareCardStore.accepts(new byte[0]), "null/empty");
            byte[] bad = png.clone(); bad[0]=0;
            check(!ShareCardStore.accepts(bad), "wrong image format");
            bad=png.clone(); bad[18]=8; bad[19]=1;
            check(!ShareCardStore.accepts(bad), "oversize dimensions");
            bad=png.clone(); bad[19]=0;
            check(!ShareCardStore.accepts(bad), "zero width");
            check(!ShareCardStore.accepts(new byte[8 * 1024 * 1024 + 1]), "byte cap");
            try { ShareCardStore.save(root, bad); throw new AssertionError("unexpected save"); }
            catch (IOException expected) { check(root.list().length == 0, "invalid image creates no files"); }
            File first=ShareCardStore.save(root, png);
            check(Arrays.equals(png, Files.readAllBytes(first.toPath())), "same poster bytes");
            check(first.equals(ShareCardStore.resolve(root, first.getName())), "granted file resolves");
            check(ShareCardStore.resolve(root, "../"+first.getName()) == null, "scoped filename");
            check(ShareCardStore.resolve(root, "meridian-diagnostics-1.zip") == null, "no unrelated ZIP");
            check(!ShareCardStore.save(root,png).getName().equals(first.getName()), "noncolliding share URIs");
            check(first.setLastModified(System.currentTimeMillis() - ShareCardStore.TTL_MS - 1), "aging");
            check(ShareCardStore.resolve(root,first.getName()) == null, "expired grant cannot reopen bytes");
            for(int i=0;i<20;i++) ShareCardStore.save(root,png);
            check(!first.exists() && root.listFiles()[0].list().length<=12, "expiry and count bound");
            File copied = ShareCardStore.save(root, png, true);
            check(copied.equals(ShareCardStore.resolve(root, copied.getName(), true)), "clipboard PNG resolves");
            check(ShareCardStore.resolve(root, copied.getName()) == null, "cannot cross-read from share cache");
            check(Arrays.equals(png, Files.readAllBytes(copied.toPath())), "clipboard preserves selected bytes");
            for(int i=0;i<20;i++) ShareCardStore.save(root,png);
            check(copied.exists(), "normal shares do not evict clipboard content");
            check(ShareCardStore.resolve(root, "../"+copied.getName(), true) == null, "clipboard name constrained");
            check(copied.setLastModified(System.currentTimeMillis() - ShareCardStore.TTL_MS - 1), "age clipboard");
            check(ShareCardStore.resolve(root, copied.getName(), true) == null, "clipboard grant expires");
            for (int i=0;i<3;i++) ShareCardStore.save(root, png, true);
            check(copied.getParentFile().list().length <= 2, "independent clipboard cache is bounded");
            System.out.println(checks + " checks passed.");
        } finally {
            try (java.util.stream.Stream<java.nio.file.Path> f = Files.walk(root.toPath())) {
                f.sorted(Comparator.reverseOrder()).forEach(p -> {try {Files.delete(p);} catch(IOException e){throw new RuntimeException(e);}});
            }
        }
    }
}
