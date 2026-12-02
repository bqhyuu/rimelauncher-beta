package snowy.agent;

import java.io.ByteArrayOutputStream;
import java.io.FileInputStream;
import java.io.InputStream;
import java.lang.ref.WeakReference;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.EnumMap;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Supplier;

public final class SkinRuntime {
    private static final String LAZY_PREFIX = "snowy-lazy:";
    private static final long REMOTE_POS_TTL_MS = 600_000L;
    private static final long REMOTE_NEG_TTL_MS = 180_000L;

    private static volatile String secret = "";
    private static volatile String propMarker = "";
    private static volatile String bridgeUrl = "";
    private static volatile long skinGen = 1L;
    private static volatile boolean skinEnabled = true;
    private static volatile boolean skinSyncEnabled = true;
    private static volatile boolean hotReloadEnabled = true;
    private static volatile boolean hdSkinEnabled = true;
    private static volatile boolean autoGcEnabled = true;
    private static volatile boolean telemetryEnabled = true;
    private static volatile boolean inGameUiEnabled = true;
    private static volatile int intervalMs = 1000;
    private static volatile String lang = "en-US";

    private static volatile Map<String, Entry> byName = Collections.emptyMap();
    private static volatile Map<UUID, Entry> byUuid = Collections.emptyMap();
    private static final ConcurrentHashMap<String, RemoteCacheSlot> remoteCache =
            new ConcurrentHashMap<>();
    private static volatile WeakReference<Object> lastSkinManager = new WeakReference<>(null);

    private static final class Entry {
        final String name;
        final UUID uuid;
        final String skinUrl;
        final String model;
        final String capeUrl;
        final String packedB64;

        volatile Object cachedProperty;
        volatile Object cachedProfileTextures;
        volatile Map<?, ?> cachedLegacyMap;

        Entry(String name, UUID uuid, String skinUrl, String model, String capeUrl, String packedB64) {
            this.name = name;
            this.uuid = uuid;
            this.skinUrl = skinUrl;
            this.model = model;
            this.capeUrl = capeUrl;
            this.packedB64 = packedB64;
        }
    }

    private static final class RemoteCacheSlot {
        final long atMs;
        final Entry entry;

        RemoteCacheSlot(long atMs, Entry entry) {
            this.atMs = atMs;
            this.entry = entry;
        }
    }

    private SkinRuntime() {}

    public static void init(String sessionFilePath) {
        if (sessionFilePath == null || sessionFilePath.trim().isEmpty()) {
            return;
        }
        try {
            String json = readUtf8(sessionFilePath.trim());
            parseSessionJson(json);
            TelemetryRuntime.startIfNeeded();
        } catch (Throwable t) {
            System.err.println("[RimeBridge] Failed to read session config: " + t.getMessage());
        }
    }

    public static String getBridgeUrl() {
        return bridgeUrl;
    }

    public static long getSkinGen() {
        return skinGen;
    }

    public static boolean isSkinEnabled() {
        return skinEnabled;
    }

    public static boolean isSkinSyncEnabled() {
        return skinSyncEnabled;
    }

    public static boolean isHotReloadEnabled() {
        return hotReloadEnabled;
    }

    public static boolean isHdSkinEnabled() {
        return hdSkinEnabled;
    }

    public static boolean isAutoGcEnabled() {
        return autoGcEnabled;
    }

    public static void setAutoGcEnabled(boolean v) {
        autoGcEnabled = v;
    }

    public static boolean isTelemetryEnabled() {
        return telemetryEnabled;
    }

    public static void setTelemetryEnabled(boolean v) {
        telemetryEnabled = v;
    }

    public static boolean isInGameUiEnabled() {
        return inGameUiEnabled;
    }

    public static void setInGameUiEnabled(boolean v) {
        inGameUiEnabled = v;
    }

    public static int getIntervalMs() {
        return intervalMs;
    }

    public static void setIntervalMs(int ms) {
        intervalMs = ms;
    }

    public static String getLang() {
        return lang;
    }

    public static String getSecret() {
        return secret;
    }

