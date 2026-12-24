package app.fernsay;

import android.annotation.SuppressLint;
import android.media.AudioFormat;
import android.media.AudioRecord;
import android.media.MediaRecorder;
import android.os.SystemClock;
import java.util.Arrays;

/** Records 16 kHz mono into memory until stopped. */
final class Recorder extends Thread {
    static final int RATE = 16000;
    private final int most;
    private final Runnable full;
    private final float[] played; // for Timing: heard instead of the microphone
    private float[] samples = new float[30 * RATE];
    private int size;
    private volatile boolean on = true;
    private boolean failed;
    volatile float level;

    /** `full` runs when the recording is `minutes` long and stops by itself. */
    Recorder(int minutes, Runnable full) {
        this(minutes, full, null);
    }

    Recorder(int minutes, Runnable full, float[] played) {
        most = minutes * 60 * RATE;
        this.full = full;
        this.played = played;
    }

    /** Hears `played` at its real speed. */
    private void play() {
        long began = SystemClock.elapsedRealtime();
        while (on && size < played.length) {
            synchronized (this) {
                size = (int) Math.min(played.length, (SystemClock.elapsedRealtime() - began) * RATE / 1000);
                samples = Arrays.copyOf(played, played.length);
            }
            SystemClock.sleep(20);
        }
        on = false;
    }

    /** The middle of the last pause after `from`, or -1. See Ahead. */
    synchronized int pause(int from) {
        return samples == null ? -1 : Ahead.pause(samples, from, size);
    }

    synchronized float[] part(int from, int to) {
        return Arrays.copyOfRange(samples, from, to);
    }

    synchronized int size() {
        return size;
    }

    boolean on() {
        return on;
    }

    @SuppressLint("MissingPermission")
    @Override
    public void run() {
        if (played != null) {
            play();
            return;
        }
        int min = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT);
        AudioRecord mic = null;
        try {
            mic = new AudioRecord(MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, Math.max(min, RATE));
            mic.startRecording();
            short[] part = new short[RATE / 50];
            while (on && size < most) {
                int n = mic.read(part, 0, part.length);
                if (n <= 0) {
                    failed = size == 0;
                    break;
                }
                float loud = 0;
                synchronized (this) {
                    if (size + n > samples.length) samples = Arrays.copyOf(samples, samples.length * 2);
                    for (int i = 0; i < n; i++) {
                        float s = part[i] / 32768f;
                        samples[size++] = s;
                        loud = Math.max(loud, Math.abs(s));
                    }
                }
                level = loud;
            }
            if (on && size >= most) full.run();
        } catch (IllegalArgumentException | IllegalStateException | SecurityException e) {
            failed = true;
        } finally {
            if (mic != null) mic.release();
        }
    }

    void halt() {
        on = false;
    }

    /** The recording, or null when the microphone did not work. */
    float[] finish() throws InterruptedException {
        halt();
        join();
        synchronized (this) {
            float[] out = failed ? null : Arrays.copyOf(samples, size);
            samples = null;
            return out;
        }
    }
}
