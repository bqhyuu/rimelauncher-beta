package snowy.agent;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.management.GarbageCollectorMXBean;
import java.lang.management.ManagementFactory;
import java.lang.management.MemoryMXBean;
import java.lang.management.MemoryUsage;
import java.lang.management.OperatingSystemMXBean;
import java.lang.management.ThreadMXBean;
import java.lang.reflect.Method;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLongArray;

public final class TelemetryRuntime {
    private static final int RING_SIZE = 4096;
    private static final AtomicLongArray FRAME_DELTAS_NS = new AtomicLongArray(RING_SIZE);
    private static volatile int ringWriteIdx = 0;
    private static volatile long lastFrameNs = 0L;
    private static volatile long lastWindowHandle = 0L;
    private static volatile int glProbeAttempts = 0;
    private static volatile String glRenderer = "";
    private static final AtomicBoolean STARTED = new AtomicBoolean(false);

    private static volatile float lastFps = 0f;
    private static volatile float last1PctLow = 0f;
    private static volatile float last01PctLow = 0f;
    private static volatile int lastGcPauseMs = 0;
    private static volatile int lastHeapUsedMb = 0;
    private static volatile int lastHeapMaxMb = 0;
    private static volatile long lastGcSeq = 0L;
    private static volatile long lastAutoGcMs = 0L;

    private TelemetryRuntime() {}

    public static void initGcSeq(long seq) {
        if (seq > lastGcSeq) {
            lastGcSeq = seq;
        }
    }

    public static void startIfNeeded() {
        String base = SkinRuntime.getBridgeUrl();
        if (base == null || base.isEmpty()) {
            return;
        }
        if (!STARTED.compareAndSet(false, true)) {
            return;
        }
        Thread t = new Thread(TelemetryRuntime::heartbeatLoop, "RimeBridge-Heartbeat");
        t.setDaemon(true);
        t.setPriority(Thread.MIN_PRIORITY);
        t.start();
    }

    public static void onGlfwSwap(long windowHandle) {
        try {
            lastWindowHandle = windowHandle;
            onFrameBoundary();
        } catch (Throwable ignored) {
        }
    }

    public static void onFrameBoundary() {
        try {
            long now = System.nanoTime();
            long prev = lastFrameNs;
            lastFrameNs = now;
            if (prev != 0L) {
                long dt = now - prev;
                if (dt > 0L && dt < 10_000_000_000L) {
                    int idx = ringWriteIdx;
                    FRAME_DELTAS_NS.set(idx & (RING_SIZE - 1), dt);
                    ringWriteIdx = idx + 1;
                }
            }
            if (glRenderer.isEmpty() && glProbeAttempts < 5) {
                glProbeAttempts++;
                probeGlRenderer();
            }
            if (SkinRuntime.isInGameUiEnabled()) {
                InGameUiRuntime.onFrameTick(lastWindowHandle);
            }
        } catch (Throwable ignored) {
        }
    }

    public static String formatF3Line() {
        String syncState = SkinRuntime.isSkinSyncEnabled() ? "ON" : "OFF";
        return String.format(
                Locale.ROOT,
                "[RimeLauncher] 1%% Low: %.0f fps | 0.1%% Low: %.0f fps | GC: %d ms/s | Skin Sync: %s",
                last1PctLow,
                last01PctLow,
                lastGcPauseMs,
                syncState);
    }

    public static String formatQuickStatusBody() {
        return String.format(
                Locale.ROOT,
                "FPS %.0f (1%% Low %.0f) · RAM %d/%d MB · GC %d ms/s",
                lastFps,
                last1PctLow,
                lastHeapUsedMb,
                lastHeapMaxMb,
                lastGcPauseMs);
    }

    private static void probeGlRenderer() {
        try {
            ClassLoader cl = Thread.currentThread().getContextClassLoader();
            Class<?> gl11;
            try {
                gl11 =
                        cl != null
                                ? Class.forName("org.lwjgl.opengl.GL11", false, cl)
                                : Class.forName("org.lwjgl.opengl.GL11", false, ClassLoader.getSystemClassLoader());
            } catch (Throwable t) {
                gl11 = Class.forName("org.lwjgl.opengl.GL11", false, ClassLoader.getSystemClassLoader());
            }
            Method getStr = gl11.getMethod("glGetString", int.class);
            Object r = getStr.invoke(null, 0x1F01); // GL_RENDERER
            if (r instanceof String) {
                String s = ((String) r).trim();
                if (!s.isEmpty() && s.length() <= 160) {
                    glRenderer = s;
                }
            }
        } catch (Throwable ignored) {
        }
    }