    public static void reloadFromBridge(long targetGen) {
        String base = bridgeUrl;
        if (base == null || base.isEmpty()) {
            skinGen = targetGen;
            return;
        }
        try {
            String json = httpGetUtf8(base + "/session", 1200);
            if (json != null && !json.isEmpty()) {
                parseEntriesOnly(json);
                remoteCache.clear();
                invalidateCapturedSkinManager();
                skinGen = targetGen;
            }
        } catch (Throwable ignored) {
            // Do not advance skinGen on transient failure so next heartbeat retries.
        }
    }

    private static void invalidateCapturedSkinManager() {
        Object sm = lastSkinManager.get();
        if (sm == null) {
            return;
        }
        try {
            for (Field f : sm.getClass().getDeclaredFields()) {
                f.setAccessible(true);
                Object val = f.get(sm);
                if (val == null) {
                    continue;
                }
                String tn = val.getClass().getName();
                if (tn.contains("Cache") || tn.contains("LocalCache")) {
                    try {
                        Method inv = val.getClass().getMethod("invalidateAll");
                        inv.invoke(val);
                    } catch (Throwable ignored) {
                    }
                }
            }
        } catch (Throwable ignored) {
        }
    }

    public static Supplier<?> wrapSkinLookup(
            Object skinManager,
            Supplier<?> initial,
            Object profile,
            boolean requireSecure,
            String origMethodName) {
        if (skinManager != null) {
            lastSkinManager = new WeakReference<>(skinManager);
        }
        if (!hotReloadEnabled || skinManager == null || initial == null || profile == null) {
            return initial;
        }
        return new HotReloadableSupplier(skinManager, initial, profile, requireSecure, origMethodName);
    }

    private static final class HotReloadableSupplier implements Supplier<Object> {
        private final WeakReference<Object> smRef;
        private final Object profile;
        private final boolean requireSecure;
        private final String origMethodName;
        private volatile Supplier<?> delegate;
        private volatile long seenGen;

        HotReloadableSupplier(
                Object skinManager,
                Supplier<?> initial,
                Object profile,
                boolean requireSecure,
                String origMethodName) {
            this.smRef = new WeakReference<>(skinManager);
            this.profile = profile;
            this.requireSecure = requireSecure;
            this.origMethodName = origMethodName;
            this.delegate = initial;
            this.seenGen = SkinRuntime.skinGen;
        }

        @Override
        public Object get() {
            long cur = SkinRuntime.skinGen;
            if (cur != seenGen) {
                seenGen = cur;
                Object sm = smRef.get();
                if (sm != null) {
                    try {
                        Class<?> gpCls =
                                Class.forName(
                                        "com.mojang.authlib.GameProfile",
                                        false,
                                        profile.getClass().getClassLoader());
                        Method m = null;
                        for (Class<?> c = sm.getClass(); c != null && m == null; c = c.getSuperclass()) {
                            try {
                                m = c.getDeclaredMethod(origMethodName, gpCls, boolean.class);
                            } catch (NoSuchMethodException ignored) {
                            }
                        }
                        if (m != null) {
                            m.setAccessible(true);
                            Object fresh = m.invoke(sm, profile, Boolean.valueOf(requireSecure));
                            if (fresh instanceof Supplier) {
                                delegate = (Supplier<?>) fresh;
                            }
                        }
                    } catch (Throwable ignored) {
                    }
                }
            }
            return delegate.get();
        }
    }

    public static Object allowHdNativeImage(Object nativeImage) {
        if (!hdSkinEnabled || nativeImage == null) {
            return null;
        }
        try {
            Method gw = nativeImage.getClass().getMethod("getWidth");
            Method gh = nativeImage.getClass().getMethod("getHeight");
            int w = ((Number) gw.invoke(nativeImage)).intValue();
            int h = ((Number) gh.invoke(nativeImage)).intValue();
            if (w == h && w > 64 && w <= 1024 && (w & (w - 1)) == 0) {
                return nativeImage;
            }
        } catch (Throwable ignored) {
        }
        return null;
    }

