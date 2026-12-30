package io.github.u10yukine.meridian;

/** Geometry for a legacy visible-frame keyboard measurement, in screen pixels. */
final class LauncherIme {
    private LauncherIme() {}

    static int overlap(int decorTop, int decorHeight, int visibleBottom, int threshold) {
        int covered = Math.max(0, decorTop + decorHeight - visibleBottom);
        return covered >= threshold ? Math.min(covered, decorHeight) : 0;
    }
}
