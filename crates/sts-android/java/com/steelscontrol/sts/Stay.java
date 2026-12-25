package com.steelscontrol.sts;

import android.Manifest;
import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.graphics.drawable.Icon;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;

/**
 * Keeps the app awake while it is connected to a machine: Android stops an app that is not on the screen unless one of its services
 * shows a notification. Only that is here; what the notification says and what quitting means is decided in Rust
 * (sts_core::android), which calls the static methods. Swiping the app off the list of recent apps takes only its page away: this goes on
 * until the connection ends, and the notification opens a new page for it.
 */
public class Stay extends Service {
    private static final int ID = 1;
    private static final String CHANNEL = "machine";

    private static Notification shown;
    private static Stay running;
    private static boolean askedToShow;
    /** The user has not said yes to notifications yet: Android drops what is shown until then. */
    private static boolean hidden;
    /** Quitting is asked about in the app first. */
    static volatile boolean job;
    static volatile boolean quit;

    private PowerManager.WakeLock awake;

    /** Shows the notification or changes it. percent: how much of the job is done, below 0 without one. */
    static synchronized void show(Context app, String title, String text, int percent, boolean job, String quitText, String channelName) {
        Stay.job = job;
        NotificationManager manager = app.getSystemService(NotificationManager.class);
        // Quiet: it is there to be looked at
        manager.createNotificationChannel(new NotificationChannel(CHANNEL, channelName, NotificationManager.IMPORTANCE_LOW));
        PendingIntent open = PendingIntent.getActivity(app, 0, open(app), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        PendingIntent quit = PendingIntent.getActivity(app, 1, new Intent(app, Quit.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder b = new Notification.Builder(app, CHANNEL)
            .setSmallIcon(app.getResources().getIdentifier("ic_stat_torch", "drawable", app.getPackageName()))
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setCategory(percent < 0 ? Notification.CATEGORY_SERVICE : Notification.CATEGORY_PROGRESS)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(new Notification.Action.Builder((Icon) null, quitText, quit).build());
        // A live notification (Android 16), which also stays in the status bar and on the lock screen: written by name, this is built for
        // Android 14. Older phones ignore it
        b.getExtras().putBoolean("android.requestPromotedOngoing", true);
        if (percent >= 0) {
            b.setProgress(100, percent, false);
            b.getExtras().putString("android.shortCriticalText", percent + "%");
        }
        if (Build.VERSION.SDK_INT >= 31) {
            b.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        }
        shown = b.build();
        if (running != null) {
            manager.notify(ID, shown);
            return;
        }
        try {
            // Refused while the app is not on the screen; then it is tried again when it is
            app.startForegroundService(new Intent(app, Stay.class));
        } catch (IllegalStateException e) {
            android.util.Log.w("sts", "no service: " + e);
        }
        hidden = !allowed(app);
        if (hidden && !askedToShow && app instanceof Activity) {
            Activity page = (Activity) app;
            askedToShow = true;
            page.runOnUiThread(() -> page.requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 0));
        }
    }

    /** Whether the phone shows this app's notification live, for the log: 1 yes, 0 no, -1 it knows no live ones (before Android 16). */
    static int live(Context app) {
        try {
            NotificationManager manager = app.getSystemService(NotificationManager.class);
            return (boolean) NotificationManager.class.getMethod("canPostPromotedNotifications").invoke(manager) ? 1 : 0;
        } catch (ReflectiveOperationException e) {
            return -1;
        }
    }

    static synchronized void hide(Context app) {
        shown = null;
        job = false;
        if (running != null) {
            running.end();
        }
    }

    private static boolean allowed(Context c) {
        return Build.VERSION.SDK_INT < 33 || c.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED;
    }

    /** Called a few times a second. */
    static synchronized boolean quitPressed(Context app) {
        if (hidden && running != null && allowed(app)) {
            hidden = false;
            app.getSystemService(NotificationManager.class).notify(ID, shown);
        }
        boolean was = quit;
        quit = false;
        return was;
    }

    static void quit(Activity app) {
        app.runOnUiThread(app::finishAndRemoveTask);
    }

    /** The app as its icon opens it: the page that is there comes back. */
    static Intent open(Context c) {
        return c.getPackageManager().getLaunchIntentForPackage(c.getPackageName());
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        synchronized (Stay.class) {
            // Android ends the app if a service that was started this way shows nothing, even if it is not needed any more
            Notification n = shown != null ? shown : new Notification.Builder(this, CHANNEL).setSmallIcon(android.R.drawable.stat_notify_sync).build();
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE);
            } else {
                startForeground(ID, n);
            }
            if (shown == null) {
                end();
                return START_NOT_STICKY;
            }
            running = this;
            if (awake == null) {
                // With the screen off the processor sleeps; the machine takes a device that is silent for three seconds for gone
                awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "sts:machine");
                awake.acquire();
            }
        }
        // Android does not start it again by itself: the connection is gone with the process
        return START_NOT_STICKY;
    }

    private void end() {
        running = null;
        stopForeground(STOP_FOREGROUND_REMOVE);
        stopSelf();
    }

    @Override
    public void onDestroy() {
        synchronized (Stay.class) {
            if (running == this) {
                running = null;
            }
            if (awake != null) {
                awake.release();
                awake = null;
            }
        }
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