    public static Object hookGetPackedTextures(Object origProp, Object profile) {
        if (!skinEnabled || profile == null) {
            return origProp;
        }
        Entry e = findLocalEntry(profile);
        if (e != null && e.packedB64 != null && !e.packedB64.isEmpty()) {
            try {
                Object prop = e.cachedProperty;
                if (prop == null) {
                    prop = createProperty(profile.getClass().getClassLoader(), e.packedB64);
                    e.cachedProperty = prop;
                }
                return prop != null ? prop : origProp;
            } catch (Throwable t) {
                return origProp;
            }
        }
        // Preserve Mojang signed textures on online-mode servers.
        if (origProp != null) {
            return origProp;
        }
        // Offline server remote player: return a 0-I/O lazy token resolved asynchronously in unpackTextures.
        if (skinSyncEnabled && bridgeUrl != null && !bridgeUrl.isEmpty() && !propMarker.isEmpty()) {
            try {
                String name = callStringMethod(profile, "name", "getName");
                if (isValidPlayerName(name)) {
                    return createProperty(
                            profile.getClass().getClassLoader(),
                            LAZY_PREFIX + name + ":" + skinGen);
                }
            } catch (Throwable ignored) {
            }
        }
        return origProp;
    }

    public static Object tryUnpackLocal(Object prop) {
        if (!skinEnabled || prop == null || propMarker.isEmpty()) {
            return null;
        }
        try {
            String sig = callStringMethod(prop, "signature", "getSignature");
            if (!propMarker.equals(sig)) {
                return null;
            }
            String value = callStringMethod(prop, "value", "getValue");
            if (value == null) {
                return null;
            }
            if (value.startsWith(LAZY_PREFIX)) {
                String rest = value.substring(LAZY_PREFIX.length());
                int sep = rest.indexOf(':');
                String playerName = sep >= 0 ? rest.substring(0, sep) : rest;
                Entry remote = resolveRemoteEntry(playerName);
                ClassLoader cl = prop.getClass().getClassLoader();
                if (remote != null) {
                    Object cached = remote.cachedProfileTextures;
                    if (cached == null) {
                        cached = buildProfileTextures(cl, remote);
                        remote.cachedProfileTextures = cached;
                    }
                    return cached;
                }
                return getEmptyProfileTextures(cl);
            }
            for (Entry e : byName.values()) {
                if (value.equals(e.packedB64)) {
                    Object cached = e.cachedProfileTextures;
                    if (cached == null) {
                        cached = buildProfileTextures(prop.getClass().getClassLoader(), e);
                        e.cachedProfileTextures = cached;
                    }
                    return cached;
                }
            }
            return null;
        } catch (Throwable t) {
            return null;
        }
    }

    public static Map<?, ?> tryGetLegacyTextures(Object profile) {
        if (!skinEnabled || profile == null) {
            return null;
        }
        Entry e = findLocalEntry(profile);
        if (e == null && skinSyncEnabled) {
            try {
                String name = callStringMethod(profile, "name", "getName");
                if (isValidPlayerName(name)) {
                    e = resolveRemoteEntry(name);
                }
            } catch (Throwable ignored) {
            }
        }
        if (e == null) {
            return null;
        }
        try {
            Map<?, ?> cached = e.cachedLegacyMap;
            if (cached == null) {
                cached = buildLegacyTextureMap(profile.getClass().getClassLoader(), e);
                e.cachedLegacyMap = cached;
            }
            return cached;
        } catch (Throwable t) {
            return null;
        }
    }

    public static Object tryFetchLocalProfile(UUID uuid, String returnInternal) {
        if (!skinEnabled || uuid == null) {
            return null;
        }
        Entry e = byUuid.get(uuid);
        if (e == null) {
            return null;
        }
        try {
            ClassLoader cl = Thread.currentThread().getContextClassLoader();
            if (cl == null) {
                cl = ClassLoader.getSystemClassLoader();
            }
            Class<?> resCls = Class.forName(returnInternal.replace('/', '.'), false, cl);
            Class<?> gpCls = Class.forName("com.mojang.authlib.GameProfile", false, cl);
            Object gp = buildGameProfile(cl, gpCls, e);
            for (Constructor<?> c : resCls.getConstructors()) {
                Class<?>[] pt = c.getParameterTypes();
                if (pt.length == 1 && pt[0].isAssignableFrom(gpCls)) {
                    return c.newInstance(gp);
                }
                if (pt.length == 2 && pt[0].isAssignableFrom(gpCls) && Set.class.isAssignableFrom(pt[1])) {
                    return c.newInstance(gp, Collections.emptySet());
                }
            }
            return null;
        } catch (Throwable t) {
            return null;
        }
    }

