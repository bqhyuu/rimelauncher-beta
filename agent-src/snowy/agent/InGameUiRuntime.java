package snowy.agent;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.concurrent.ConcurrentLinkedQueue;

public final class InGameUiRuntime {
    private static final ConcurrentLinkedQueue<String[]> PENDING_TOASTS =
            new ConcurrentLinkedQueue<>();
    private static volatile boolean welcomeSent = false;
    private static volatile long bootNs = System.nanoTime();
    private static volatile int tickCounter = 0;
    private static volatile boolean hotkeyHeld = false;

    private static volatile Class<?> cachedMinecraftCls;
    private static volatile Method cachedGetInstance;
    private static volatile Method cachedGetToastManager;
    private static volatile Method cachedSystemToastAdd;
    private static volatile Object cachedSystemToastId;
    private static volatile Method cachedComponentLiteral;
    private static volatile boolean toastDiscoveryFailed = false;
    private static volatile Method cachedGlfwGetKey;
    private static volatile boolean glfwLookupAttempted = false;

    private InGameUiRuntime() {}

    public static String brandWindowTitle(CharSequence orig) {
        String s = orig != null ? orig.toString() : "Minecraft";
        try {
            if (!SkinRuntime.isInGameUiEnabled()) {
                return s;
            }
            if (s.contains("RimeLauncher")) {
                return s;
            }
            return s + " · RimeLauncher";
        } catch (Throwable ignored) {
            return s;
        }
    }

    public static void enqueueToast(String title, String body) {
        if (!SkinRuntime.isInGameUiEnabled() || title == null || body == null) {
            return;
        }
        if (PENDING_TOASTS.size() < 8) {
            PENDING_TOASTS.offer(new String[] {title, body});
        }
    }

    public static void onFrameTick(long glfwWindow) {
        int c = ++tickCounter;
        if ((c & 15) != 0) {
            return;
        }
        if (!welcomeSent && (System.nanoTime() - bootNs) > 4_000_000_000L) {
            welcomeSent = true;
            boolean vi = "vi".equalsIgnoreCase(SkinRuntime.getLang());
            enqueueToast(
                    "RimeLauncher",
                    vi
                            ? "RimeBridge & Đồng bộ Skin đang bật (Ctrl+Shift+S)"
                            : "RimeBridge & Skin Sync active (Ctrl+Shift+S)");
        }
        if (glfwWindow != 0L) {
            checkQuickHotkey(glfwWindow);
        }
        if (!PENDING_TOASTS.isEmpty()) {
            String[] next = PENDING_TOASTS.poll();
            if (next != null) {
                showNativeToast(next[0], next[1]);
            }
        }
    }

    private static void checkQuickHotkey(long window) {
        try {
            Method getKey = cachedGlfwGetKey;
            if (getKey == null && !glfwLookupAttempted) {
                glfwLookupAttempted = true;
                ClassLoader cl = Thread.currentThread().getContextClassLoader();
                Class<?> glfw;
                try {
                    glfw =
                            cl != null
                                    ? Class.forName("org.lwjgl.glfw.GLFW", false, cl)
                                    : Class.forName("org.lwjgl.glfw.GLFW", false, ClassLoader.getSystemClassLoader());
                } catch (Throwable t) {
                    glfw = Class.forName("org.lwjgl.glfw.GLFW", false, ClassLoader.getSystemClassLoader());
                }
                getKey = glfw.getMethod("glfwGetKey", long.class, int.class);
                cachedGlfwGetKey = getKey;
            }
            if (getKey == null) {
                return;
            }
            int ctrlL = ((Number) getKey.invoke(null, window, 341)).intValue();
            int ctrlR = ((Number) getKey.invoke(null, window, 345)).intValue();
            int shiftL = ((Number) getKey.invoke(null, window, 340)).intValue();
            int shiftR = ((Number) getKey.invoke(null, window, 344)).intValue();
            int keyS = ((Number) getKey.invoke(null, window, 83)).intValue();
            boolean pressed = (ctrlL == 1 || ctrlR == 1) && (shiftL == 1 || shiftR == 1) && keyS == 1;
            if (pressed && !hotkeyHeld) {
                hotkeyHeld = true;
                enqueueToast("RimeLauncher", TelemetryRuntime.formatQuickStatusBody());
            } else if (!pressed) {
                hotkeyHeld = false;
            }
        } catch (Throwable ignored) {
        }
    }

    private static void showNativeToast(String title, String body) {
        if (toastDiscoveryFailed) {
            return;
        }
        try {
            if (cachedSystemToastAdd == null) {
                discoverNativeToastApi();
            }
            if (cachedSystemToastAdd == null || cachedGetInstance == null) {
                return;
            }
            Object mc = cachedGetInstance.invoke(null);
            if (mc == null) {
                return;
            }
            Object toastMgr = cachedGetToastManager.invoke(mc);
            if (toastMgr == null) {
                return;
            }
            Object titleComp = cachedComponentLiteral.invoke(null, title);
            Object bodyComp = cachedComponentLiteral.invoke(null, body);
            cachedSystemToastAdd.invoke(null, toastMgr, cachedSystemToastId, titleComp, bodyComp);
        } catch (Throwable ignored) {
        }
    }

    private static void discoverNativeToastApi() {
        try {
            ClassLoader cl = Thread.currentThread().getContextClassLoader();
            if (cl == null) {
                cl = ClassLoader.getSystemClassLoader();
            }
            // Modern unobfuscated (26.x+) and Yarn/Mojmap Fabric/NeoForge environments:
            Class<?> mcCls = Class.forName("net.minecraft.client.Minecraft", false, cl);
            Class<?> toastCls =
                    Class.forName("net.minecraft.client.gui.components.toasts.SystemToast", false, cl);
            Class<?> compCls = Class.forName("net.minecraft.network.chat.Component", false, cl);
            Method getInst = mcCls.getMethod("getInstance");
            Method getTm = mcCls.getMethod("getToastManager");
            Method literal = compCls.getMethod("literal", String.class);

            Method addMethod = null;
            Object toastId = null;
            for (Method m : toastCls.getMethods()) {
                Class<?>[] pt = m.getParameterTypes();
                if (pt.length == 4
                        && ("addOrUpdate".equals(m.getName()) || "add".equals(m.getName()))
                        && pt[2].equals(compCls)
                        && pt[3].equals(compCls)) {
                    Class<?> idCls = pt[1];
                    Object picked = pickToastId(idCls);
                    if (picked != null) {
                        addMethod = m;
                        toastId = picked;
                        break;
                    }
                }
            }
            if (addMethod != null) {
                cachedMinecraftCls = mcCls;
                cachedGetInstance = getInst;
                cachedGetToastManager = getTm;
                cachedSystemToastAdd = addMethod;
                cachedSystemToastId = toastId;
                cachedComponentLiteral = literal;
                return;
            }
        } catch (Throwable ignored) {
        }
        toastDiscoveryFailed = true;
    }

    private static Object pickToastId(Class<?> idCls) {
        try {
            for (Field f : idCls.getFields()) {
                if (idCls.isAssignableFrom(f.getType())) {
                    Object v = f.get(null);
                    if (v != null) {
                        return v;
                    }
                }
            }
        } catch (Throwable ignored) {
        }
        return null;
    }
}