    private static void heartbeatLoop() {
        MemoryMXBean memBean = ManagementFactory.getMemoryMXBean();
        ThreadMXBean threadBean = ManagementFactory.getThreadMXBean();
        OperatingSystemMXBean osBean = ManagementFactory.getOperatingSystemMXBean();
        Method cpuLoadMethod = findProcessCpuMethod(osBean);

        int lastRingSnapshot = ringWriteIdx;
        long prevGcCount = 0L;
        long prevGcTime = 0L;
        long prevHeapBytes = 0L;
        long prevTickNs = System.nanoTime();
        boolean firstGc = true;

        while (true) {
            int intervalMs = SkinRuntime.getIntervalMs();
            if (intervalMs < 500) {
                intervalMs = 500;
            } else if (intervalMs > 2000) {
                intervalMs = 2000;
            }
            try {
                Thread.sleep(intervalMs);
            } catch (InterruptedException ignored) {
                return;
            }

            try {
                long nowNs = System.nanoTime();
                double elapsedSec = Math.max(0.1, (nowNs - prevTickNs) / 1_000_000_000.0);
                prevTickNs = nowNs;

                int curIdx = ringWriteIdx;
                int count = curIdx - lastRingSnapshot;
                if (count < 0) {
                    count = 0;
                }
                if (count > RING_SIZE) {
                    count = RING_SIZE;
                }
                lastRingSnapshot = curIdx;

                float fps = 0f;
                float fps1 = 0f;
                float fps01 = 0f;
                float avgMs = 0f;
                float maxMs = 0f;
                int stutters = 0;

                if (count > 0) {
                    long[] rawSnap = new long[count];
                    int valid = 0;
                    long sumNs = 0L;
                    int start = curIdx - count;
                    for (int i = 0; i < count; i++) {
                        int slotIdx = start + i;
                        long d = FRAME_DELTAS_NS.get(slotIdx & (RING_SIZE - 1));
                        // Skip slots overwritten concurrently by render thread at extreme FPS
                        if ((ringWriteIdx - slotIdx) > RING_SIZE) {
                            continue;
                        }
                        // Exclude >1.5s loading-screen or Alt-Tab pauses from gameplay percentiles
                        if (d <= 0L || d > 1_500_000_000L) {
                            continue;
                        }
                        rawSnap[valid++] = d;
                        sumNs += d;
                        if (d > 33_333_333L) {
                            stutters++;
                        }
                    }
                    if (valid > 0) {
                        Arrays.sort(rawSnap, 0, valid);
                        double avgNs = (double) sumNs / valid;
                        avgMs = (float) (avgNs / 1_000_000.0);
                        maxMs = (float) (rawSnap[valid - 1] / 1_000_000.0);
                        float rawFps = avgNs > 0 ? (float) (1_000_000_000.0 / avgNs) : 0f;
                        // Light EMA smoothing keeps displayed FPS steady without hiding real drops
                        fps = lastFps > 0f ? (0.70f * rawFps + 0.30f * lastFps) : rawFps;

                        // Mean of slowest 1% and 0.1% frames (MSI Afterburner / PresentMon method)
                        int top1Count = Math.max(1, (int) Math.ceil(valid * 0.01));
                        long top1Sum = 0L;
                        for (int i = valid - top1Count; i < valid; i++) {
                            top1Sum += rawSnap[i];
                        }
                        double avg1Ns = (double) top1Sum / top1Count;
                        fps1 = avg1Ns > 0 ? (float) (1_000_000_000.0 / avg1Ns) : fps;

                        int top01Count = Math.max(1, (int) Math.ceil(valid * 0.001));
                        long top01Sum = 0L;
                        for (int i = valid - top01Count; i < valid; i++) {
                            top01Sum += rawSnap[i];
                        }
                        double avg01Ns = (double) top01Sum / top01Count;
                        fps01 = avg01Ns > 0 ? (float) (1_000_000_000.0 / avg01Ns) : fps1;
                    }
                }

                MemoryUsage heap = memBean.getHeapMemoryUsage();
                MemoryUsage nonHeap = memBean.getNonHeapMemoryUsage();
                long usedBytes = Math.max(0L, heap.getUsed());
                int heapUsedMb = (int) (usedBytes / (1024L * 1024L));
                int heapCommittedMb = (int) (Math.max(0L, heap.getCommitted()) / (1024L * 1024L));
                int heapMaxMb = (int) (Math.max(0L, heap.getMax()) / (1024L * 1024L));
                int nonHeapMb = (int) (Math.max(0L, nonHeap.getUsed()) / (1024L * 1024L));

                float allocRate = 0f;
                if (prevHeapBytes > 0L && usedBytes > prevHeapBytes) {
                    allocRate = (float) (((usedBytes - prevHeapBytes) / (1024.0 * 1024.0)) / elapsedSec);
                }
                prevHeapBytes = usedBytes;

                long gcCountTotal = 0L;
                long gcTimeTotal = 0L;
                String gcName = "";
                List<GarbageCollectorMXBean> gcs = ManagementFactory.getGarbageCollectorMXBeans();
                for (GarbageCollectorMXBean gc : gcs) {
                    long c = gc.getCollectionCount();
                    long tm = gc.getCollectionTime();
                    if (c > 0) {
                        gcCountTotal += c;
                    }
                    if (tm > 0) {
                        gcTimeTotal += tm;
                    }
                    if (gcName.isEmpty() && gc.getName() != null) {
                        gcName = gc.getName();
                    }
                }
                int gcCountDelta = firstGc ? 0 : (int) Math.max(0L, gcCountTotal - prevGcCount);
                int gcTimeDelta = firstGc ? 0 : (int) Math.max(0L, gcTimeTotal - prevGcTime);
                prevGcCount = gcCountTotal;
                prevGcTime = gcTimeTotal;
                firstGc = false;

                float cpuPct = 0f;
                if (cpuLoadMethod != null) {
                    try {
                        Object v = cpuLoadMethod.invoke(osBean);
                        if (v instanceof Number) {
                            double d = ((Number) v).doubleValue();
                            if (d >= 0.0 && d <= 1.0) {
                                cpuPct = (float) (d * 100.0);
                            }
                        }
                    } catch (Throwable ignored) {
                    }
                }
                int liveThreads = threadBean.getThreadCount();

                lastFps = finiteOrZero(fps);
                last1PctLow = finiteOrZero(fps1);
                last01PctLow = finiteOrZero(fps01);
                lastGcPauseMs = (int) Math.round(gcTimeDelta / elapsedSec);
                lastHeapUsedMb = heapUsedMb;
                lastHeapMaxMb = heapMaxMb;

                if (SkinRuntime.isAutoGcEnabled() && heapMaxMb >= 512) {
                    long nowMs = System.currentTimeMillis();
                    if ((nowMs - lastAutoGcMs) >= 90_000L) {
                        double usagePct = (heapUsedMb * 100.0) / heapMaxMb;
                        boolean idleOrMenu = fps <= 35f || allocRate < 8.0f;
                        if ((usagePct >= 78.0 && idleOrMenu) || usagePct >= 90.0) {
                            lastAutoGcMs = nowMs;
                            System.gc();
                        }
                    }
                }

                String payload;
                if (SkinRuntime.isTelemetryEnabled()) {
                    payload =
                            String.format(
                                    Locale.ROOT,
                                    "{\"ts_ms\":%d,\"fps\":%.2f,\"fps_1pct_low\":%.2f,\"fps_01pct_low\":%.2f,"
                                            + "\"avg_frame_ms\":%.2f,\"max_spike_ms\":%.2f,\"stutters_33ms\":%d,"
                                            + "\"heap_used_mb\":%d,\"heap_committed_mb\":%d,\"heap_max_mb\":%d,"
                                            + "\"non_heap_mb\":%d,\"alloc_rate_mbs\":%.2f,\"gc_name\":\"%s\","
                                            + "\"gc_count_delta\":%d,\"gc_pause_ms_delta\":%d,\"jvm_cpu_pct\":%.1f,"
                                            + "\"live_threads\":%d,\"gl_renderer\":\"%s\",\"scene\":\"\"}",
                                    System.currentTimeMillis(),
                                    finiteOrZero(fps),
                                    finiteOrZero(fps1),
                                    finiteOrZero(fps01),
                                    finiteOrZero(avgMs),
                                    finiteOrZero(maxMs),
                                    stutters,
                                    heapUsedMb,
                                    heapCommittedMb,
                                    heapMaxMb,
                                    nonHeapMb,
                                    finiteOrZero(allocRate),
                                    escapeJson(gcName),
                                    gcCountDelta,
                                    gcTimeDelta,
                                    finiteOrZero(cpuPct),
                                    liveThreads,
                                    escapeJson(glRenderer));
                } else {
                    payload = "{\"ts_ms\":" + System.currentTimeMillis() + "}";
                }

                String reply = postJson(SkinRuntime.getBridgeUrl() + "/telemetry", payload);
                if (reply != null && !reply.isEmpty()) {
                    applyControlReply(reply);
                }
            } catch (Throwable ignored) {
            }
        }
    }

