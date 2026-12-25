package com.steelscontrol.sts;

import android.app.Activity;
import android.os.Bundle;

/** "Quit" on the notification. Shows nothing of its own; the locked phone asks for its lock first. During a job the app comes up and asks. */
public class Quit extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Stay.quit = true;
        if (Stay.job) {
            startActivity(Stay.open(this));
        }
        finish();
    }
}
