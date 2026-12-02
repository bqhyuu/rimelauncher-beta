import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
import { deflateRawSync, inflateRawSync } from 'node:zlib';
import { homedir } from 'node:os';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const outJar = join(root, 'src-tauri', 'agents', 'rime-skin-agent.jar');
const tmpDir = join(root, '.tmp-agent-build');
const shadedJar = join(tmpDir, 'asm-shaded.jar');
const classesDir = join(tmpDir, 'classes');

const asmCandidates = [
  join(homedir(), '.rimelauncher', 'libraries', 'org', 'ow2', 'asm', 'asm', '9.10.1', 'asm-9.10.1.jar'),
  join(homedir(), '.rimelauncher', 'libraries', 'org', 'ow2', 'asm', 'asm', '9.7.1', 'asm-9.7.1.jar'),
  join(homedir(), '.snowylauncher', 'libraries', 'org', 'ow2', 'asm', 'asm', '9.10.1', 'asm-9.10.1.jar'),
  join(homedir(), '.snowylauncher', 'libraries', 'org', 'ow2', 'asm', 'asm', '9.7.1', 'asm-9.7.1.jar'),
];

let asmJar = asmCandidates.find((p) => existsSync(p));
if (!asmJar) {
  throw new Error('Could not find ASM 9.x jar in ~/.rimelauncher/libraries/org/ow2/asm/asm/');
}

// Minimal ZIP reader/writer in pure Node (no external `jar` or `zip` binary required)
const crcTable = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function readZip(buf) {
  let eocd = -1;
  for (let i = buf.length - 22; i >= Math.max(0, buf.length - 65557); i--) {
    if (buf.readUInt32LE(i) === 0x06054b50) {
      eocd = i;
      break;
    }
  }
  if (eocd < 0) throw new Error('Invalid ZIP: missing EOCD');
  const cdSize = buf.readUInt32LE(eocd + 12);
  const cdOff = buf.readUInt32LE(eocd + 16);
  const entries = [];
  let p = cdOff;
  while (p < cdOff + cdSize) {
    if (buf.readUInt32LE(p) !== 0x02014b50) break;
    const method = buf.readUInt16LE(p + 10);
    const compSize = buf.readUInt32LE(p + 20);
    const nameLen = buf.readUInt16LE(p + 28);
    const extraLen = buf.readUInt16LE(p + 30);
    const cmtLen = buf.readUInt16LE(p + 32);
    const lfhOff = buf.readUInt32LE(p + 42);
    const name = buf.subarray(p + 46, p + 46 + nameLen).toString('utf8');
    p += 46 + nameLen + extraLen + cmtLen;
    const lNameLen = buf.readUInt16LE(lfhOff + 26);
    const lExtraLen = buf.readUInt16LE(lfhOff + 28);
    const dataStart = lfhOff + 30 + lNameLen + lExtraLen;
    const comp = buf.subarray(dataStart, dataStart + compSize);
    const data = method === 0 ? Buffer.from(comp) : method === 8 ? inflateRawSync(comp) : null;
    if (data !== null) entries.push({ name, data });
  }
  return entries;
}

function writeZip(entries) {
  const localParts = [];
  const cdParts = [];
  let offset = 0;
  for (const { name, data } of entries) {
    const nameBuf = Buffer.from(name, 'utf8');
    const crc = crc32(data);
    const comp = data.length > 0 ? deflateRawSync(data, { level: 9 }) : Buffer.alloc(0);
    const useDeflate = comp.length < data.length;
    const payload = useDeflate ? comp : data;
    const method = useDeflate ? 8 : 0;

    const lfh = Buffer.alloc(30);
    lfh.writeUInt32LE(0x04034b50, 0);
    lfh.writeUInt16LE(20, 4);
    lfh.writeUInt16LE(0, 6);
    lfh.writeUInt16LE(method, 8);
    lfh.writeUInt16LE(0, 10);
    lfh.writeUInt16LE(0x5421, 12);
    lfh.writeUInt32LE(crc, 14);
    lfh.writeUInt32LE(payload.length, 18);
    lfh.writeUInt32LE(data.length, 22);
    lfh.writeUInt16LE(nameBuf.length, 26);
    lfh.writeUInt16LE(0, 28);
    localParts.push(lfh, nameBuf, payload);

    const cdh = Buffer.alloc(46);
    cdh.writeUInt32LE(0x02014b50, 0);
    cdh.writeUInt16LE(20, 4);
    cdh.writeUInt16LE(20, 6);
    cdh.writeUInt16LE(0, 8);
    cdh.writeUInt16LE(method, 10);
    cdh.writeUInt16LE(0, 12);
    cdh.writeUInt16LE(0x5421, 14);
    cdh.writeUInt32LE(crc, 16);
    cdh.writeUInt32LE(payload.length, 20);
    cdh.writeUInt32LE(data.length, 24);
    cdh.writeUInt16LE(nameBuf.length, 28);
    cdh.writeUInt16LE(0, 30);
    cdh.writeUInt16LE(0, 32);
    cdh.writeUInt16LE(0, 34);
    cdh.writeUInt16LE(0, 36);
    cdh.writeUInt32LE(0, 38);
    cdh.writeUInt32LE(offset, 42);
    cdParts.push(cdh, nameBuf);

    offset += lfh.length + nameBuf.length + payload.length;
  }
  const cdBuf = Buffer.concat(cdParts);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cdBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);
  return Buffer.concat([...localParts, cdBuf, eocd]);
}