    public static Object tryFillLocalProfile(Object profile) {
        if (!skinEnabled || profile == null) {
            return null;
        }
        Entry e = findLocalEntry(profile);
        if (e == null) {
            return null;
        }
        try {
            ClassLoader cl = profile.getClass().getClassLoader();
            Object prop = e.cachedProperty;
            if (prop == null) {
                prop = createProperty(cl, e.packedB64);
                e.cachedProperty = prop;
            }
            Method getProps = findMethod(profile.getClass(), "properties", "getProperties");
            Object propMap = getProps.invoke(profile);
            Method removeAll = propMap.getClass().getMethod("removeAll", Object.class);
            removeAll.invoke(propMap, "textures");
            Method put = propMap.getClass().getMethod("put", Object.class, Object.class);
            put.invoke(propMap, "textures", prop);
            return profile;
        } catch (Throwable t) {
            return null;
        }
    }

    static boolean isValidPlayerName(String s) {
        if (s == null || s.isEmpty() || s.length() > 16) {
            return false;
        }
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            boolean ok =
                    (c >= 'a' && c <= 'z')
                            || (c >= 'A' && c <= 'Z')
                            || (c >= '0' && c <= '9')
                            || c == '_';
            if (!ok) {
                return false;
            }
        }
        return true;
    }

    static boolean isSafeBridgeUrl(String u) {
        if (u == null || !u.startsWith("http://127.0.0.1:") || u.length() > 256) {
            return false;
        }
        for (int i = 0; i < u.length(); i++) {
            char c = u.charAt(i);
            if (c == '@' || c <= 0x20 || c == 0x7F) {
                return false;
            }
        }
        return true;
    }

    private static boolean isTrustedTextureUrl(String u) {
        if (u == null || u.isEmpty()) {
            return false;
        }
        String base = bridgeUrl;
        return base != null && !base.isEmpty() && u.startsWith(base + "/texture/");
    }

    private static Entry resolveRemoteEntry(String playerName) {
        if (!isValidPlayerName(playerName) || bridgeUrl == null || bridgeUrl.isEmpty()) {
            return null;
        }
        String key = playerName.toLowerCase(Locale.ROOT);
        Entry local = byName.get(key);
        if (local != null) {
            return local;
        }
        long now = System.currentTimeMillis();
        RemoteCacheSlot slot = remoteCache.get(key);
        if (slot != null) {
            long ttl = slot.entry != null ? REMOTE_POS_TTL_MS : REMOTE_NEG_TTL_MS;
            if (now - slot.atMs < ttl) {
                return slot.entry;
            }
        }
        String json = httpGetUtf8(bridgeUrl + "/resolve/" + playerName, 4500);
        Entry parsed = null;
        if (json != null && Boolean.TRUE.equals(extractJsonBool(json, "found"))) {
            String name = extractJsonString(json, "name", 0);
            String uuidStr = extractJsonString(json, "uuid", 0);
            String skinUrl = extractJsonString(json, "skinUrl", 0);
            String model = extractJsonString(json, "model", 0);
            String capeUrl = extractJsonString(json, "capeUrl", 0);
            String packedB64 = extractJsonString(json, "packedB64", 0);
            if (name != null && !name.isEmpty()) {
                UUID uid = null;
                if (uuidStr != null && !uuidStr.isEmpty()) {
                    try {
                        uid = UUID.fromString(uuidStr);
                    } catch (IllegalArgumentException ignored) {
                    }
                }
                parsed =
                        new Entry(
                                name,
                                uid,
                                skinUrl,
                                model != null ? model : "classic",
                                capeUrl,
                                packedB64 != null ? packedB64 : "");
            }
        }
        if (remoteCache.size() > 256) {
            remoteCache.clear();
        }
        remoteCache.put(key, new RemoteCacheSlot(now, parsed));
        return parsed;
    }

    private static Object getEmptyProfileTextures(ClassLoader cl) throws Exception {
        Class<?> bundleCls =
                Class.forName("com.mojang.authlib.minecraft.MinecraftProfileTextures", false, cl);
        Field emptyField = bundleCls.getField("EMPTY");
        return emptyField.get(null);
    }

    private static Entry findLocalEntry(Object profile) {
        try {
            String name = callStringMethod(profile, "name", "getName");
            if (name != null) {
                Entry e = byName.get(name.toLowerCase(Locale.ROOT));
                if (e != null) {
                    return e;
                }
            }
            Object idObj = invokeNoArg(profile, "id", "getId");
            if (idObj instanceof UUID) {
                return byUuid.get((UUID) idObj);
            }
        } catch (Throwable ignored) {
        }
        return null;
    }

    private static Object createProperty(ClassLoader cl, String b64) throws Exception {
        Class<?> propCls = Class.forName("com.mojang.authlib.properties.Property", false, cl);
        Constructor<?> ctor = propCls.getConstructor(String.class, String.class, String.class);
        return ctor.newInstance("textures", b64, propMarker);
    }

    private static Object buildGameProfile(ClassLoader cl, Class<?> gpCls, Entry e) throws Exception {
        Object prop = e.cachedProperty;
        if (prop == null) {
            prop = createProperty(cl, e.packedB64);
            e.cachedProperty = prop;
        }
        // Authlib 7+ / 10+ (Minecraft 1.21.9+ & 26.x): GameProfile is a record with immutable PropertyMap.
        try {
            Class<?> pmCls = Class.forName("com.mojang.authlib.properties.PropertyMap", false, cl);
            Constructor<?> threeArg = gpCls.getConstructor(UUID.class, String.class, pmCls);
            Class<?> immMultiCls = Class.forName("com.google.common.collect.ImmutableMultimap", false, cl);
            Method ofMethod = immMultiCls.getMethod("of", Object.class, Object.class);
            Object immMap = ofMethod.invoke(null, "textures", prop);
            Class<?> multiCls = Class.forName("com.google.common.collect.Multimap", false, cl);
            Constructor<?> pmCtor = pmCls.getConstructor(multiCls);
            Object pm = pmCtor.newInstance(immMap);
            return threeArg.newInstance(e.uuid, e.name, pm);
        } catch (Throwable ignored) {
            // Fall back to mutable 2-arg GameProfile(UUID, String) for authlib 1.x - 6.x.
        }
        Constructor<?> twoArg = gpCls.getConstructor(UUID.class, String.class);
        Object gp = twoArg.newInstance(e.uuid, e.name);
        Method getProps = findMethod(gpCls, "properties", "getProperties");
        Object propMap = getProps.invoke(gp);
        Method put = propMap.getClass().getMethod("put", Object.class, Object.class);
        put.invoke(propMap, "textures", prop);
        return gp;
    }

    private static Object buildProfileTextures(ClassLoader cl, Entry e) throws Exception {
        Class<?> texCls =
                Class.forName("com.mojang.authlib.minecraft.MinecraftProfileTexture", false, cl);
        Class<?> bundleCls =
                Class.forName("com.mojang.authlib.minecraft.MinecraftProfileTextures", false, cl);
        Class<?> sigStateCls = Class.forName("com.mojang.authlib.SignatureState", false, cl);

        Constructor<?> texCtor = texCls.getConstructor(String.class, Map.class);
        Object skinTex = null;
        if (isTrustedTextureUrl(e.skinUrl)) {
            Map<String, String> meta =
                    "slim".equals(e.model)
                            ? Collections.singletonMap("model", "slim")
                            : null;
            skinTex = texCtor.newInstance(e.skinUrl, meta);
        }
        Object capeTex = null;
        if (isTrustedTextureUrl(e.capeUrl)) {
            capeTex = texCtor.newInstance(e.capeUrl, null);
        }
        @SuppressWarnings("unchecked")
        Object signed = Enum.valueOf((Class<Enum>) sigStateCls, "SIGNED");
        Constructor<?> bundleCtor =
                bundleCls.getConstructor(texCls, texCls, texCls, sigStateCls);
        return bundleCtor.newInstance(skinTex, capeTex, capeTex, signed);
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static Map<?, ?> buildLegacyTextureMap(ClassLoader cl, Entry e) throws Exception {
        Class<?> texCls =
                Class.forName("com.mojang.authlib.minecraft.MinecraftProfileTexture", false, cl);
        Class<? extends Enum> typeCls =
                (Class<? extends Enum>)
                        Class.forName(
                                "com.mojang.authlib.minecraft.MinecraftProfileTexture$Type",
                                false,
                                cl);
        Constructor<?> texCtor = texCls.getConstructor(String.class, Map.class);
        EnumMap map = new EnumMap(typeCls);
        if (isTrustedTextureUrl(e.skinUrl)) {
            Map<String, String> meta =
                    "slim".equals(e.model)
                            ? Collections.singletonMap("model", "slim")
                            : null;
            map.put(Enum.valueOf(typeCls, "SKIN"), texCtor.newInstance(e.skinUrl, meta));
        }
        if (isTrustedTextureUrl(e.capeUrl)) {
            Object capeTex = texCtor.newInstance(e.capeUrl, null);
            map.put(Enum.valueOf(typeCls, "CAPE"), capeTex);
            try {
                map.put(Enum.valueOf(typeCls, "ELYTRA"), capeTex);
            } catch (IllegalArgumentException ignored) {
                // 1.8.9 authlib only has SKIN and CAPE
            }
        }
        return Collections.unmodifiableMap(map);
    }

    private static String callStringMethod(Object obj, String primary, String fallback)
            throws Exception {
        Object v = invokeNoArg(obj, primary, fallback);
        return v != null ? v.toString() : null;
    }

    private static Object invokeNoArg(Object obj, String primary, String fallback)
            throws Exception {
        Method m = findMethod(obj.getClass(), primary, fallback);
        return m.invoke(obj);
    }

    private static Method findMethod(Class<?> cls, String primary, String fallback)
            throws NoSuchMethodException {
        try {
            return cls.getMethod(primary);
        } catch (NoSuchMethodException e) {
            return cls.getMethod(fallback);
        }
    }

    private static String httpGetUtf8(String urlStr, int readTimeoutMs) {
        HttpURLConnection conn = null;
        try {
            URL url = new URL(urlStr);
            conn = (HttpURLConnection) url.openConnection();
            conn.setInstanceFollowRedirects(false);
            conn.setConnectTimeout(1000);
            conn.setReadTimeout(readTimeoutMs);
            conn.setRequestMethod("GET");
            String sec = secret;
            if (sec != null && !sec.isEmpty()) {
                conn.setRequestProperty("X-Snowy-Secret", sec);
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
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            try (InputStream in = conn.getInputStream()) {
                byte[] buf = new byte[2048];
                int n;
                while ((n = in.read(buf)) != -1) {
                    out.write(buf, 0, n);
                    if (out.size() > 65536) {
                        break;
                    }
                }
            }
            return new String(out.toByteArray(), StandardCharsets.UTF_8);
        } catch (Throwable ignored) {
            return null;
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    private static String readUtf8(String path) throws Exception {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        try (InputStream in = new FileInputStream(path)) {
            byte[] buf = new byte[4096];
            int n;
            while ((n = in.read(buf)) != -1) {
                if (out.size() + n > 262_144) {
                    throw new IllegalStateException("Session file too large");
                }
                out.write(buf, 0, n);
            }
        }
        return new String(out.toByteArray(), StandardCharsets.UTF_8);
    }

    private static void parseSessionJson(String json) {
        String sec = extractJsonString(json, "secret", 0);
        secret = sec != null ? sec : "";
        String pm = extractJsonString(json, "propMarker", 0);
        propMarker = (pm != null && !pm.isEmpty()) ? pm : secret;
        String bUrl = extractJsonString(json, "bridgeUrl", 0);
        bridgeUrl = isSafeBridgeUrl(bUrl) ? bUrl : "";
        long gen = extractJsonLong(json, "skinGen", 1L);
        if (gen > 0) {
            skinGen = gen;
        }
        long initGc = extractJsonLong(json, "gcSeq", 0L);
        if (initGc > 0) {
            TelemetryRuntime.initGcSeq(initGc);
        }
        Boolean b;
        if ((b = extractJsonBool(json, "skinEnabled")) != null) skinEnabled = b.booleanValue();
        if ((b = extractJsonBool(json, "skinSyncEnabled")) != null) skinSyncEnabled = b.booleanValue();
        if ((b = extractJsonBool(json, "hotReloadEnabled")) != null) hotReloadEnabled = b.booleanValue();
        if ((b = extractJsonBool(json, "hdSkinEnabled")) != null) hdSkinEnabled = b.booleanValue();
        if ((b = extractJsonBool(json, "autoGcEnabled")) != null) autoGcEnabled = b.booleanValue();
        if ((b = extractJsonBool(json, "telemetryEnabled")) != null) telemetryEnabled = b.booleanValue();
        if ((b = extractJsonBool(json, "inGameUiEnabled")) != null) inGameUiEnabled = b.booleanValue();
        long iv = extractJsonLong(json, "intervalMs", 1000L);
        if (iv >= 500 && iv <= 2000) {
            intervalMs = (int) iv;
        }
        String lg = extractJsonString(json, "lang", 0);
        if (lg != null && !lg.isEmpty()) {
            lang = lg;
        }
        parseEntriesOnly(json);
    }

    private static void parseEntriesOnly(String json) {
        Map<String, Entry> nameMap = new HashMap<>();
        Map<UUID, Entry> uuidMap = new HashMap<>();

        int arrKey = findJsonKeyColon(json, "entries", 0);
        if (arrKey >= 0) {
            int startArr = json.indexOf('[', arrKey);
            int endArr = startArr >= 0 ? findArrayEnd(json, startArr) : -1;
            if (startArr >= 0 && endArr > startArr) {
                int pos = startArr + 1;
                while (pos < endArr) {
                    int objStart = json.indexOf('{', pos);
                    if (objStart < 0 || objStart >= endArr) {
                        break;
                    }
                    int objEnd = findObjectEnd(json, objStart, endArr);
                    if (objEnd < 0) {
                        break;
                    }
                    String obj = json.substring(objStart, objEnd + 1);
                    String name = extractJsonString(obj, "name", 0);
                    String uuidStr = extractJsonString(obj, "uuid", 0);
                    String skinUrl = extractJsonString(obj, "skinUrl", 0);
                    String model = extractJsonString(obj, "model", 0);
                    String capeUrl = extractJsonString(obj, "capeUrl", 0);
                    String packedB64 = extractJsonString(obj, "packedB64", 0);
                    if (name != null && !name.isEmpty() && packedB64 != null) {
                        UUID uid = null;
                        if (uuidStr != null && !uuidStr.isEmpty()) {
                            try {
                                uid = UUID.fromString(uuidStr);
                            } catch (IllegalArgumentException ignored) {
                            }
                        }
                        Entry e =
                                new Entry(
                                        name,
                                        uid,
                                        skinUrl,
                                        model != null ? model : "classic",
                                        capeUrl,
                                        packedB64);
                        nameMap.put(name.toLowerCase(Locale.ROOT), e);
                        if (uid != null) {
                            uuidMap.put(uid, e);
                        }
                    }
                    pos = objEnd + 1;
                }
            }
        }
        byName = Collections.unmodifiableMap(nameMap);
        byUuid = Collections.unmodifiableMap(uuidMap);
    }

    static int findObjectEnd(String s, int openIdx, int limit) {
        boolean inStr = false;
        boolean esc = false;
        int depth = 0;
        for (int i = openIdx; i <= limit; i++) {
            char c = s.charAt(i);
            if (esc) {
                esc = false;
                continue;
            }
            if (c == '\\' && inStr) {
                esc = true;
                continue;
            }
            if (c == '"') {
                inStr = !inStr;
                continue;
            }
            if (!inStr) {
                if (c == '{') {
                    depth++;
                } else if (c == '}') {
                    depth--;
                    if (depth == 0) {
                        return i;
                    }
                }
            }
        }
        return -1;
    }

    static int findArrayEnd(String s, int openIdx) {
        int depth = 0;
        boolean inStr = false;
        boolean esc = false;
        for (int i = openIdx; i < s.length(); i++) {
            char c = s.charAt(i);
            if (inStr) {
                if (esc) {
                    esc = false;
                } else if (c == '\\') {
                    esc = true;
                } else if (c == '"') {
                    inStr = false;
                }
            } else {
                if (c == '"') {
                    inStr = true;
                } else if (c == '[') {
                    depth++;
                } else if (c == ']') {
                    depth--;
                    if (depth == 0) {
                        return i;
                    }
                }
            }
        }
        return -1;
    }

    static int findJsonKeyColon(String obj, String key, int from) {
        String needle = "\"" + key + "\"";
        int len = obj.length();
        boolean inStr = false;
        boolean esc = false;
        for (int i = Math.max(0, from); i < len; i++) {
            char c = obj.charAt(i);
            if (inStr) {
                if (esc) {
                    esc = false;
                } else if (c == '\\') {
                    esc = true;
                } else if (c == '"') {
                    inStr = false;
                }
                continue;
            }
            if (c == '"') {
                if (obj.startsWith(needle, i)) {
                    int after = i + needle.length();
                    while (after < len && Character.isWhitespace(obj.charAt(after))) {
                        after++;
                    }
                    if (after < len && obj.charAt(after) == ':') {
                        return after;
                    }
                }
                inStr = true;
            }
        }
        return -1;
    }

    static String extractJsonString(String obj, String key, int from) {
        int colon = findJsonKeyColon(obj, key, from);
        if (colon < 0) {
            return null;
        }
        int i = colon + 1;
        while (i < obj.length() && Character.isWhitespace(obj.charAt(i))) {
            i++;
        }
        if (i >= obj.length() || obj.charAt(i) != '"') {
            return null;
        }
        i++;
        StringBuilder sb = new StringBuilder();
        while (i < obj.length()) {
            char c = obj.charAt(i++);
            if (c == '\\' && i < obj.length()) {
                char n = obj.charAt(i++);
                if (n == '"' || n == '\\' || n == '/') {
                    sb.append(n);
                } else if (n == 'n') {
                    sb.append('\n');
                } else if (n == 'r') {
                    sb.append('\r');
                } else if (n == 't') {
                    sb.append('\t');
                } else if (n == 'u' && i + 4 <= obj.length()) {
                    try {
                        sb.append((char) Integer.parseInt(obj.substring(i, i + 4), 16));
                        i += 4;
                    } catch (NumberFormatException ignored) {
                        sb.append('u');
                    }
                } else {
                    sb.append(n);
                }
            } else if (c == '"') {
                return sb.toString();
            } else {
                sb.append(c);
            }
        }
        return null;
    }

    static Boolean extractJsonBool(String obj, String key) {
        int colon = findJsonKeyColon(obj, key, 0);
        if (colon < 0) {
            return null;
        }
        int i = colon + 1;
        while (i < obj.length() && Character.isWhitespace(obj.charAt(i))) {
            i++;
        }
        if (obj.startsWith("true", i)) {
            return Boolean.TRUE;
        }
        if (obj.startsWith("false", i)) {
            return Boolean.FALSE;
        }
        return null;
    }

    static long extractJsonLong(String obj, String key, long fallback) {
        int colon = findJsonKeyColon(obj, key, 0);
        if (colon < 0) {
            return fallback;
        }
        int i = colon + 1;
        while (i < obj.length() && Character.isWhitespace(obj.charAt(i))) {
            i++;
        }
        int start = i;
        while (i < obj.length() && (Character.isDigit(obj.charAt(i)) || (i == start && obj.charAt(i) == '-'))) {
            i++;
        }
        if (i <= start) {
            return fallback;
        }
        try {
            return Long.parseLong(obj.substring(start, i));
        } catch (NumberFormatException ignored) {
            return fallback;
        }
    }
}
