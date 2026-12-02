package snowy.agent;

import java.io.File;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.security.CodeSource;
import java.security.ProtectionDomain;
import java.util.jar.JarFile;
import snowy.shaded.asm9.ClassReader;
import snowy.shaded.asm9.ClassVisitor;
import snowy.shaded.asm9.ClassWriter;
import snowy.shaded.asm9.Label;
import snowy.shaded.asm9.MethodVisitor;
import snowy.shaded.asm9.Opcodes;

public final class SnowySkinAgent {
    private static final String YGGDRASIL_SESSION =
            "com/mojang/authlib/yggdrasil/YggdrasilMinecraftSessionService";
    private static final String SERVICES_SESSION =
            "com/mojang/authlib/services/MinecraftServicesSessionService";
    private static final String LWJGL3_GLFW = "org/lwjgl/glfw/GLFW";
    private static final String LWJGL2_DISPLAY = "org/lwjgl/opengl/Display";
    private static final String RUNTIME_INTERNAL = "snowy/agent/SkinRuntime";
    private static final String TELEMETRY_INTERNAL = "snowy/agent/TelemetryRuntime";
    private static final String UI_INTERNAL = "snowy/agent/InGameUiRuntime";

    private static final byte[] NEEDLE_SUPPLIER =
            "(Lcom/mojang/authlib/GameProfile;Z)Ljava/util/function/Supplier;"
                    .getBytes(StandardCharsets.ISO_8859_1);
    private static final byte[] NEEDLE_HD_CHECK =
            "Discarding incorrectly sized (".getBytes(StandardCharsets.ISO_8859_1);

    private SnowySkinAgent() {}

    public static void premain(String agentArgs, Instrumentation inst) {
        install(agentArgs, inst);
    }

    public static void agentmain(String agentArgs, Instrumentation inst) {
        install(agentArgs, inst);
    }

    private static void ensureBootstrapSearch(Instrumentation inst) {
        if (SnowySkinAgent.class.getClassLoader() == null) {
            return;
        }
        try {
            ProtectionDomain pd = SnowySkinAgent.class.getProtectionDomain();
            CodeSource cs = pd != null ? pd.getCodeSource() : null;
            if (cs != null && cs.getLocation() != null) {
                URI uri = cs.getLocation().toURI();
                File jarFile = new File(uri);
                if (jarFile.isFile()) {
                    inst.appendToBootstrapClassLoaderSearch(new JarFile(jarFile));
                }
            }
        } catch (Throwable ignored) {
            // Boot-Class-Path in MANIFEST.MF already covers standard launch paths.
        }
    }

    private static void install(String agentArgs, Instrumentation inst) {
        ensureBootstrapSearch(inst);
        SkinRuntime.init(agentArgs);
        try {
            Class.forName("java.lang.Module");
            Class<?> j9 = Class.forName("snowy.agent.Java9Transformer");
            Object transformer = j9.getConstructor(Instrumentation.class).newInstance(inst);
            inst.addTransformer((ClassFileTransformer) transformer, false);
            return;
        } catch (Throwable ignored) {
            // Fall through to Java 8 transformer
        }
        inst.addTransformer(new Java8Transformer(), false);
    }

    public static boolean isTargetClass(String className) {
        if (className == null) {
            return false;
        }
        if (SkinRuntime.isSkinEnabled()
                && (YGGDRASIL_SESSION.equals(className) || SERVICES_SESSION.equals(className))) {
            return true;
        }
        if ((SkinRuntime.isTelemetryEnabled() || SkinRuntime.isInGameUiEnabled())
                && (LWJGL3_GLFW.equals(className) || LWJGL2_DISPLAY.equals(className))) {
            return true;
        }
        return false;
    }