function replaceBytesExact(buf, fromStr, toStr) {
  const from = Buffer.from(fromStr, 'ascii');
  const to = Buffer.from(toStr, 'ascii');
  if (from.length !== to.length) {
    throw new Error(`Length mismatch: ${fromStr} vs ${toStr}`);
  }
  const out = Buffer.from(buf);
  let idx = 0;
  while ((idx = out.indexOf(from, idx)) !== -1) {
    to.copy(out, idx);
    idx += to.length;
  }
  return out;
}

rmSync(tmpDir, { recursive: true, force: true });
mkdirSync(classesDir, { recursive: true });
mkdirSync(dirname(outJar), { recursive: true });

// 1. Relocate org/objectweb/asm -> snowy/shaded/asm9 (both exact 17 ASCII bytes!)
const asmEntries = readZip(readFileSync(asmJar));
const relocatedEntries = [];
for (const e of asmEntries) {
  if (!e.name.endsWith('.class')) continue;
  if (e.name.endsWith('module-info.class')) continue;
  const newName = e.name.replace('org/objectweb/asm/', 'snowy/shaded/asm9/');
  const patched = replaceBytesExact(e.data, 'org/objectweb/asm', 'snowy/shaded/asm9');
  relocatedEntries.push({ name: newName, data: patched });
}
writeFileSync(shadedJar, writeZip(relocatedEntries));

// 2. Compile Java classes using javax.tools.ToolProvider (no `javac` binary required!)
const compilerRunner = `
import javax.tools.JavaCompiler;
import javax.tools.ToolProvider;
import java.util.Arrays;

public class CompileDriver {
    public static void main(String[] args) throws Exception {
        JavaCompiler c = ToolProvider.getSystemJavaCompiler();
        if (c == null) {
            throw new IllegalStateException("System JavaCompiler missing");
        }
        int r = c.run(null, System.out, System.err, args);
        if (r != 0) {
            System.exit(r);
        }
    }
}
`;
const driverPath = join(tmpDir, 'CompileDriver.java');
writeFileSync(driverPath, compilerRunner);

const javaCandidates = [
  '/usr/lib/jvm/java-21-openjdk-amd64/bin/java',
  '/usr/lib/jvm/java-17-openjdk-amd64/bin/java',
  'java',
];
const javaBin = javaCandidates.find((p) => p === 'java' || existsSync(p)) || 'java';
const java8Run = join(homedir(), '.rimelauncher', 'javas', 'temurin-8');
const findJavaBin = (dir) => {
  if (!existsSync(dir)) return null;
  for (const sub of ['bin/java', 'jdk/bin/java']) {
    if (existsSync(join(dir, sub))) return join(dir, sub);
  }
  return null;
};
const temurin8 = findJavaBin(java8Run);

// Compile Java 8 sources (SkinRuntime + TelemetryRuntime + InGameUiRuntime + SnowySkinAgent)
execFileSync(
  javaBin,
  [
    driverPath,
    '-source',
    '8',
    '-target',
    '8',
    '-Xlint:-options',
    '-cp',
    shadedJar,
    '-d',
    classesDir,
    join(root, 'agent-src', 'snowy', 'agent', 'SkinRuntime.java'),
    join(root, 'agent-src', 'snowy', 'agent', 'TelemetryRuntime.java'),
    join(root, 'agent-src', 'snowy', 'agent', 'InGameUiRuntime.java'),
    join(root, 'agent-src', 'snowy', 'agent', 'SnowySkinAgent.java'),
  ],
  { stdio: 'inherit' },
);

