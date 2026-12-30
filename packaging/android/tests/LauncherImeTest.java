package io.github.u10yukine.meridian;

/** Run with javac -d <dir> LauncherIme.java LauncherImeTest.java, then java -cp <dir>
 *  io.github.u10yukine.meridian.LauncherImeTest. */
public final class LauncherImeTest {
    public static void main(String[] args) {
        check(LauncherIme.overlap(0, 1000, 600, 100), 400);
        check(LauncherIme.overlap(0, 600, 600, 100), 0); // Surface already resized.
        check(LauncherIme.overlap(20, 1000, 1000, 100), 0); // System bar only.
        check(LauncherIme.overlap(20, 1000, 620, 100), 400);
        check(LauncherIme.overlap(0, 600, 900, 100), 0);
    }

    private static void check(int actual, int expected) {
        if (actual != expected) throw new AssertionError(actual + " != " + expected);
    }
}
