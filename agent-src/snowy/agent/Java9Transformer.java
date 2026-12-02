package snowy.agent;

import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import java.util.Collections;

public final class Java9Transformer implements ClassFileTransformer {
    private final Instrumentation inst;

    public Java9Transformer(Instrumentation inst) {
        this.inst = inst;
    }

    @Override
    public byte[] transform(
            Module module,
            ClassLoader loader,
            String className,
            Class<?> classBeingRedefined,
            ProtectionDomain protectionDomain,
            byte[] classfileBuffer) {
        byte[] transformed = SnowySkinAgent.transformClass(className, classfileBuffer);
        if (transformed == null) {
            return null;
        }
        if (module != null && module.isNamed()) {
            try {
                inst.redefineModule(
                        module,
                        Collections.singleton(SkinRuntime.class.getModule()),
                        Collections.emptyMap(),
                        Collections.emptyMap(),
                        Collections.emptySet(),
                        Collections.emptyMap());
            } catch (Throwable ignored) {
                // Best-effort module read edge
            }
        }
        return transformed;
    }
}
