package TARGET_PACKAGE_NAME;

import android.app.Service;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.graphics.drawable.Icon;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.util.Log;

public final class RadioService extends Service {
    private static final String CHANNEL = "darkfi_radio";
    private static final String STOP = "darkfi.radio.STOP";
    private static final int NOTIFICATION_ID = 101;

    private final Handler handler =
        new Handler(Looper.getMainLooper());

    private AudioManager audioManager;
    private AudioFocusRequest focusRequest;

    private int session;
    private boolean receiverRegistered;
    private boolean closing;

    private static final String MUTE = "darkfi.radio.MUTE";
    private static final String UNMUTE = "darkfi.radio.UNMUTE";

    private MediaSession mediaSession;

    private String station = "DarkFi Community Radio";
    private String title = "CONNECTING";
    private String artist = "";
    private String playback = "CONNECTING";
    private String previousMetadata;

    private boolean muted;

    private final BroadcastReceiver noisyReceiver =
        new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent) {
                if (AudioManager.ACTION_AUDIO_BECOMING_NOISY.equals(
                        intent.getAction())) {
                    finishRadio("audio route disconnected");
                }
            }
        };

    private final AudioManager.OnAudioFocusChangeListener focusListener =
        new AudioManager.OnAudioFocusChangeListener() {
            @Override
            public void onAudioFocusChange(int change) {
                if (closing || session == 0) {
                    return;
                }

                Log.i("darkfi-radio", "Audio focus changed: " + change);

                switch (change) {
                    case AudioManager.AUDIOFOCUS_GAIN:
                        MainActivity.radioCommand(session, 3);
                        break;

                    case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                        MainActivity.radioCommand(session, 4);
                        break;

                    case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK:
                        MainActivity.radioCommand(session, 5);
                        break;

                    case AudioManager.AUDIOFOCUS_LOSS:
                        finishRadio("permanent audio focus loss");
                        break;

                    default:
                        break;
                }
            }
        };

    private final Runnable monitor = new Runnable() {
        @Override
        public void run() {
            if (closing || session == 0) {
                return;
            }

            if (!MainActivity.radioCommand(session, 0)) {
                finishRadio("native playback inactive");
                return;
            }

            refreshMetadata();

            handler.postDelayed(this, 1000);
        }
    };

    @Override
    public void onCreate() {
        super.onCreate();

        audioManager = getSystemService(AudioManager.class);

        NotificationChannel channel = new NotificationChannel(
            CHANNEL,
            "Community Radio",
            NotificationManager.IMPORTANCE_LOW
        );

        channel.setDescription("Native radio playback");
        channel.setSound(null, null);
        channel.enableVibration(false);

        NotificationManager manager =
            getSystemService(NotificationManager.class);

        manager.createNotificationChannel(channel);

        mediaSession = new MediaSession(this, "DarkFiCommunityRadio");

        mediaSession.setCallback(new MediaSession.Callback() {
            @Override
            public void onPlay() {
                setMuted(false);
            }

            @Override
            public void onPause() {
                setMuted(true);
            }

            @Override
            public void onStop() {
                finishRadio("media session stop");
            }

            @Override
            public void onCustomAction(
                String action,
                android.os.Bundle extras
            ) {
                if (STOP.equals(action)) {
                    finishRadio("media session custom stop");
                }
            }
        }, handler);
    }

    private void setMuted(boolean value) {
        if (closing || session == 0) {
            return;
        }

        if (MainActivity.radioCommand(session, value ? 6 : 7)) {
            muted = value;
            previousMetadata = null;
            refreshMetadata();
        }
    }

    private void refreshMetadata() {
        if (closing || session == 0 || mediaSession == null) {
            return;
        }

        String value = MainActivity.radioMetadata(session);

        if (value == null || value.isEmpty() ||
            value.equals(previousMetadata)) {
            return;
        }

        String[] fields = value.split("\\t", -1);

        if (fields.length != 5) {
            return;
        }

        station = fields[0];
        title = fields[1];
        artist = fields[2];
        playback = fields[3];
        muted = "1".equals(fields[4]);

        MediaMetadata metadata = new MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
            .putString(MediaMetadata.METADATA_KEY_ALBUM, station)
            .putString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE, title)
            .putString(
                MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE,
                artist.isEmpty() ? station : artist
            )
            .putString(
                MediaMetadata.METADATA_KEY_DISPLAY_DESCRIPTION,
                station
            )
            .build();

        mediaSession.setMetadata(metadata);

        int state;

        if ("PLAYING".equals(playback)) {
            state = muted
                ? PlaybackState.STATE_PAUSED
                : PlaybackState.STATE_PLAYING;
        } else if ("CONNECTING".equals(playback) ||
                    "RECONNECTING".equals(playback)) {
            state = PlaybackState.STATE_BUFFERING;
        } else {
            state = PlaybackState.STATE_STOPPED;
        }

        long controls =
            PlaybackState.ACTION_PLAY |
            PlaybackState.ACTION_PAUSE |
            PlaybackState.ACTION_PLAY_PAUSE |
            PlaybackState.ACTION_STOP;

        PlaybackState mediaState = new PlaybackState.Builder()
            .setActions(controls)
            .setState(
                state,
                PlaybackState.PLAYBACK_POSITION_UNKNOWN,
                state == PlaybackState.STATE_PLAYING ? 1.0f : 0.0f
            )
            .addCustomAction(
                STOP,
                "Stop",
                android.R.drawable.ic_menu_close_clear_cancel
            )
            .build();

        mediaSession.setPlaybackState(mediaState);

        NotificationManager manager =
            getSystemService(NotificationManager.class);

        manager.notify(NOTIFICATION_ID, playbackNotification());

        previousMetadata = value;
    }

    private PendingIntent controlIntent(String action) {
        Intent intent = new Intent(this, RadioService.class);

        intent.setAction(action);
        intent.putExtra("session", session);

        return PendingIntent.getService(
            this,
            session,
            intent,
            PendingIntent.FLAG_IMMUTABLE
        );
    }

    private Notification playbackNotification() {
        PendingIntent stopAction = controlIntent(STOP);

        PendingIntent audioAction = controlIntent(muted ? UNMUTE : MUTE);

        Icon audioIcon = Icon.createWithResource(
            this,
            muted
                ? android.R.drawable.ic_media_play
                : android.R.drawable.ic_media_pause
        );

        Icon stopIcon = Icon.createWithResource(
            this,
            android.R.drawable.ic_menu_close_clear_cancel
        );

        Notification.MediaStyle style = new Notification.MediaStyle()
            .setMediaSession(mediaSession.getSessionToken())
            .setShowActionsInCompactView(0, 1);

        Notification.Builder builder =
            new Notification.Builder(this, CHANNEL)
                .setContentTitle(title)
                .setContentText(
                    artist.isEmpty() ? station : artist
                )
                .setSubText(station)
                .setSmallIcon(android.R.drawable.ic_media_play)
                .setCategory(Notification.CATEGORY_TRANSPORT)
                .setStyle(style)
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setShowWhen(false)
                .addAction(
                    new Notification.Action.Builder(
                        audioIcon,
                        muted ? "Listen" : "Mute",
                        audioAction
                    ).build()
                )
                .addAction(
                    new Notification.Action.Builder(
                        stopIcon,
                        "Stop",
                        stopAction
                    ).build()
                );

        Intent launch = getPackageManager()
            .getLaunchIntentForPackage(getPackageName());

        if (launch != null) {
            PendingIntent open = PendingIntent.getActivity(
                this,
                102,
                launch,
                PendingIntent.FLAG_UPDATE_CURRENT |
                PendingIntent.FLAG_IMMUTABLE
            );

            builder.setContentIntent(open);
        }

        return builder.build();
    }

    private boolean acquireFocus() {
        AudioAttributes attributes =
            new AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build();

        focusRequest = new AudioFocusRequest.Builder(
            AudioManager.AUDIOFOCUS_GAIN
        )
            .setAudioAttributes(attributes)
            .setAcceptsDelayedFocusGain(false)
            .setOnAudioFocusChangeListener(focusListener, handler)
            .build();

        return audioManager.requestAudioFocus(focusRequest) ==
            AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null) {
            stopSelf(startId);
            return START_NOT_STICKY;
        }

        int requested = intent.getIntExtra("session", 0);

        String action = intent.getAction();

        if (MUTE.equals(action) || UNMUTE.equals(action)) {
            if (requested == session && session != 0) {
                setMuted(MUTE.equals(action));
            } else if (session == 0) {
                stopSelf(startId);
            }

            return START_NOT_STICKY;
        }

        if (STOP.equals(action)) {
            if (requested == session && session != 0) {
                finishRadio("notification stop");
            } else if (session == 0) {
                stopSelf(startId);
            }

            return START_NOT_STICKY;
        }

        if (requested <= 0) {
            stopSelf(startId);
            return START_NOT_STICKY;
        }

        handler.removeCallbacks(monitor);

        if (focusRequest != null) {
            audioManager.abandonAudioFocusRequest(focusRequest);
            focusRequest = null;
        }

        session = requested;
        closing = false;

        station = "DarkFi Community Radio";
        title = "CONNECTING";
        artist = "";
        playback = "CONNECTING";
        muted = false;
        previousMetadata = null;

        try {
            Notification notification = playbackNotification();

            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
                );
            } else {
                startForeground(NOTIFICATION_ID, notification);
            }

            if (!acquireFocus()) {
                Log.w("darkfi-radio", "Audio focus denied");
                finishRadio("audio focus denied");
                return START_NOT_STICKY;
            }

            if (!receiverRegistered) {
                IntentFilter filter = new IntentFilter(
                    AudioManager.ACTION_AUDIO_BECOMING_NOISY
                );

                if (Build.VERSION.SDK_INT >= 33) {
                    registerReceiver(
                        noisyReceiver,
                        filter,
                        Context.RECEIVER_NOT_EXPORTED
                    );
                } else {
                    registerReceiver(noisyReceiver, filter);
                }

                receiverRegistered = true;
            }

            if (!MainActivity.radioCommand(session, 1)) {
                finishRadio("native startup rejected");
                return START_NOT_STICKY;
            }

            mediaSession.setActive(true);

            refreshMetadata();

            handler.postDelayed(monitor, 1000);

            Log.i("darkfi-radio", "Playback service active");
        } catch (RuntimeException error) {
            Log.e("darkfi-radio", "Playback service failed", error);
            finishRadio("service startup failed");
        }

        return START_NOT_STICKY;
    }

    private void finishRadio(String reason) {
        if (closing) {
            return;
        }

        Log.i("darkfi-radio", "Ending playback: " + reason);
        closing = true;

        handler.removeCallbacks(monitor);

        if (mediaSession != null) {
            mediaSession.setActive(false);
        }

        if (session != 0) {
            MainActivity.radioCommand(session, 2);
            session = 0;
        }

        if (focusRequest != null) {
            audioManager.abandonAudioFocusRequest(focusRequest);
            focusRequest = null;
        }

        if (receiverRegistered) {
            unregisterReceiver(noisyReceiver);
            receiverRegistered = false;
        }

        stopForeground(STOP_FOREGROUND_REMOVE);
        stopSelf();
    }

    @Override
    public void onDestroy() {
        finishRadio("service destroyed");

        if (mediaSession != null) {
            mediaSession.release();
            mediaSession = null;
        }

        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
