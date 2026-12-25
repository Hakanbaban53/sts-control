package com.steelscontrol.sts;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.Signature;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Build;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Set;

/**
 * Hands a downloaded version of this app to Android's own installer, which asks the user. The file was checked in Rust before
 * (sts_core::updater). The installer is another app and cannot read our files: it gets this one through the class as a provider, and only
 * for as long as it needs it.
 */
public class Update extends ContentProvider {
    private static File folder(Context c) {
        return new File(c.getFilesDir(), "update");
    }

    /** Empty if the installer opened; "signature" if Android would refuse the file because another key signed it; otherwise what went wrong. */
    static String install(Context app, String name) {
        try {
            PackageManager pm = app.getPackageManager();
            PackageInfo file = pm.getPackageArchiveInfo(new File(folder(app), name).getPath(), flags());
            if (file == null || !app.getPackageName().equals(file.packageName)) {
                return "not this app";
            }
            // Android would only say "app not installed". Where the signers of a file cannot be read, it decides alone
            if (!signers(file).isEmpty() && !signers(file).equals(signers(pm.getPackageInfo(app.getPackageName(), flags())))) {
                return "signature";
            }
            Uri uri = Uri.parse("content://" + app.getPackageName() + ".update/" + name);
            app.startActivity(new Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, "application/vnd.android.package-archive")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK));
            return "";
        } catch (Exception e) {
            return e.toString();
        }
    }

    // Some phones with Android 9 to 13 read the signers of a file only for the old flag
    @SuppressWarnings("deprecation")
    private static int flags() {
        return Build.VERSION.SDK_INT >= 28 ? PackageManager.GET_SIGNING_CERTIFICATES | PackageManager.GET_SIGNATURES : PackageManager.GET_SIGNATURES;
    }

    @SuppressWarnings("deprecation")
    private static Set<Signature> signers(PackageInfo p) {
        Signature[] all = Build.VERSION.SDK_INT >= 28 && p.signingInfo != null ? p.signingInfo.getApkContentsSigners() : p.signatures;
        return all == null ? new HashSet<>() : new HashSet<>(Arrays.asList(all));
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    /** The last part of the address is a name; it leads nowhere else than to our folder. */
    private File file(Uri uri) {
        return new File(folder(getContext()), new File(String.valueOf(uri.getLastPathSegment())).getName());
    }

    @Override
    public Cursor query(Uri uri, String[] columns, String where, String[] args, String order) {
        MatrixCursor c = new MatrixCursor(new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE});
        c.addRow(new Object[] {file(uri).getName(), file(uri).length()});
        return c;
    }

    @Override
    public String getType(Uri uri) {
        return "application/vnd.android.package-archive";
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri uri, String where, String[] args) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri uri, ContentValues values, String where, String[] args) {
        throw new UnsupportedOperationException();
    }
}