// Compile Java 9+ Module-aware transformer separately
execFileSync(
  javaBin,
  [
    driverPath,
    '-source',
    '9',
    '-target',
    '9',
    '-Xlint:-options',
    '-cp',
    classesDir,
    '-d',
    classesDir,
    join(root, 'agent-src', 'snowy', 'agent', 'Java9Transformer.java'),
  ],
  { stdio: 'inherit' },
);

// 3. Package shaded ASM + all compiled agent classes into snowy-skin-agent.jar
const manifest = [
  'Manifest-Version: 1.0',
  'Premain-Class: snowy.agent.SnowySkinAgent',
  'Agent-Class: snowy.agent.SnowySkinAgent',
  'Boot-Class-Path: rime-skin-agent.jar',
  'Can-Redefine-Classes: true',
  'Can-Retransform-Classes: true',
  '',
].join('\r\n');

const finalEntries = [{ name: 'META-INF/MANIFEST.MF', data: Buffer.from(manifest, 'utf8') }];
const agentOutDir = join(classesDir, 'snowy', 'agent');
for (const fname of readdirSync(agentOutDir).sort()) {
  if (!fname.endsWith('.class')) continue;
  finalEntries.push({
    name: `snowy/agent/${fname}`,
    data: readFileSync(join(agentOutDir, fname)),
  });
}
for (const e of relocatedEntries) {
  finalEntries.push(e);
}
writeFileSync(outJar, writeZip(finalEntries));
console.log(`Built ${outJar} (${(readFileSync(outJar).length / 1024).toFixed(1)} KB)`);

// 4. Verify live -javaagent bytecode instrumentation against real Mojang authlib 1.5.21, 7.0.61, 10.0.77!
const verifyDir = join(tmpDir, 'verify');
mkdirSync(verifyDir, { recursive: true });
const b64 = Buffer.from(
  JSON.stringify({
    timestamp: 1700000000000,
    profileId: '0123456789abcdef0123456789abcdef',
    profileName: 'SnowyTester',
    textures: {
      SKIN: { url: 'http://127.0.0.1:44444/tok/texture/abc123', metadata: { model: 'slim' } },
      CAPE: { url: 'http://127.0.0.1:44444/tok/texture/def456' },
    },
  }),
).toString('base64');

const sessionFile = join(verifyDir, 'session.json');
writeFileSync(
  sessionFile,
  JSON.stringify({
    secret: 'snowy_test_secret_99',
    propMarker: 'snowy_test_prop_marker_99',
    bridgeUrl: 'http://127.0.0.1:44444/tok',
    skinSyncEnabled: false,
    gcSeq: 3,
    entries: [
      {
        name: 'SnowyTester',
        uuid: '01234567-89ab-cdef-0123-456789abcdef',
        skinUrl: 'http://127.0.0.1:44444/tok/texture/abc123',
        model: 'slim',
        capeUrl: 'http://127.0.0.1:44444/tok/texture/def456',
        packedB64: b64,
      },
    ],
  }),
);

