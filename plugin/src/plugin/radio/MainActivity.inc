public static native boolean radioCommand(int session, int command);

public static native String radioMetadata(int session);

public int startRadioPlayback(int session) {
    try {
        Intent intent = new Intent();

        intent.setClassName(
            getApplicationContext(),
            getPackageName() + ".RadioService"
        );

        intent.putExtra("session", session);

        getApplicationContext().startForegroundService(intent);

        return 1;
    } catch (RuntimeException error) {
        Log.e("darkfi-radio", "Cannot start playback service", error);
        return 0;
    }
}
