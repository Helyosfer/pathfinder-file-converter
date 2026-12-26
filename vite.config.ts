import { configDefaults, defineConfig, type Plugin } from 'vitest/config';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';

// tsconfig'de Node türleri yok; burada gereken tek parça.
declare const process: { env: Record<string, string | undefined> };

const here = (p: string) => decodeURIComponent(new URL(p, import.meta.url).pathname);
const realIpc = here('./src/lib/ipc.ts');
const demoIpc = here('./src/lib/ipc.demo.ts');

/** VITE_DEMO=1 iken `src/lib/ipc.ts`'e giden her içe aktarmayı `ipc.demo.ts`'e çevirir. */
function demoIpcPlugin(): Plugin {
  return {
    name: 'pf-demo-ipc',
    enforce: 'pre',
    async resolveId(source, importer, options) {
      if (!importer || importer === demoIpc) return null;
      const resolved = await this.resolve(source, importer, { ...options, skipSelf: true });
      return resolved?.id === realIpc ? demoIpc : null;
    },
  };
}

const demo = process.env.VITE_DEMO === '1';

export default defineConfig(({ command }) => {
  // Sahte arka uç derlenmiş uygulamaya asla girmez: ortamda VITE_DEMO=1 kalmışsa derleme durur.
  if (demo && command === 'build') {
    throw new Error('VITE_DEMO=1 yalnızca geliştirme sunucusu (npm run demo) içindir; derlemede kullanılamaz.');
  }
  return {
    plugins: [react(), tailwindcss(), ...(demo ? [demoIpcPlugin()] : [])],
    clearScreen: false,
    server: { port: 1420, strictPort: true },
    // Depo içindeki yerel çalışma kopyaları (.claude/) test edilmez.
    test: {
      environment: 'jsdom',
      setupFiles: ['src/test-setup.ts'],
      exclude: [...configDefaults.exclude, '.claude/**'],
      // Renkleri denetleyen test stil dosyasını metin olarak okur; öbürlerinde stiller boş gelir.
      css: { include: [/\.css\?raw$/] },
    },
  };
});