    private static void applyControlReply(String json) {
        long skinGen = SkinRuntime.extractJsonLong(json, "skinGen", -1L);
        if (skinGen > SkinRuntime.getSkinGen()) {
            SkinRuntime.reloadFromBridge(skinGen);
        }
        long gcSeq = SkinRuntime.extractJsonLong(json, "gcSeq", -1L);
        if (gcSeq > lastGcSeq) {
            lastGcSeq = gcSeq;
            lastAutoGcMs = System.currentTimeMillis();
            System.gc();
        }
        Boolean autoGc = SkinRuntime.extractJsonBool(json, "autoGcEnabled");
        if (autoGc != null) {
            SkinRuntime.setAutoGcEnabled(autoGc.booleanValue());
        }
        Boolean tel = SkinRuntime.extractJsonBool(json, "telemetryEnabled");
        if (tel != null) {
            SkinRuntime.setTelemetryEnabled(tel.booleanValue());
        }
        Boolean ui = SkinRuntime.extractJsonBool(json, "inGameUiEnabled");
        if (ui != null) {
            SkinRuntime.setInGameUiEnabled(ui.booleanValue());
        }
        long iv = SkinRuntime.extractJsonLong(json, "intervalMs", -1L);
        if (iv >= 500 && iv <= 2000) {
            SkinRuntime.setIntervalMs((int) iv);
        }
        int noticesColon = SkinRuntime.findJsonKeyColon(json, "notices", 0);
        if (noticesColon >= 0 && SkinRuntime.isInGameUiEnabled()) {
            int arrStart = json.indexOf('[', noticesColon);
            int arrEnd = arrStart >= 0 ? SkinRuntime.findArrayEnd(json, arrStart) : -1;
            if (arrStart >= 0 && arrEnd > arrStart) {
                int pos = arrStart + 1;
                while (pos < arrEnd) {
                    int oStart = json.indexOf('{', pos);
                    if (oStart < 0 || oStart >= arrEnd) {
                        break;
                    }
                    int oEnd = SkinRuntime.findObjectEnd(json, oStart, arrEnd);
                    if (oEnd < 0) {
                        break;
                    }
                    String obj = json.substring(oStart, oEnd + 1);
                    String title = SkinRuntime.extractJsonString(obj, "title", 0);
                    String body = SkinRuntime.extractJsonString(obj, "body", 0);
                    if (title != null && body != null && !body.isEmpty()) {
                        InGameUiRuntime.enqueueToast(title, body);
                    }
                    pos = oEnd + 1;
                }
            }
        }
    }