const verifyJava = `
import com.mojang.authlib.GameProfile;
import com.mojang.authlib.minecraft.MinecraftProfileTexture;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.net.Proxy;
import java.util.Map;
import java.util.UUID;

public class VerifyAgent {
    public static void main(String[] args) throws Exception {
        String mode = args[0];
        UUID uid = UUID.fromString("01234567-89ab-cdef-0123-456789abcdef");
        GameProfile gp = new GameProfile(uid, "SnowyTester");
        GameProfile other = new GameProfile(UUID.randomUUID(), "OtherPlayer");
        if ("legacy".equals(mode)) {
            Class<?> authCls = Class.forName("com.mojang.authlib.yggdrasil.YggdrasilAuthenticationService");
            Object authSvc = authCls.getConstructor(Proxy.class, String.class).newInstance(Proxy.NO_PROXY, "c");
            Object sess = authCls.getMethod("createMinecraftSessionService").invoke(authSvc);
            @SuppressWarnings("unchecked")
            Map<MinecraftProfileTexture.Type, MinecraftProfileTexture> map =
                (Map<MinecraftProfileTexture.Type, MinecraftProfileTexture>)
                    sess.getClass().getMethod("getTextures", GameProfile.class, boolean.class).invoke(sess, gp, true);
            assertEq(map.get(MinecraftProfileTexture.Type.SKIN).getUrl(), "http://127.0.0.1:44444/tok/texture/abc123");
            assertEq(map.get(MinecraftProfileTexture.Type.SKIN).getMetadata("model"), "slim");
            assertEq(map.get(MinecraftProfileTexture.Type.CAPE).getUrl(), "http://127.0.0.1:44444/tok/texture/def456");
            Object otherMap = sess.getClass().getMethod("getTextures", GameProfile.class, boolean.class).invoke(sess, other, false);
            if (!((Map<?, ?>) otherMap).isEmpty()) throw new AssertionError("Other player should remain empty");
            System.out.println("OK authlib 1.5.21 legacy getTextures");
        } else {
            String svcName = "v7".equals(mode)
                ? "com.mojang.authlib.yggdrasil.YggdrasilMinecraftSessionService"
                : "com.mojang.authlib.services.MinecraftServicesSessionService";
            Class<?> svcCls = Class.forName(svcName);
            Object sess = allocateWithoutCtor(svcCls);
            Object packed = svcCls.getMethod("getPackedTextures", GameProfile.class).invoke(sess, gp);
            if (packed == null) throw new AssertionError("packed null");
            String packedSig;
            try {
                packedSig = String.valueOf(packed.getClass().getMethod("signature").invoke(packed));
            } catch (NoSuchMethodException e) {
                packedSig = String.valueOf(packed.getClass().getMethod("getSignature").invoke(packed));
            }
            assertEq(packedSig, "snowy_test_prop_marker_99");
            Object unpacked = svcCls.getMethod("unpackTextures", Class.forName("com.mojang.authlib.properties.Property")).invoke(sess, packed);
            Object skin = unpacked.getClass().getMethod("skin").invoke(unpacked);
            Object cape = unpacked.getClass().getMethod("cape").invoke(unpacked);
            Object sig = unpacked.getClass().getMethod("signatureState").invoke(unpacked);
            assertEq(String.valueOf(sig), "SIGNED");
            assertEq(((MinecraftProfileTexture) skin).getUrl(), "http://127.0.0.1:44444/tok/texture/abc123");
            assertEq(((MinecraftProfileTexture) skin).getMetadata("model"), "slim");
            assertEq(((MinecraftProfileTexture) cape).getUrl(), "http://127.0.0.1:44444/tok/texture/def456");
            Object otherPacked = svcCls.getMethod("getPackedTextures", GameProfile.class).invoke(sess, other);
            if (otherPacked != null) throw new AssertionError("Other player should stay null");
            System.out.println("OK " + svcName);
        }
    }

    static Object allocateWithoutCtor(Class<?> c) throws Exception {
        Class<?> u = Class.forName("sun.misc.Unsafe");
        java.lang.reflect.Field f = u.getDeclaredField("theUnsafe");
        f.setAccessible(true);
        Object unsafe = f.get(null);
        return u.getMethod("allocateInstance", Class.class).invoke(unsafe, c);
    }

    static void assertEq(String a, String b) {
        if (!b.equals(a)) throw new AssertionError("Expected " + b + " got " + a);
    }
}
`;
writeFileSync(join(verifyDir, 'VerifyAgent.java'), verifyJava);

const authlibs = [
  ['legacy', '1.5.21'],
  ['v7', '7.0.61'],
  ['v10', '10.0.77'],
];

