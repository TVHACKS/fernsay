package app.fernsay;

import android.app.Activity;
import android.app.Instrumentation;
import android.os.Bundle;
import android.os.SystemClock;
import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.ShortBuffer;
import java.nio.file.Files;
import java.util.concurrent.CompletableFuture;

/** Times the installed setup on a 16 kHz mono recording in the app's shared folder: adb shell am instrument -w -e wav NAME [-e local 1] [-e talk 1] app.fernsay/.Timing
 * With `local` the server is left out. With `talk` it plays the recording at its real speed and works ahead, then compares that with working at the end. */
public final class Timing extends Instrumentation {
    private String wav;
    private boolean local, talk;

    @Override
    public void onCreate(Bundle args) {
        wav = args.getString("wav");
        talk = args.getString("talk") != null;
        local = talk || args.getString("local") != null;
        start();
    }

    @Override
    public void onStart() {
        StringBuilder out = new StringBuilder("\n");
        Pipeline p = new Pipeline(getTargetContext());
        p.keep = false;
        try {
            if (local) out.append(p.testHere()).append('\n');
            ByteBuffer b = ByteBuffer.wrap(Files.readAllBytes(new File(getTargetContext().getExternalFilesDir(null), wav).toPath())).order(ByteOrder.LITTLE_ENDIAN);
            ShortBuffer pcm = b.position(44).slice().order(ByteOrder.LITTLE_ENDIAN).asShortBuffer();
            float[] audio = new float[pcm.remaining()];
            for (int i = 0; i < audio.length; i++) audio[i] = pcm.get(i) / 32768f;
            long t = SystemClock.elapsedRealtime();
            p.loadSpeech();
            out.append("speech model loaded in ").append(SystemClock.elapsedRealtime() - t).append(" ms\n");
            for (int i = 0; talk && i < 2; i++) {
                CompletableFuture<Boolean> pc = CompletableFuture.completedFuture(p.findCleaner(true));
                Recorder rec = new Recorder(20, () -> { }, audio);
                if (i == 0) {
                    rec.start();
                    p.follow(rec, pc);
                }
                t = SystemClock.elapsedRealtime();
                String text = p.write(i == 0 ? rec.finish() : audio.clone(), pc, null);
                out.append(i == 0 ? "working ahead: " : "at the end: ").append(SystemClock.elapsedRealtime() - t).append(" ms after ").append(audio.length / Recorder.RATE)
                        .append(" s of talking (").append(p.last).append(")\n").append(text).append('\n');
            }
            for (int i = 0; !talk && i < 6; i++) {
                t = SystemClock.elapsedRealtime();
                boolean pc = p.findCleaner(local);
                out.append("while talking ").append(SystemClock.elapsedRealtime() - t).append(" ms | ");
                String text = p.write(audio.clone(), CompletableFuture.completedFuture(pc), null);
                out.append(p.last).append(" | ").append(text).append('\n');
            }
        } catch (IOException | InterruptedException | IllegalStateException e) {
            out.append(e);
        }
        p.stop();
        Bundle result = new Bundle();
        result.putString("timing", out.toString());
        finish(Activity.RESULT_OK, result);
    }
}