    private static float finiteOrZero(float v) {
        return Float.isFinite(v) ? v : 0f;
    }

    private static Method findProcessCpuMethod(OperatingSystemMXBean osBean) {
        try {
            Class<?> sunOs = Class.forName("com.sun.management.OperatingSystemMXBean");
            if (sunOs.isInstance(osBean)) {
                return sunOs.getMethod("getProcessCpuLoad");
            }
        } catch (Throwable ignored) {
        }
        return null;
    }

    private static String postJson(String urlStr, String body) {
        HttpURLConnection conn = null;
        try {
            URL url = new URL(urlStr);
            conn = (HttpURLConnection) url.openConnection();
            conn.setInstanceFollowRedirects(false);
            conn.setConnectTimeout(800);
            conn.setReadTimeout(1200);
            conn.setRequestMethod("POST");
            conn.setDoOutput(true);
            byte[] bytes = body.getBytes(StandardCharsets.UTF_8);
            conn.setRequestProperty("Content-Type", "application/json");
            String sec = SkinRuntime.getSecret();
            if (sec != null && !sec.isEmpty()) {
                conn.setRequestProperty("X-Snowy-Secret", sec);
            }
            conn.setFixedLengthStreamingMode(bytes.length);
            try (OutputStream out = conn.getOutputStream()) {
                out.write(bytes);
            }
            if (conn.getResponseCode() != 200) {
                InputStream err = conn.getErrorStream();
                if (err != null) {
                    try {
                        err.close();
                    } catch (Throwable ignored) {
                    }
                }
                return null;
            }
            ByteArrayOutputStream resp = new ByteArrayOutputStream();
            try (InputStream in = conn.getInputStream()) {
                byte[] buf = new byte[1024];
                int n;
                while ((n = in.read(buf)) != -1) {
                    resp.write(buf, 0, n);
                    if (resp.size() > 32768) {
                        break;
                    }
                }
            }
            return new String(resp.toByteArray(), StandardCharsets.UTF_8);
        } catch (Throwable ignored) {
            return null;
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    private static String escapeJson(String s) {
        if (s == null) {
            return "";
        }
        StringBuilder sb = new StringBuilder(s.length());
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '"' || c == '\\') {
                sb.append('\\').append(c);
            } else if (c >= 32) {
                sb.append(c);
            }
        }
        return sb.toString();
    }
}