    public static byte[] transformClass(String internalName, byte[] classfileBuffer) {
        if (internalName == null || classfileBuffer == null) {
            return null;
        }
        if (SkinRuntime.isSkinEnabled()
                && (YGGDRASIL_SESSION.equals(internalName) || SERVICES_SESSION.equals(internalName))) {
            return transformSessionClass(internalName, classfileBuffer);
        }
        if ((SkinRuntime.isTelemetryEnabled() || SkinRuntime.isInGameUiEnabled())
                && (LWJGL3_GLFW.equals(internalName) || LWJGL2_DISPLAY.equals(internalName))) {
            return transformWindowingClass(internalName, classfileBuffer);
        }
        // Fast byte scan for obfuscation-independent Minecraft client classes (skip JDK/third-party libs)
        if (isMinecraftCandidate(internalName)) {
            if (SkinRuntime.isHotReloadEnabled() && containsBytes(classfileBuffer, NEEDLE_SUPPLIER)) {
                return transformSkinLookupClass(internalName, classfileBuffer);
            }
            if (SkinRuntime.isHdSkinEnabled() && containsBytes(classfileBuffer, NEEDLE_HD_CHECK)) {
                return transformHdSkinClass(internalName, classfileBuffer);
            }
        }
        return null;
    }

    private static boolean isMinecraftCandidate(String name) {
        if (name.startsWith("java/")
                || name.startsWith("javax/")
                || name.startsWith("jdk/")
                || name.startsWith("sun/")
                || name.startsWith("org/")
                || name.startsWith("com/")
                || name.startsWith("io/")
                || name.startsWith("it/")
                || name.startsWith("snowy/")) {
            return false;
        }
        return true;
    }

    private static boolean containsBytes(byte[] hay, byte[] needle) {
        int limit = hay.length - needle.length;
        outer:
        for (int i = 0; i <= limit; i++) {
            if (hay[i] != needle[0]) {
                continue;
            }
            for (int j = 1; j < needle.length; j++) {
                if (hay[i + j] != needle[j]) {
                    continue outer;
                }
            }
            return true;
        }
        return false;
    }

    public static byte[] transformSessionClass(String internalName, byte[] classfileBuffer) {
        try {
            ClassReader cr = new ClassReader(classfileBuffer);
            ClassWriter cw = new ClassWriter(cr, ClassWriter.COMPUTE_MAXS);
            SessionClassVisitor cv = new SessionClassVisitor(cw, internalName);
            cr.accept(cv, 0);
            return cw.toByteArray();
        } catch (Throwable t) {
            t.printStackTrace(System.err);
            return null;
        }
    }