for (const [mode, ver] of authlibs) {
  const jar = join(homedir(), '.rimelauncher', 'libraries', 'com', 'mojang', 'authlib', ver, `authlib-${ver}.jar`);
  if (!existsSync(jar)) {
    console.log(`Skipping verification for missing ${jar}`);
    continue;
  }
  const rimeLibs = join(homedir(), '.rimelauncher', 'libraries');
  const libsBase = existsSync(rimeLibs) ? rimeLibs : join(homedir(), '.snowylauncher', 'libraries');
  const extraJars =
    mode === 'legacy'
      ? [
          join(libsBase, 'com', 'google', 'guava', 'guava', '17.0', 'guava-17.0.jar'),
          join(libsBase, 'com', 'google', 'code', 'gson', 'gson', '2.2.4', 'gson-2.2.4.jar'),
          join(libsBase, 'org', 'apache', 'commons', 'commons-lang3', '3.3.2', 'commons-lang3-3.3.2.jar'),
          join(libsBase, 'commons-io', 'commons-io', '2.4', 'commons-io-2.4.jar'),
          join(libsBase, 'org', 'apache', 'logging', 'log4j', 'log4j-api', '2.0-beta9', 'log4j-api-2.0-beta9.jar'),
        ]
      : [
          join(libsBase, 'com', 'google', 'guava', 'guava', '33.6.0-jre', 'guava-33.6.0-jre.jar'),
          join(libsBase, 'com', 'google', 'guava', 'guava', '33.5.0-jre', 'guava-33.5.0-jre.jar'),
          join(libsBase, 'com', 'google', 'guava', 'failureaccess', '1.0.3', 'failureaccess-1.0.3.jar'),
          join(libsBase, 'com', 'google', 'code', 'gson', 'gson', '2.14.0', 'gson-2.14.0.jar'),
          join(libsBase, 'com', 'google', 'code', 'gson', 'gson', '2.13.2', 'gson-2.13.2.jar'),
          join(libsBase, 'org', 'apache', 'commons', 'commons-lang3', '3.20.0', 'commons-lang3-3.20.0.jar'),
          join(libsBase, 'commons-io', 'commons-io', '2.20.0', 'commons-io-2.20.0.jar'),
          join(libsBase, 'org', 'slf4j', 'slf4j-api', '2.0.17', 'slf4j-api-2.0.17.jar'),
        ];
  const filteredJars = extraJars.filter((p) => existsSync(p));
  const cp = [jar, ...filteredJars].join(':');
  const outClassDir = join(verifyDir, mode);
  mkdirSync(outClassDir, { recursive: true });
  execFileSync(
    javaBin,
    [driverPath, '-source', '8', '-target', '8', '-Xlint:-options', '-cp', cp, '-d', outClassDir, join(verifyDir, 'VerifyAgent.java')],
    { stdio: 'inherit' },
  );
  const runJava = mode === 'legacy' && temurin8 ? temurin8 : javaBin;
  execFileSync(
    runJava,
    [`-javaagent:${outJar}=${sessionFile}`, '-cp', `${outClassDir}:${cp}`, 'VerifyAgent', mode],
    { stdio: 'inherit' },
  );
}

// 5. Verify isolated ClassLoader visibility (simulates Fabric KnotClassLoader / Forge / NeoForge)
const knotDir = join(verifyDir, 'knot-probe');
mkdirSync(knotDir, { recursive: true });
writeFileSync(
  join(knotDir, 'KnotProbe.java'),
  `
import java.net.URL;
import java.net.URLClassLoader;

public class KnotProbe {
    public static void main(String[] args) throws Exception {
        Class<?> agentCls = Class.forName("snowy.agent.SnowySkinAgent");
        if (agentCls.getClassLoader() != null) {
            throw new AssertionError("SnowySkinAgent must be loaded by Bootstrap ClassLoader, got: " + agentCls.getClassLoader());
        }
        // Isolated ClassLoader with parent=null (cannot see AppClassLoader, only Bootstrap)
        URL[] urls = new URL[] { new java.io.File(args[0]).toURI().toURL() };
        try (URLClassLoader knot = new URLClassLoader(urls, null)) {
            Class<?> c = Class.forName("KnotTarget", true, knot);
            Object res = c.getMethod("check").invoke(null);
            if (!"Minecraft 1.21.11 · RimeLauncher".equals(res)) {
                throw new AssertionError("Unexpected branded title: " + res);
            }
        }
        System.out.println("OK isolated bootstrap-only ClassLoader (Fabric Knot / NeoForge safe)");
    }
}
`,
);
writeFileSync(
  join(knotDir, 'KnotTarget.java'),
  `
public class KnotTarget {
    public static String check() throws Exception {
        Class<?> ui = Class.forName("snowy.agent.InGameUiRuntime");
        Class<?> tel = Class.forName("snowy.agent.TelemetryRuntime");
        Class<?> skin = Class.forName("snowy.agent.SkinRuntime");
        if (ui.getClassLoader() != null || tel.getClassLoader() != null || skin.getClassLoader() != null) {
            throw new AssertionError("Runtime classes must reside in Bootstrap ClassLoader");
        }
        return (String) ui.getMethod("brandWindowTitle", CharSequence.class).invoke(null, "Minecraft 1.21.11");
    }
}
`,
);
execFileSync(
  javaBin,
  [
    driverPath,
    '-source',
    '8',
    '-target',
    '8',
    '-Xlint:-options',
    '-d',
    knotDir,
    join(knotDir, 'KnotProbe.java'),
    join(knotDir, 'KnotTarget.java'),
  ],
  { stdio: 'inherit' },
);
execFileSync(
  javaBin,
  [`-javaagent:${outJar}=${sessionFile}`, '-cp', knotDir, 'KnotProbe', knotDir],
  { stdio: 'inherit' },
);

rmSync(tmpDir, { recursive: true, force: true });
