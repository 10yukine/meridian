// SPDX-License-Identifier: MIT
package io.github.u10yukine.meridian;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;

/** Non-exported. The system mediates per-URI recipient or clipboard read grants. */
public final class ProfileCardProvider extends ContentProvider {
    static Uri uri(Context context, File card) {
        return uri(context, card, false);
    }
    static Uri uri(Context context, File card, boolean clipboard) {
        Uri.Builder builder = new Uri.Builder().scheme("content").authority(context.getPackageName()+".profilecards");
        if (clipboard) builder.appendPath("clipboard");
        return builder.appendPath(card.getName()).build();
    }
    private File resolve(Uri uri) {
        Context ctx = getContext();
        if (ctx == null || uri == null || !"content".equals(uri.getScheme())
                || !(ctx.getPackageName()+".profilecards").equals(uri.getAuthority())
                || uri.getQuery() != null || uri.getFragment() != null) return null;
        java.util.List<String> seg = uri.getPathSegments();
        boolean clipboard = seg.size() == 2 && "clipboard".equals(seg.get(0));
        if (!clipboard && seg.size() != 1) return null;
        return ShareCardStore.resolve(ctx.getCacheDir(), uri.getLastPathSegment(), clipboard);
    }
    @Override public boolean onCreate() { return true; }
    @Override public String getType(Uri uri) { return resolve(uri) == null ? null : "image/png"; }
    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        File f = resolve(uri);
        if (f == null || !"r".equals(mode)) throw new FileNotFoundException("Poster unavailable");
        return ParcelFileDescriptor.open(f, ParcelFileDescriptor.MODE_READ_ONLY);
    }
    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] args, String order) {
        File f = resolve(uri);
        if (f == null) return null;
        String[] columns = projection == null ? new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE} : projection;
        Object[] row = new Object[columns.length];
        for (int i=0; i<columns.length; i++) {
            if (OpenableColumns.DISPLAY_NAME.equals(columns[i])) row[i] = "Meridian profile.png";
            else if (OpenableColumns.SIZE.equals(columns[i])) row[i] = f.length();
        }
        MatrixCursor cursor = new MatrixCursor(columns, 1);
        cursor.addRow(row);
        return cursor;
    }
    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException("read only"); }
    @Override public int delete(Uri uri, String s, String[] a) { throw new UnsupportedOperationException("read only"); }
    @Override public int update(Uri uri, ContentValues v, String s, String[] a) { throw new UnsupportedOperationException("read only"); }
}