    private static byte[] transformWindowingClass(String internalName, byte[] classfileBuffer) {
        try {
            ClassReader cr = new ClassReader(classfileBuffer);
            ClassWriter cw = new ClassWriter(cr, ClassWriter.COMPUTE_MAXS);
            ClassVisitor cv =
                    new ClassVisitor(Opcodes.ASM9, cw) {
                        @Override
                        public MethodVisitor visitMethod(
                                int access,
                                String name,
                                String descriptor,
                                String signature,
                                String[] exceptions) {
                            MethodVisitor mv =
                                    super.visitMethod(access, name, descriptor, signature, exceptions);
                            if (LWJGL3_GLFW.equals(internalName)
                                    && "glfwSwapBuffers".equals(name)
                                    && "(J)V".equals(descriptor)) {
                                return new MethodVisitor(Opcodes.ASM9, mv) {
                                    @Override
                                    public void visitCode() {
                                        super.visitCode();
                                        mv.visitVarInsn(Opcodes.LLOAD, 0);
                                        mv.visitMethodInsn(
                                                Opcodes.INVOKESTATIC,
                                                TELEMETRY_INTERNAL,
                                                "onGlfwSwap",
                                                "(J)V",
                                                false);
                                    }
                                };
                            }
                            if (LWJGL3_GLFW.equals(internalName)
                                    && "glfwSetWindowTitle".equals(name)
                                    && "(JLjava/lang/CharSequence;)V".equals(descriptor)
                                    && SkinRuntime.isInGameUiEnabled()) {
                                return new MethodVisitor(Opcodes.ASM9, mv) {
                                    @Override
                                    public void visitCode() {
                                        super.visitCode();
                                        mv.visitVarInsn(Opcodes.ALOAD, 2);
                                        mv.visitMethodInsn(
                                                Opcodes.INVOKESTATIC,
                                                UI_INTERNAL,
                                                "brandWindowTitle",
                                                "(Ljava/lang/CharSequence;)Ljava/lang/String;",
                                                false);
                                        mv.visitVarInsn(Opcodes.ASTORE, 2);
                                    }
                                };
                            }
                            if (LWJGL2_DISPLAY.equals(internalName)
                                    && "swapBuffers".equals(name)
                                    && "()V".equals(descriptor)) {
                                return new MethodVisitor(Opcodes.ASM9, mv) {
                                    @Override
                                    public void visitCode() {
                                        super.visitCode();
                                        mv.visitMethodInsn(
                                                Opcodes.INVOKESTATIC,
                                                TELEMETRY_INTERNAL,
                                                "onFrameBoundary",
                                                "()V",
                                                false);
                                    }
                                };
                            }
                            if (LWJGL2_DISPLAY.equals(internalName)
                                    && "setTitle".equals(name)
                                    && "(Ljava/lang/String;)V".equals(descriptor)
                                    && SkinRuntime.isInGameUiEnabled()) {
                                return new MethodVisitor(Opcodes.ASM9, mv) {
                                    @Override
                                    public void visitCode() {
                                        super.visitCode();
                                        mv.visitVarInsn(Opcodes.ALOAD, 0);
                                        mv.visitMethodInsn(
                                                Opcodes.INVOKESTATIC,
                                                UI_INTERNAL,
                                                "brandWindowTitle",
                                                "(Ljava/lang/CharSequence;)Ljava/lang/String;",
                                                false);
                                        mv.visitVarInsn(Opcodes.ASTORE, 0);
                                    }
                                };
                            }
                            return mv;
                        }
                    };
            cr.accept(cv, 0);
            return cw.toByteArray();
        } catch (Throwable t) {
            return null;
        }
    }

    private static byte[] transformSkinLookupClass(String internalName, byte[] classfileBuffer) {
        try {
            ClassReader cr = new ClassReader(classfileBuffer);
            ClassWriter cw = new ClassWriter(cr, ClassWriter.COMPUTE_MAXS);
            final String[] hookedMethod = new String[1];
            final int[] hookedAccess = new int[1];
            final boolean[] isInterface = new boolean[1];
            ClassVisitor cv =
                    new ClassVisitor(Opcodes.ASM9, cw) {
                        @Override
                        public void visit(
                                int version,
                                int access,
                                String name,
                                String signature,
                                String superName,
                                String[] interfaces) {
                            isInterface[0] = (access & Opcodes.ACC_INTERFACE) != 0;
                            super.visit(version, access, name, signature, superName, interfaces);
                        }

                        @Override
                        public MethodVisitor visitMethod(
                                int access,
                                String name,
                                String descriptor,
                                String signature,
                                String[] exceptions) {
                            if (!isInterface[0]
                                    && (access
                                                    & (Opcodes.ACC_STATIC
                                                            | Opcodes.ACC_ABSTRACT
                                                            | Opcodes.ACC_NATIVE))
                                            == 0
                                    && "(Lcom/mojang/authlib/GameProfile;Z)Ljava/util/function/Supplier;"
                                            .equals(descriptor)
                                    && hookedMethod[0] == null) {
                                hookedMethod[0] = name;
                                hookedAccess[0] = access;
                                return super.visitMethod(
                                        Opcodes.ACC_PRIVATE,
                                        "snowy$orig$" + name,
                                        descriptor,
                                        signature,
                                        exceptions);
                            }
                            return super.visitMethod(access, name, descriptor, signature, exceptions);
                        }

                        @Override
                        public void visitEnd() {
                            if (hookedMethod[0] != null) {
                                String mName = hookedMethod[0];
                                String origName = "snowy$orig$" + mName;
                                String desc =
                                        "(Lcom/mojang/authlib/GameProfile;Z)Ljava/util/function/Supplier;";
                                MethodVisitor mv =
                                        cv.visitMethod(hookedAccess[0], mName, desc, null, null);
                                mv.visitCode();
                                mv.visitVarInsn(Opcodes.ALOAD, 0);
                                mv.visitVarInsn(Opcodes.ALOAD, 0);
                                mv.visitVarInsn(Opcodes.ALOAD, 1);
                                mv.visitVarInsn(Opcodes.ILOAD, 2);
                                mv.visitMethodInsn(
                                        Opcodes.INVOKESPECIAL, internalName, origName, desc, false);
                                mv.visitVarInsn(Opcodes.ALOAD, 1);
                                mv.visitVarInsn(Opcodes.ILOAD, 2);
                                mv.visitLdcInsn(origName);
                                mv.visitMethodInsn(
                                        Opcodes.INVOKESTATIC,
                                        RUNTIME_INTERNAL,
                                        "wrapSkinLookup",
                                        "(Ljava/lang/Object;Ljava/util/function/Supplier;Ljava/lang/Object;ZLjava/lang/String;)Ljava/util/function/Supplier;",
                                        false);
                                mv.visitInsn(Opcodes.ARETURN);
                                mv.visitMaxs(6, 3);
                                mv.visitEnd();
                            }
                            super.visitEnd();
                        }
                    };
            cr.accept(cv, 0);
            return hookedMethod[0] != null ? cw.toByteArray() : null;
        } catch (Throwable t) {
            return null;
        }
    }

