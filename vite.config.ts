import { defineConfig, type Plugin } from 'vite';
import JavaScriptObfuscator from 'javascript-obfuscator';

function rimeHardeningPlugin(): Plugin {
  return {
    name: 'rime-release-hardening',
    apply: 'build',
    transformIndexHtml(html) {
      return html
        .replace(/<!--[\s\S]*?-->/g, '')
        .replace(/^[ \t]+/gm, '')
        .replace(/\n{2,}/g, '\n');
    },
    renderChunk(code, chunk) {
      if (!chunk.fileName.endsWith('.js')) return null;
      // Static translation dictionaries and vendor SDKs need fast startup parsing, not base64 string-array wrapping.
      if (chunk.name === 'locales' || chunk.name === 'tauri') return null;
      const res = JavaScriptObfuscator.obfuscate(code, {
        compact: true,
        controlFlowFlattening: false,
        deadCodeInjection: false,
        debugProtection: false,
        disableConsoleOutput: true,
        identifierNamesGenerator: 'hexadecimal',
        numbersToExpressions: true,
        renameGlobals: false,
        selfDefending: false,
        simplify: true,
        splitStrings: true,
        splitStringsChunkLength: 10,
        stringArray: true,
        stringArrayCallsTransform: true,
        stringArrayCallsTransformThreshold: 0.65,
        stringArrayEncoding: ['base64'],
        stringArrayIndexShift: true,
        stringArrayRotate: true,
        stringArrayShuffle: true,
        stringArrayWrappersCount: 2,
        stringArrayWrappersChainedCalls: true,
        stringArrayWrappersParametersMaxCount: 4,
        stringArrayWrappersType: 'function',
        stringArrayThreshold: 0.75,
        transformObjectKeys: false,
        unicodeEscapeSequence: false,
      });
      return { code: res.getObfuscatedCode(), map: null };
    },
  };
}

export default defineConfig(({ command }) => ({
  clearScreen: false,
  plugins: [rimeHardeningPlugin()],
  esbuild: {
    drop: command === 'build' ? ['console', 'debugger'] : [],
    legalComments: 'none',
  },
  build: {
    sourcemap: false,
    minify: 'esbuild',
    cssMinify: true,
    chunkSizeWarningLimit: 1200,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes('/src/ui/locales/')) return 'locales';
          if (id.includes('/src/ui/skin3d') || id.includes('/src/ui/wardrobeData')) return 'wardrobe';
          if (id.includes('node_modules/@tauri-apps/')) return 'tauri';
          return undefined;
        },
      },
    },
  },
  server: {
    host: '127.0.0.1',
    port: 5173,
    strictPort: true,
    watch: {
      usePolling: false,
      ignored: ['**/src-tauri/target/**', '**/dist/**'],
    },
  },
}));