    private static byte[] transformHdSkinClass(String internalName, byte[] classfileBuffer) {
        try {
            ClassReader cr = new ClassReader(classfileBuffer);
            ClassWriter cw = new ClassWriter(cr, ClassWriter.COMPUTE_MAXS);
            final String[] hookedName = new String[1];
            final String[] hookedDesc = new String[1];
            final String[] hookedRet = new String[1];
            final int[] hookedAccess = new int[1];
            final boolean[] isInterface = new boolean[1];
            ClassVisitor cv =
                    new ClassVisitor(Opcodes.ASM9, cw) {
                        @Override
                        public void visit(
                                int version,
                                int access,
                                String name,
                                String signature,
                                String superName,
                                String[] interfaces) {
                            isInterface[0] = (access & Opcodes.ACC_INTERFACE) != 0;
                            super.visit(version, access, name, signature, superName, interfaces);
                        }

                        @Override
                        public MethodVisitor visitMethod(
                                int access,
                                String name,
                                String descriptor,
                                String signature,
                                String[] exceptions) {
                            // Static processLegacySkin(NativeImage, String) -> NativeImage
                            if (!isInterface[0]
                                    && hookedName[0] == null
                                    && (access & Opcodes.ACC_STATIC) != 0
                                    && (access & (Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) == 0
                                    && descriptor.startsWith("(L")
                                    && descriptor.contains(";Ljava/lang/String;)L")
                                    && descriptor.endsWith(";")) {
                                String ret = descriptor.substring(descriptor.lastIndexOf(")L") + 2, descriptor.length() - 1);
                                String firstArg = descriptor.substring(2, descriptor.indexOf(';'));
                                if (ret.equals(firstArg)
                                        && descriptor.equals("(L" + firstArg + ";Ljava/lang/String;)L" + ret + ";")) {
                                    hookedName[0] = name;
                                    hookedDesc[0] = descriptor;
                                    hookedRet[0] = ret;
                                    hookedAccess[0] = access;
                                    return super.visitMethod(
                                            Opcodes.ACC_PRIVATE | Opcodes.ACC_STATIC,
                                            "snowy$orig$" + name,
                                            descriptor,
                                            signature,
                                            exceptions);
                                }
                            }
                            return super.visitMethod(access, name, descriptor, signature, exceptions);
                        }

                        @Override
                        public void visitEnd() {
                            if (hookedName[0] != null) {
                                String mName = hookedName[0];
                                String origName = "snowy$orig$" + mName;
                                String desc = hookedDesc[0];
                                MethodVisitor mv =
                                        cv.visitMethod(hookedAccess[0], mName, desc, null, null);
                                mv.visitCode();
                                mv.visitVarInsn(Opcodes.ALOAD, 0);
                                mv.visitMethodInsn(
                                        Opcodes.INVOKESTATIC,
                                        RUNTIME_INTERNAL,
                                        "allowHdNativeImage",
                                        "(Ljava/lang/Object;)Ljava/lang/Object;",
                                        false);
                                Label cont = new Label();
                                mv.visitJumpInsn(Opcodes.IFNULL, cont);
                                mv.visitVarInsn(Opcodes.ALOAD, 0);
                                mv.visitInsn(Opcodes.ARETURN);
                                mv.visitLabel(cont);
                                mv.visitFrame(Opcodes.F_SAME, 0, null, 0, null);
                                mv.visitVarInsn(Opcodes.ALOAD, 0);
                                mv.visitVarInsn(Opcodes.ALOAD, 1);
                                mv.visitMethodInsn(
                                        Opcodes.INVOKESTATIC, internalName, origName, desc, false);
                                mv.visitInsn(Opcodes.ARETURN);
                                mv.visitMaxs(2, 2);
                                mv.visitEnd();
                            }
                            super.visitEnd();
                        }
                    };
            cr.accept(cv, 0);
            return hookedName[0] != null ? cw.toByteArray() : null;
        } catch (Throwable t) {
            return null;
        }
    }

    private static final class Java8Transformer implements ClassFileTransformer {
        @Override
        public byte[] transform(
                ClassLoader loader,
                String className,
                Class<?> classBeingRedefined,
                ProtectionDomain protectionDomain,
                byte[] classfileBuffer) {
            return transformClass(className, classfileBuffer);
        }
    }

    private static final class SessionClassVisitor extends ClassVisitor {
        private final String owner;
        private boolean hasGetPacked;
        private boolean hasUnpack;
        private boolean hasGetTextures;
        private String fetchReturnInternal;
        private boolean hasFillProfile;

        SessionClassVisitor(ClassVisitor cv, String owner) {
            super(Opcodes.ASM9, cv);
            this.owner = owner;
        }

        @Override
        public MethodVisitor visitMethod(
                int access, String name, String descriptor, String signature, String[] exceptions) {
            if ("getPackedTextures".equals(name)
                    && "(Lcom/mojang/authlib/GameProfile;)Lcom/mojang/authlib/properties/Property;"
                            .equals(descriptor)) {
                hasGetPacked = true;
                return super.visitMethod(
                        Opcodes.ACC_PRIVATE,
                        "snowy$orig$getPackedTextures",
                        descriptor,
                        signature,
                        exceptions);
            }
            if ("unpackTextures".equals(name)
                    && "(Lcom/mojang/authlib/properties/Property;)Lcom/mojang/authlib/minecraft/MinecraftProfileTextures;"
                            .equals(descriptor)) {
                hasUnpack = true;
                return super.visitMethod(
                        Opcodes.ACC_PRIVATE,
                        "snowy$orig$unpackTextures",
                        descriptor,
                        signature,
                        exceptions);
            }
            if ("getTextures".equals(name)
                    && "(Lcom/mojang/authlib/GameProfile;Z)Ljava/util/Map;".equals(descriptor)) {
                hasGetTextures = true;
                return super.visitMethod(
                        Opcodes.ACC_PRIVATE,
                        "snowy$orig$getTextures",
                        descriptor,
                        signature,
                        exceptions);
            }
            if ("fetchProfile".equals(name)
                    && descriptor.startsWith("(Ljava/util/UUID;Z)L")
                    && descriptor.endsWith(";")) {
                fetchReturnInternal =
                        descriptor.substring("(Ljava/util/UUID;Z)L".length(), descriptor.length() - 1);
                return super.visitMethod(
                        Opcodes.ACC_PRIVATE,
                        "snowy$orig$fetchProfile",
                        descriptor,
                        signature,
                        exceptions);
            }
            if ("fillProfileProperties".equals(name)
                    && "(Lcom/mojang/authlib/GameProfile;Z)Lcom/mojang/authlib/GameProfile;"
                            .equals(descriptor)) {
                hasFillProfile = true;
                return super.visitMethod(
                        Opcodes.ACC_PRIVATE,
                        "snowy$orig$fillProfileProperties",
                        descriptor,
                        signature,
                        exceptions);
            }
            return super.visitMethod(access, name, descriptor, signature, exceptions);
        }

        @Override
        public void visitEnd() {
            if (hasGetPacked) {
                emitGetPackedTextures();
            }
            if (hasUnpack) {
                emitUnpackTextures();
            }
            if (hasGetTextures) {
                emitGetTextures();
            }
            if (fetchReturnInternal != null) {
                emitFetchProfile(fetchReturnInternal);
            }
            if (hasFillProfile) {
                emitFillProfileProperties();
            }
            super.visitEnd();
        }

        private void emitGetPackedTextures() {
            String desc = "(Lcom/mojang/authlib/GameProfile;)Lcom/mojang/authlib/properties/Property;";
            MethodVisitor mv = cv.visitMethod(Opcodes.ACC_PUBLIC, "getPackedTextures", desc, null, null);
            mv.visitCode();
            mv.visitVarInsn(Opcodes.ALOAD, 0);
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitMethodInsn(Opcodes.INVOKESPECIAL, owner, "snowy$orig$getPackedTextures", desc, false);
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitMethodInsn(
                    Opcodes.INVOKESTATIC,
                    RUNTIME_INTERNAL,
                    "hookGetPackedTextures",
                    "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                    false);
            mv.visitTypeInsn(Opcodes.CHECKCAST, "com/mojang/authlib/properties/Property");
            mv.visitInsn(Opcodes.ARETURN);
            mv.visitMaxs(2, 2);
            mv.visitEnd();
        }

        private void emitUnpackTextures() {
            String desc =
                    "(Lcom/mojang/authlib/properties/Property;)Lcom/mojang/authlib/minecraft/MinecraftProfileTextures;";
            MethodVisitor mv = cv.visitMethod(Opcodes.ACC_PUBLIC, "unpackTextures", desc, null, null);
            mv.visitCode();
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitMethodInsn(
                    Opcodes.INVOKESTATIC,
                    RUNTIME_INTERNAL,
                    "tryUnpackLocal",
                    "(Ljava/lang/Object;)Ljava/lang/Object;",
                    false);
            mv.visitVarInsn(Opcodes.ASTORE, 2);
            mv.visitVarInsn(Opcodes.ALOAD, 2);
            Label orig = new Label();
            mv.visitJumpInsn(Opcodes.IFNULL, orig);
            mv.visitVarInsn(Opcodes.ALOAD, 2);
            mv.visitTypeInsn(Opcodes.CHECKCAST, "com/mojang/authlib/minecraft/MinecraftProfileTextures");
            mv.visitInsn(Opcodes.ARETURN);
            mv.visitLabel(orig);
            mv.visitFrame(Opcodes.F_APPEND, 1, new Object[] {"java/lang/Object"}, 0, null);
            mv.visitVarInsn(Opcodes.ALOAD, 0);
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitMethodInsn(Opcodes.INVOKESPECIAL, owner, "snowy$orig$unpackTextures", desc, false);
            mv.visitInsn(Opcodes.ARETURN);
            mv.visitMaxs(2, 3);
            mv.visitEnd();
        }

        private void emitGetTextures() {
            String desc = "(Lcom/mojang/authlib/GameProfile;Z)Ljava/util/Map;";
            MethodVisitor mv = cv.visitMethod(Opcodes.ACC_PUBLIC, "getTextures", desc, null, null);
            mv.visitCode();
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitMethodInsn(
                    Opcodes.INVOKESTATIC,
                    RUNTIME_INTERNAL,
                    "tryGetLegacyTextures",
                    "(Ljava/lang/Object;)Ljava/util/Map;",
                    false);
            mv.visitVarInsn(Opcodes.ASTORE, 3);
            mv.visitVarInsn(Opcodes.ALOAD, 3);
            Label orig = new Label();
            mv.visitJumpInsn(Opcodes.IFNULL, orig);
            mv.visitVarInsn(Opcodes.ALOAD, 3);
            mv.visitInsn(Opcodes.ARETURN);
            mv.visitLabel(orig);
            mv.visitFrame(Opcodes.F_APPEND, 1, new Object[] {"java/util/Map"}, 0, null);
            mv.visitVarInsn(Opcodes.ALOAD, 0);
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitVarInsn(Opcodes.ILOAD, 2);
            mv.visitMethodInsn(Opcodes.INVOKESPECIAL, owner, "snowy$orig$getTextures", desc, false);
            mv.visitInsn(Opcodes.ARETURN);
            mv.visitMaxs(3, 4);
            mv.visitEnd();
        }

        private void emitFetchProfile(String retInternal) {
            String desc = "(Ljava/util/UUID;Z)L" + retInternal + ";";
            MethodVisitor mv = cv.visitMethod(Opcodes.ACC_PUBLIC, "fetchProfile", desc, null, null);
            mv.visitCode();
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitLdcInsn(retInternal);
            mv.visitMethodInsn(
                    Opcodes.INVOKESTATIC,
                    RUNTIME_INTERNAL,
                    "tryFetchLocalProfile",
                    "(Ljava/util/UUID;Ljava/lang/String;)Ljava/lang/Object;",
                    false);
            mv.visitVarInsn(Opcodes.ASTORE, 3);
            mv.visitVarInsn(Opcodes.ALOAD, 3);
            Label orig = new Label();
            mv.visitJumpInsn(Opcodes.IFNULL, orig);
            mv.visitVarInsn(Opcodes.ALOAD, 3);
            mv.visitTypeInsn(Opcodes.CHECKCAST, retInternal);
            mv.visitInsn(Opcodes.ARETURN);
            mv.visitLabel(orig);
            mv.visitFrame(Opcodes.F_APPEND, 1, new Object[] {"java/lang/Object"}, 0, null);
            mv.visitVarInsn(Opcodes.ALOAD, 0);
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitVarInsn(Opcodes.ILOAD, 2);
            mv.visitMethodInsn(Opcodes.INVOKESPECIAL, owner, "snowy$orig$fetchProfile", desc, false);
            mv.visitInsn(Opcodes.ARETURN);
            mv.visitMaxs(3, 4);
            mv.visitEnd();
        }

        private void emitFillProfileProperties() {
            String desc = "(Lcom/mojang/authlib/GameProfile;Z)Lcom/mojang/authlib/GameProfile;";
            MethodVisitor mv = cv.visitMethod(Opcodes.ACC_PUBLIC, "fillProfileProperties", desc, null, null);
            mv.visitCode();
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitMethodInsn(
                    Opcodes.INVOKESTATIC,
                    RUNTIME_INTERNAL,
                    "tryFillLocalProfile",
                    "(Ljava/lang/Object;)Ljava/lang/Object;",
                    false);
            mv.visitVarInsn(Opcodes.ASTORE, 3);
            mv.visitVarInsn(Opcodes.ALOAD, 3);
            Label orig = new Label();
            mv.visitJumpInsn(Opcodes.IFNULL, orig);
            mv.visitVarInsn(Opcodes.ALOAD, 3);
            mv.visitTypeInsn(Opcodes.CHECKCAST, "com/mojang/authlib/GameProfile");
            mv.visitInsn(Opcodes.ARETURN);
            mv.visitLabel(orig);
            mv.visitFrame(Opcodes.F_APPEND, 1, new Object[] {"java/lang/Object"}, 0, null);
            mv.visitVarInsn(Opcodes.ALOAD, 0);
            mv.visitVarInsn(Opcodes.ALOAD, 1);
            mv.visitVarInsn(Opcodes.ILOAD, 2);
            mv.visitMethodInsn(
                    Opcodes.INVOKESPECIAL, owner, "snowy$orig$fillProfileProperties", desc, false);
            mv.visitInsn(Opcodes.ARETURN);
            mv.visitMaxs(3, 4);
            mv.visitEnd();
        }
    }
}
